//! Isolate the two CityBuild center calculations from the hidden order dates.
use super::*;
use crate::npc::homeland::Reviews;
use c6_core::{PlayerId, UnitId};
use c6_rules::{Era, Terrain, stock_rules};
use c6_sim::{SimRuntime, lifecycle, visibility};
use c6_state::{Board, DeltaLog, GameState, Player};

fn independent(test: impl FnOnce(&PlayerView<'_>, CityId, CityId, PlayerId)) {
    let (r, ids) = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        300,
        Board::new(20, 10, false, Terrain::Plains),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let mut add = |kind| {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            kind,
            200,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            ids.chiefdom,
        ))
    };
    let major = add(PlayerKind::Major);
    let actor = add(PlayerKind::FreeCities);
    let mut found = |q| {
        lifecycle::apply_found_city(
            r,
            ids,
            &mut w,
            actor,
            UnitId::NONE,
            PlotId::new(q),
            String::new(),
        )
    };
    let first = found(104);
    let second = found(116);
    w.edit_city(first, |c| c.population = 7);
    w.edit_city(second, |c| c.population = 4);
    w.add_city_building(second, ids.ancient_walls);
    w.player_mut(major).unwrap().set_highest_melee_strength(75);
    w.player_mut(actor).unwrap().set_era(Era::Modern);
    w.player_mut(actor).unwrap().insert_tech(ids.castles);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let v = PlayerView::new(r, ids, &s, &rt, actor).unwrap();
    test(&v, first, second, major);
}

#[test]
fn wartime_wall_value_uses_other_cities_reviews_and_training_history_without_sightings() {
    independent(|v, first, second, major| {
        let (research, outputs) = Research::forecasts(v);
        let safe = *outputs.iter().find(|f| f.city().id == second).unwrap();
        let mut reports = Reviews::default();
        reports.review(v, safe.city(), &[], &[]);
        let bid = |reports: &Reviews| {
            let military = Military::reviewed(v, safe.city(), &[], Default::default(), reports);
            assert_eq!(military.threat, None);
            let eval = Evaluation::new(v, safe, &outputs, research, military, 0);
            let wall = v.stock_ids().medieval_walls;
            let score = eval.building_at(wall, 10, false);
            (score, eval.stream(42 * 256, 10), eval.stream(66 * 256, 10))
        };
        assert_eq!(v.minor_wall_pressure(second), Some((true, true)));
        let (before, calm, alert) = bid(&reports);
        assert_eq!(before, calm);
        let home = v.own_city(first).unwrap();
        let army = [Sighting {
            damage: 0,
            formation: Default::default(),
            age: 0,
            owner: major,
            side: PlayerKind::Major,
            unit: UnitId::new(1),
            kind: v.stock_ids().horseman,
            plot: home.plot,
        }];
        assert!(reports.review(v, home, &army, &[]).priority().is_some());
        assert_eq!(bid(&reports).0, alert);
        reports.review(v, home, &[], &[]);
        assert_eq!(bid(&reports).0, calm);
    });
}

#[test]
#[ignore = "requires GOTM 228 collections with CityBuild evaluations"]
fn gotm_228_museum_center_evaluations() {
    let d: serde_json::Value = serde_json::from_reader(
        std::fs::File::open(std::env::var("C6_GOTM_228_WORKS").unwrap()).unwrap(),
    )
    .unwrap();
    let first = &d["independent"][0];
    let second = &d["independent"][1];
    assert_eq!(
        (first["threat"].as_i64(), second["threat"].as_i64()),
        (Some(4), Some(-1))
    );
    assert_eq!(second["score"], 630602);
    independent(|v, city, _, _| {
        let (research, outputs) = Research::forecasts(v);
        let forecast = *outputs.iter().find(|f| f.city().id == city).unwrap();
        let eval = Evaluation::new(v, forecast, &outputs, research, Military::default(), 0);
        let rate = first["production"].as_i64().unwrap() as i32;
        for (name, progress, delay, key) in [
            (
                "museum_art",
                first["progress"].as_i64().unwrap() as i32,
                0,
                "score",
            ),
            ("museum_artifact", 0, 10, "archaeology"),
        ] {
            let b = v.rules().buildings.iter().find(|b| b.key == name).unwrap();
            let turn = (b.cost * 256 - progress + rate - 1) / rate + delay;
            assert_ne!(
                v.building_output(city, b.kind).unwrap().culture,
                b.yields.culture
            );
            assert_eq!(
                eval.building_at(b.kind, turn, false),
                first[key].as_i64().unwrap() as i32
            );
        }
    });
}
