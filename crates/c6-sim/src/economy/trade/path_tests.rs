//! Shared searches must reproduce an independent search per destination.
use super::*;
use crate::state::Board;
use crate::world::spawn_unit;
use c6_rules::{Feature, GameSpeed, stock_rules};

const SIZE: u32 = 24 * 16;

/// Repeatable, uneven terrain. No game randomness is involved.
fn noise(seed: u32, i: u32) -> u32 {
    let mut x = seed.wrapping_mul(0x9e37_79b9) ^ i.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^ (x >> 13)
}

fn world(seed: u32) -> (GameState, Vec<CityId>) {
    let r = stock_rules();
    let mut s = GameState::new_at_speed(
        1,
        1,
        500,
        Board::new(24, 16, true, Terrain::Grassland),
        r.wonders.len(),
        GameSpeed::Standard,
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for _ in 0..2 {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            SIZE as usize,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            c6_core::GovernmentKind::Chiefdom,
        ));
    }
    for i in 0..SIZE {
        let p = PlotId::new(i);
        let n = noise(seed, i);
        match n % 16 {
            0 | 1 => w.set_terrain(p, Terrain::Mountain, false),
            2..=5 => w.set_terrain(p, Terrain::Coast, false),
            6 => w.set_feature(p, Feature::BurningWoods),
            7 => w.set_feature(p, Feature::Woods),
            8 => w.set_route(p, RouteTier::Ancient),
            9 => w.set_route(p, RouteTier::Railroad),
            _ => {}
        }
    }
    let mut cities = Vec::new();
    for k in 0..8 {
        let p = PlotId::new((k * 47 + noise(seed, 1000 + k) % 12) % SIZE);
        w.set_terrain(p, Terrain::Grassland, false);
        w.set_feature(p, Feature::None);
        let owner = PlayerId::new(k % 2);
        let u = spawn_unit(&mut w, owner, c6_core::UnitKind::Settler, p, None);
        let city = crate::lifecycle::apply_found_city(&mut w, owner, u, p, String::new());
        let harbor = w
            .state()
            .board()
            .geometry()
            .neighbors_raw(p)
            .into_iter()
            .find(|&n| {
                n.is_some()
                    && w.state().board().district(n).is_none()
                    && w.state().board().terrain(n) == Terrain::Coast
            });
        if let Some(plot) = harbor {
            let center = w.state().cities().get(city).unwrap().districts[0];
            let mut d = *w.state().districts().get(center).unwrap();
            d.kind = c6_core::DistrictKind::Harbor;
            d.plot = plot;
            w.insert_district(d);
        }
        cities.push(city);
    }
    let embark = r.trader_embark_tech.or(r.embark_tech).unwrap();
    w.edit_player(PlayerId::new(0), |p| {
        p.setup_facts().techs.insert(embark.index());
    });
    w.update_player_sight(PlayerId::new(0), |s, _, _| {
        for i in 0..SIZE as usize {
            if noise(seed, 5000 + i as u32) % 40 != 0 {
                s.discovered.insert(i);
            }
        }
    });
    (s, cities)
}

#[test]
fn resumed_searches_match_independent_ones_in_any_order() {
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let (mut found, mut lost, mut shared, mut special) = (0, 0, 0, 0);
    for seed in 0..60 {
        let (s, cities) = world(seed);
        let mut all = Search::new(r, &s, actor);
        for from in 0..cities.len() {
            for k in 0..cities.len() {
                let to = (k * 5 + seed as usize) % cities.len();
                if from == to {
                    continue;
                }
                let (origin, dest) = (cities[from], cities[to]);
                let start = s.cities().get(origin).unwrap().plot;
                let goal = s.cities().get(dest).unwrap().plot;
                let result = all.fresh(origin, dest, goal).map(|route| route.plots());
                let path = result.as_deref().unwrap_or_default();
                if !all.map.revealed(goal) {
                    assert!(result.is_err());
                    continue;
                }
                // The destination's own rules from the first step on.
                let mut map = Search::new(r, &s, actor).map;
                let mut alone = Flood::default();
                alone.begin(&map, origin, start, false);
                let reached = alone.reach(&mut map, goal, Some(dest));
                let mut expected = Vec::new();
                if reached {
                    expected = alone.path(goal);
                    found += 1;
                } else {
                    lost += 1;
                }
                assert_eq!(result.is_ok(), reached, "seed {seed} {from}-{to}");
                assert_eq!(path, expected, "seed {seed} {from}-{to}");
                if s.derived()
                    .floods
                    .0
                    .lock()
                    .unwrap()
                    .iter()
                    .find(|f| f.key == Some((origin, false)) && f.actor == actor)
                    .unwrap()
                    .depends_on(&all.map, dest, goal)
                {
                    special += 1;
                } else {
                    shared += 1;
                }
            }
        }
    }
    assert!(found > 100 && lost > 100 && shared > 100 && special > 100);
}
