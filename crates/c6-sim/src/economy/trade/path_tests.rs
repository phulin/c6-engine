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
    let mut s = GameState::new(
        Board::new(24, 16, true, Terrain::Grassland),
        crate::GameSettings {
            content: r.content,
            speed: GameSpeed::Standard,
            ..Default::default()
        },
    );
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for _ in 0..2 {
        w.add_player(
            String::new(),
            PlayerKind::Major,
            c6_core::GovernmentKind::Chiefdom,
        );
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
    w.grant_tech(PlayerId::new(0), embark);
    for i in 0..SIZE as usize {
        if noise(seed, 5000 + i as u32) % 40 != 0 {
            w.set_plot_discovered(PlayerId::new(0), c6_core::PlotId::new((i) as u32), true);
        }
    }
    (s, cities)
}

#[test]
fn resumed_searches_match_independent_ones_in_any_order() {
    let actor = PlayerId::new(0);
    let (mut found, mut lost, mut shared, mut special) = (0, 0, 0, 0);
    for seed in 0..60 {
        let (s, cities) = world(seed);
        let mut all = Search::new(&s, actor);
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
                let mut map = Search::new(&s, actor).map;
                let mut alone = Flood::default();
                alone.begin(&map, origin, start, false);
                let reached = alone.reach(&mut map, goal, dest);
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
                    // A second lookup takes the stored detour, including failures.
                    let repeated = all.fresh(origin, dest, goal).map(|route| route.plots());
                    assert_eq!(repeated, result);
                } else {
                    shared += 1;
                }
            }
            let origin = cities[from];
            let mut active = BitSet::new(s.cities().slot_count());
            active.insert(cities[(from + 1) % cities.len()].index());
            let paths = all.refresh(origin, &active);
            assert_eq!(paths.len(), cities.len() - 2);
            for (dest, path) in paths {
                assert!(!active.contains(dest.index()) && dest != origin);
                let goal = s.cities().get(dest).unwrap().plot;
                assert_eq!(
                    path,
                    all.fresh(origin, dest, goal).ok().map(Itinerary::plots)
                );
            }
        }
    }
    assert!(found > 100 && lost > 100 && shared > 100 && special > 100);
}

#[test]
fn road_post_and_discovery_edits_preserve_the_same_paths_as_fresh_searches() {
    let actor = PlayerId::new(0);
    let mut reused_prefix = false;
    let entered = |s: &GameState| {
        s.derived()
            .floods
            .0
            .lock()
            .unwrap()
            .first()
            .map_or(0, |f| f.entered.len())
    };
    for seed in 0..6 {
        let (mut s, cities) = world(seed);
        let origin = cities[0];
        let start = s.cities().get(origin).unwrap().plot;
        let mut runtime = crate::SimRuntime::setup();
        for k in 0..32 {
            let p = PlotId::new(noise(seed, k) % SIZE);
            let before = entered(&s);
            s.world_mut(&mut runtime).set_route(
                p,
                [RouteTier::Ancient, RouteTier::Railroad, RouteTier::None][k as usize % 3],
            );
            let post = cities[(k as usize / 2) % cities.len()];
            s.world_mut(&mut runtime)
                .set_city_trading_post(post, actor, k % 2 == 0);
            let survey = PlotId::new(noise(seed, k + 200) % SIZE);
            let known = s
                .players()
                .get(actor)
                .unwrap()
                .discovered
                .contains(survey.index());
            s.world_mut(&mut runtime)
                .set_plot_discovered(actor, survey, !known);
            let after = entered(&s);
            reused_prefix |= after > 0 && after < before;
            let mut search = Search::new(&s, actor);
            for &dest in &cities[1..] {
                let goal = s.cities().get(dest).unwrap().plot;
                if !search.map.revealed(goal) {
                    continue;
                }
                let cached = search.fresh(origin, dest, goal).ok().map(Itinerary::plots);
                let mut single = Flood::default();
                single.begin(&search.map, origin, start, false);
                let fresh = single
                    .reach(&mut search.map, goal, dest)
                    .then(|| single.path(goal));
                assert_eq!(cached, fresh, "seed {seed}, edit {k}, goal {goal:?}");
            }
        }
    }
    assert!(reused_prefix);
}

#[test]
fn revealing_a_remote_tunnel_exit_reopens_an_exhausted_trade_search() {
    let mut state = GameState::new(
        Board::new(20, 8, false, Terrain::Mountain),
        Default::default(),
    );
    let mut runtime = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut runtime);
    let actor = w.add_player(
        String::new(),
        PlayerKind::Major,
        c6_core::GovernmentKind::Chiefdom,
    );
    let plot = |x: u32| PlotId::new(80 + x);
    for x in (1..=5).chain(12..=17) {
        w.set_terrain(plot(x), Terrain::Grassland, false);
        w.set_plot_discovered(actor, plot(x), true);
    }
    for x in [6, 11] {
        w.set_improvement(plot(x), c6_core::ImprovementKind::MountainTunnel);
    }
    let [from, to] = [2, 16].map(|x| {
        let settler = spawn_unit(&mut w, actor, c6_core::UnitKind::Settler, plot(x), None);
        crate::lifecycle::apply_found_city(&mut w, actor, settler, plot(x), String::new())
    });
    w.set_terrain(plot(19), Terrain::Grassland, false);
    for known in [false, true, false] {
        w.set_plot_discovered(actor, plot(12), known);
        assert_eq!(Search::new(w.state(), actor).connected(from, to), known);
        if known {
            // A price change beyond the unexplorable component should
            // preserve the result, even in a world with tunnels.
            let flood = w.state().derived().floods.0.lock().unwrap()[0].clone();
            w.set_terrain(plot(19), Terrain::Grassland, true);
            assert!(Arc::ptr_eq(
                &flood,
                &w.state().derived().floods.0.lock().unwrap()[0]
            ));
        }
    }
}
