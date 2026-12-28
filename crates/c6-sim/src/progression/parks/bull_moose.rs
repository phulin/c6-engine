use super::*;
use crate::{economy::plot_yields, lifecycle::apply_found_city};
use c6_core::NaturalWonderKind;
use c6_rules::{Leader, stock_rules};
use c6_state::{Board, DeltaLog, Player, PlayerKind};

fn america(width: u16, height: u16, wrap: bool) -> (GameState, PlayerId) {
    let (r, ids) = stock_rules();
    let mut game = GameState::new(
        1,
        1,
        500,
        Board::new(width, height, wrap, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = game.world_mut(&mut log);
    let player = w.add_player(Player::new(
        PlayerId::NONE,
        "America".into(),
        PlayerKind::Major,
        usize::from(width) * usize::from(height),
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        ids.chiefdom,
    ));
    w.player_mut(player)
        .unwrap()
        .set_leader(Some(Leader::BullMoose));
    (game, player)
}

fn two_cities() -> (GameState, PlayerId, CityId, CityId) {
    let (r, ids) = stock_rules();
    let (mut game, player) = america(16, 12, false);
    let mut log = DeltaLog::new();
    let mut w = game.world_mut(&mut log);
    let [home, other] = [84, 91].map(|i| {
        apply_found_city(
            r,
            ids,
            &mut w,
            player,
            UnitId::NONE,
            PlotId::new(i),
            String::new(),
        )
    });
    (game, player, home, other)
}

// GOTM 228, submission 791528: Eiffel Tower, nine parks in seven cities.
// All 39 mountains in host cities have Appeal 7, the other 29 have 6.
#[test]
fn park_appeal_is_city_wide_and_does_not_stack() {
    let (r, _) = stock_rules();
    let (mut game, player, home, other) = two_cities();
    let mut log = DeltaLog::new();
    let mut w = game.world_mut(&mut log);
    let tower = r.wonders.iter().find(|k| k.key == "eiffel_tower").unwrap();
    w.complete_wonder(tower.kind, other, PlotId::new(90));
    let [peak, control] = [85, 92].map(PlotId::new);
    for q in [peak, control] {
        w.set_terrain(q, Terrain::Mountain, false);
    }
    assert_eq!(appeal(r, w.state(), peak), 6);
    let mut bases = vec![];
    for north in [132, 134] {
        let plots = site(w.state(), PlotId::new(north)).unwrap();
        for q in plots {
            w.transfer_territory(home, q);
        }
        bases.push(plots[3]);
        let park = Park {
            founder: player,
            city: home,
            plots,
        };
        w.create_park(park);
        assert_eq!(appeal(r, w.state(), peak), 7);
        assert_eq!(appeal(r, w.state(), control), 6);
        assert_eq!(appeal(r, w.state(), plots[0]), 3);
    }
    w.set_terrain(peak, Terrain::Coast, false);
    assert_eq!(appeal(r, w.state(), peak), 0);
    w.set_natural_wonder(peak, NaturalWonderKind::new(0));
    assert_eq!(appeal(r, w.state(), peak), 8);
    for base in bases {
        w.transfer_territory(other, base);
    }
    assert_eq!(appeal(r, w.state(), peak), 7);
    assert_eq!(appeal(r, w.state(), control), 7);
}

#[test]
fn breathtaking_yields_require_appropriate_neighbors_and_persona() {
    let (r, _) = stock_rules();
    let (mut game, player, home, _) = two_cities();
    let mut log = DeltaLog::new();
    let mut w = game.world_mut(&mut log);
    let q = PlotId::new(85);
    let bonuses = |s: &GameState| {
        let y = plot_yields(r, s, q, Some(player));
        (y.culture, y.science)
    };
    let [a, b, c, d, ..] = w.state().board().geometry().neighbors_raw(q);
    w.set_feature(a, Feature::Woods);
    w.set_feature(b, Feature::Woods);
    w.set_terrain(c, Terrain::Mountain, false);
    assert_eq!(appeal(r, w.state(), q), 3);
    assert_eq!(bonuses(w.state()), (0, 0));
    w.set_terrain(d, Terrain::Mountain, false);
    assert_eq!(appeal(r, w.state(), q), 4);
    assert_eq!(bonuses(w.state()), (200, 200));
    w.player_mut(player)
        .unwrap()
        .set_leader(Some(Leader::TeddyRoosevelt));
    assert_eq!(bonuses(w.state()), (0, 0));
    w.player_mut(player)
        .unwrap()
        .set_leader(Some(Leader::BullMoose));
    w.set_feature(a, Feature::None);
    w.set_feature(b, Feature::None);
    w.set_terrain(c, Terrain::Grassland, false);
    w.set_terrain(d, Terrain::Grassland, false);
    w.edit_city(home, |city| city.engineers.appeal = 4);
    assert_eq!(bonuses(w.state()), (0, 0));
    w.transfer_territory(home, a);
    w.complete_wonder(r.wonders[0].kind, home, a);
    assert_eq!(bonuses(w.state()), (200, 0));
    w.set_wonder_pillaged(a, true);
    assert_eq!(bonuses(w.state()), (0, 0));
    w.set_natural_wonder(b, NaturalWonderKind::new(0));
    let y = bonuses(w.state());
    w.player_mut(player).unwrap().set_leader(None);
    let base = bonuses(w.state());
    assert_eq!((y.0 - base.0, y.1 - base.1), (0, 200));
}

/// Replay the invariant mountain subset, independent of improvements,
/// districts and neighboring features. See scripts/gotm/228.md.
#[test]
#[ignore = "requires the prepared Game of the Month 228 save pair"]
fn gotm_228_mountain_appeal() {
    let path = std::env::var("C6_GOTM_228").unwrap();
    let d: serde_json::Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    assert_eq!(d["seat"]["leader"], "LEADER_T_ROOSEVELT");
    assert_eq!(d["end"]["turn"], 203);
    let width: u16 = d["end"]["width"].as_u64().unwrap().try_into().unwrap();
    let (mut g, p) = america(
        width,
        d["end"]["height"].as_u64().unwrap().try_into().unwrap(),
        d["end"]["wrap"].as_bool().unwrap(),
    );
    let mut log = DeltaLog::new();
    let mut w = g.world_mut(&mut log);
    let mut cities = vec![];
    for c in d["cities"].as_array().unwrap() {
        let city = apply_found_city(
            r,
            ids,
            &mut w,
            p,
            UnitId::NONE,
            PlotId::new(c["plot"].as_u64().unwrap().try_into().unwrap()),
            "Test".into(),
        );
        cities.push((c["id"].clone(), city));
    }
    let ps = d["end"]["plots"].as_array().unwrap();
    let mut mountains = vec![];
    for (i, t) in ps.iter().enumerate().filter(|(_, t)| t["o"] == 0) {
        let q = PlotId::new(i as _);
        let city = cities.iter().find(|(id, _)| *id == t["oc"]).unwrap().1;
        w.transfer_territory(city, q);
        if t["t"].as_str().unwrap().ends_with("_MOUNTAIN") {
            w.set_terrain(q, Terrain::Mountain, false);
            mountains.push((q, t["saved_appeal"].as_i64().unwrap() as i32));
        }
    }
    let tower = d["cities"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|c| c["wonders"].as_array().unwrap())
        .find(|k| k["type"] == "BUILDING_EIFFEL_TOWER")
        .unwrap();
    let e = PlotId::new(tower["plot"].as_u64().unwrap().try_into().unwrap());
    w.complete_wonder(
        r.wonders
            .iter()
            .find(|k| k.key == "eiffel_tower")
            .unwrap()
            .kind,
        w.state().board().city_owner(e).unwrap(),
        e,
    );
    // First entries of the nine saved south-west-east-north park vectors.
    for base in [2917, 3163, 3658, 2997, 3334, 3327, 3751, 3822, 3669] {
        let plots = site(w.state(), PlotId::new(base + 2 * u32::from(width))).unwrap();
        assert_eq!(plots[3].index(), base as usize);
        let city = w.state().board().city_owner(plots[3]).unwrap();
        assert!(
            plots
                .iter()
                .all(|&q| w.state().board().city_owner(q) == Some(city))
        );
        w.create_park(Park {
            founder: p,
            city,
            plots,
        });
    }

    assert_eq!(mountains.len(), 68);
    let mut hosts = 0;
    for (plot, expected) in mountains {
        let actual = appeal(r, w.state(), plot);
        assert_eq!(actual, expected, "mountain {plot:?}");
        hosts += usize::from(actual == 7);
    }
    assert_eq!(hosts, 39);
}
