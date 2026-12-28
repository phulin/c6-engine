//! First observed handoff. The summary records inventories and population,
//! but no attacker, tactical order, or combat rolls.
use crate::{SimRuntime, lifecycle, world};
use c6_core::{Direction, PlayerId, PlotId, UnitId};
use c6_rules::{Leader, Terrain, stock_rules};
use c6_state::{Board, DeltaLog, GameState, Player, PlayerKind};
use serde_json::Value;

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
    let board = Board::new(84, 54, true, Terrain::Grassland);
    let mut s = GameState::new(1, 1, 500, board, r.wonders.len());
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let [owner, defender] = [(); 2].map(|_| {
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
}
