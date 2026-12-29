//! Observed handoffs. The summary records inventories and population,
//! but no attacker, tactical order, or combat rolls.
use crate::{SimRuntime, economy, lifecycle, world};
use c6_core::{Direction, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{Leader, Terrain, stock_rules};
use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind};
use serde_json::Value;
mod actions;
mod admirals;
mod growth;
mod income;
mod industries;
mod mekewap;
mod pillage;
mod production;
mod research;
mod workers;
mod zanzibar;

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_first_conquest() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    assert_eq!(d["conquests"]["94"], 1);
    let entities = d["city_entities"].as_array().unwrap();
    let at = |plot, owner| {
        entities
            .iter()
            .find(|e| e["plot"] == plot && e["owner"] == owner)
            .unwrap()
    };
    let before = at(2817, 1);
    let after = at(2817, 0);
    assert_eq!(
        before["BuildingsBuiltByType"],
        serde_json::json!({
            "BUILDING_MONUMENT": 1, "BUILDING_GRANARY": 1
        })
    );
    assert_eq!(before["BuildingsConstructed"]["94"], 2);
    assert!(before["Population"]["95"].is_null());
    assert!(after["Population"]["94"].is_null());
    let (r, ids) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [owner, defender] = [PlayerId::new(0), PlayerId::new(1)];
    // Retain the original capitals so neither palace moves on capture.
    for (player, center) in [(owner, 3733), (defender, 2482)] {
        lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            player,
            UnitId::NONE,
            PlotId::new(center),
            String::new(),
        );
    }
    let plot = PlotId::new(2817);
    coastline(&mut w, &d["end"], plot);
    let city =
        lifecycle::apply_found_city(r, ids, &mut w, defender, UnitId::NONE, plot, String::new());
    w.set_turn(94);
    w.edit_city(city, |c| {
        c.population = before["Population"]["94"]
            .as_u64()
            .unwrap()
            .try_into()
            .unwrap()
    });
    for kind in [ids.monument, ids.granary] {
        w.add_city_building(city, kind);
    }
    w.set_war(owner, defender, true);
    let from = w
        .state()
        .board()
        .geometry()
        .neighbor(plot, Direction::East)
        .unwrap();
    let unit = world::spawn_unit(r, &mut w, owner, ids.warrior, from, None);
    let rt = SimRuntime::rebuild(w.state());
    assert_eq!(super::take_city(r, &mut w, &rt, unit, city), Some(city));
    let captured = w.state().cities().get(city).unwrap();
    assert_eq!(captured.owner, owner);
    assert_eq!(after["Population"]["95"], captured.population);
    assert_eq!(
        after["BuildingsConstructed"]["95"],
        captured.buildings.count()
    );
    assert_eq!(captured.loyalty, 50);
    assert_eq!(center_faith(w.state(), plot), 200);
    // The history does not identify luxury assignments. Isolate the
    // loyalty bracket at neutral amenities in this occupied city.
    w.edit_city(city, |c| {
        c.occupied = true;
        c.luxury_amenities = 3;
    });
    assert_eq!(economy::city_net_amenities(r, w.state(), city), 0);
    let ticks =
        economy::treasury::income_with_production(r, ids, w.state(), owner, |_, _, _, _| {}).faith;
    assert_eq!(ticks, 256);
    assert_eq!(after["Faith"]["95"], ticks / 256);
    let graph = &d["graphs"]["FAITHPERTURN"];
    assert_eq!(
        graph[94][1].as_f64().unwrap() - graph[93][1].as_f64().unwrap(),
        ticks as f64 / 256.
    );
}

fn world_for_pair() -> GameState {
    let (r, ids) = stock_rules();
    let board = Board::new(84, 54, true, Terrain::Grassland);
    let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [owner, _] = [(); 2].map(|_| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            PlayerKind::Major,
            84 * 54,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ))
    });
    w.player_mut(owner)
        .unwrap()
        .set_leader(Some(Leader::Gitarja));
    s
}

// Only copy the shallow water needed for the district requirement.
fn coastline(w: &mut c6_state::WorldMut<'_>, board: &Value, center: PlotId) {
    for p in w
        .state()
        .board()
        .geometry()
        .neighbors_raw(center)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if board["plots"][p.index()]["t"] == "TERRAIN_COAST" {
            w.set_terrain(p, Terrain::Coast, false);
        }
    }
}

fn center_faith(s: &GameState, center: PlotId) -> i32 {
    let district = s.board().district(center).unwrap();
    economy::district_output(stock_rules().0, s, district)
        .unwrap()
        .faith
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_coastal_faith() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    let mut s = world_for_pair();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let owner = PlayerId::new(0);
    let mut total = 0;
    for city in d["cities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["pop"].is_number())
    {
        let center = PlotId::new(city["plot"].as_u64().unwrap() as u32);
        coastline(&mut w, &d["end"], center);
        let id =
            lifecycle::apply_found_city(r, ids, &mut w, owner, UnitId::NONE, center, String::new());
        let faith = center_faith(w.state(), center);
        assert_eq!(faith, if center.index() == 3591 { 0 } else { 200 });
        total += faith;
        if center.index() == 3733 {
            assert_eq!(city["founded"], 1);
            assert_eq!(economy::city_yields(r, w.state(), id).faith, faith);
            for t in 2..=20 {
                assert_eq!(
                    d["graphs"]["FAITHPERTURN"][t - 1],
                    serde_json::json!([t, faith as f64 / 100.])
                );
            }
        }
    }
    assert_eq!(total, 5200);
}

#[test]
#[ignore = "requires the prepared Game of the Month 218 save pair"]
fn gotm_218_final_coastal_transfers() {
    let path = std::env::var("C6_GOTM_218").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    assert_eq!(d["conquests"]["146"], 2);
    let mut growth = Vec::new();
    let mut acquired = 0;
    for city in d["cities"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["pop"].is_number())
    {
        let end = city["population"]["147"].as_u64().unwrap();
        if let Some(start) = city["population"]["145"].as_u64() {
            if start != end {
                assert_eq!(end, start + 1);
                growth.push(city["plot"].as_u64().unwrap());
            }
        } else {
            acquired += end;
        }
    }
    growth.sort_unstable();
    assert_eq!(growth, [1859, 2317, 2482, 2817, 3350, 3824]);
    assert_eq!(acquired, 5);
    let trained = &d["totals"]["UnitsTrainedByType"];
    assert_eq!(trained["UNIT_INDONESIAN_JONG"], 17);
    assert_eq!(trained["UNIT_CARAVEL"], 4);
    // Independent post-combat fixtures. Neither the order nor the
    // attacking units are known. Keep the capitals out of the transfer.
    for (p, building, key) in [
        (2880, ids.monument, "BUILDING_MONUMENT"),
        (2214, ids.ancient_walls, "BUILDING_WALLS"),
    ] {
        let at = |seat: u32| {
            d["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["plot"] == p && c["owner"] == seat)
                .unwrap()
        };
        let before = at(2);
        let after = at(0);
        assert_eq!(before["BuildingsBuiltByType"][key], 1);
        assert_eq!(before["BuildingsConstructed"]["146"], 1);
        let mut s = world_for_pair();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        let owner = PlayerId::new(0);
        let defender = PlayerId::new(1);
        let center = PlotId::new(p);
        coastline(&mut w, &d["end"], center);
        for (player, plot) in [(owner, 3733), (defender, 2482)] {
            lifecycle::apply_found_city(
                r,
                ids,
                &mut w,
                player,
                UnitId::NONE,
                PlotId::new(plot),
                String::new(),
            );
        }
        let city = lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            defender,
            UnitId::NONE,
            center,
            String::new(),
        );
        w.set_turn(146);
        w.edit_city(city, |c| {
            c.population = before["Population"]["146"]
                .as_u64()
                .unwrap()
                .try_into()
                .unwrap()
        });
        w.add_city_building(city, building);
        w.set_war(owner, defender, true);
        assert_eq!(center_faith(w.state(), center), 0);
        let from = PlotId::new(p + 1);
        assert_eq!(w.state().board().terrain(from), Terrain::Coast);
        let unit = world::spawn_unit(r, &mut w, owner, ids.caravel, from, None);
        let rt = SimRuntime::rebuild(w.state());
        assert_eq!(super::take_city(r, &mut w, &rt, unit, city), Some(city));
        let captured = w.state().cities().get(city).unwrap();
        assert_eq!(captured.owner, owner);
        assert_eq!(after["Population"]["147"], captured.population);
        assert_eq!(
            after["BuildingsConstructed"]["147"],
            captured.buildings.count()
        );
        assert_eq!(center_faith(w.state(), center), 200);

        // The two new District v15 centers have 80 damage and no
        // recorded damage turn after world-turn healing.
        let id = w.state().board().district(center).unwrap();
        assert_eq!(w.state().district_snapshot(id).unwrap().hp, 100);
        w.set_active_player(owner);
        lifecycle::ownership::resolve(r, &mut w, city, crate::CaptureDisposition::Keep);
        let mut sim = crate::Simulator::from_snapshot(s).with_runtime_verification(true);
        for seat in [owner, defender] {
            sim.execute(seat, crate::Command::ForceEndTurn).unwrap();
        }
        assert_eq!(sim.state().turn(), 147);
        let site = sim.state().district_snapshot(id).unwrap();
        assert_eq!((site.max_hp - site.hp, site.last_damage_turn), (80, None));
        assert_eq!((site.outer_max_hp, site.strikes_remaining), (0, 0));
    }
}
