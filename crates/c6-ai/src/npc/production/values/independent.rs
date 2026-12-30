//! Isolate the two CityBuild center calculations from the hidden order dates.
use super::*;
use crate::npc::homeland::Reviews;
use c6_core::{BuildingKind, DistrictKind, TechKind};
use c6_core::{PlayerId, UnitId};
use c6_rules::{Era, Terrain, stock_rules};
use c6_sim::state::{Board, GameState, Player};
use c6_sim::{SimRuntime, lifecycle, visibility};

fn independent(
    saved: Option<&serde_json::Value>,
    test: impl FnOnce(&PlayerView<'_>, &GameState, CityId, CityId, PlayerId),
) {
    let r = stock_rules();
    let mut s = GameState::new(
        1,
        1,
        300,
        Board::new(20, 10, false, Terrain::Plains),
        r.wonders.len(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
            c6_core::GovernmentKind::Chiefdom,
        ))
    };
    let major = add(PlayerKind::Major);
    let actor = add(PlayerKind::FreeCities);
    let mut found =
        |q| lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, PlotId::new(q), String::new());
    let first = found(104);
    let second = found(116);
    w.edit_city(first, |c| c.population = 7);
    w.edit_city(second, |c| c.population = 4);
    let center = w.state().cities().get(first).unwrap().districts[0];
    let template = *w.state().districts().get(center).unwrap();
    w.insert_district(c6_sim::state::District {
        plot: PlotId::new(105),
        kind: DistrictKind::TheaterSquare,
        ..template
    });
    let museum = r
        .available_buildings()
        .find(|b| b.key == "museum_art")
        .unwrap();
    w.player_mut(actor)
        .unwrap()
        .civics
        .insert(museum.prereq_civic.unwrap().index());
    w.player_mut(actor)
        .unwrap()
        .techs
        .insert(TechKind::Writing.index());
    w.add_city_building(second, BuildingKind::AncientWalls);
    w.player_mut(major).unwrap().highest_melee_strength = 75;
    w.player_mut(actor).unwrap().era = Era::Modern;
    w.player_mut(actor)
        .unwrap()
        .techs
        .insert(TechKind::Castles.index());
    if let Some(saved) = saved {
        use c6_sim::state::congress::{Resolution, Target};
        w.congress_mut().resolutions.push(Resolution {
            target: Target::District(DistrictKind::CityCenter),
            support: true,
        });
        for (index, (id, kind)) in [(first, museum.kind), (second, BuildingKind::MedievalWalls)]
            .into_iter()
            .enumerate()
        {
            let ticks = saved[index]["progress"].as_i64().unwrap() as i32 * 25;
            w.edit_city(id, |c| {
                c.queue.push(c6_sim::state::ProductionOrder {
                    item: ProductionItem::Building(kind),
                    cost: r.building(kind).cost * 100,
                    progress: ticks / 64,
                    fraction: (ticks % 64) as u8,
                })
            });
        }
    }
    let rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(&mut w);
    let v = PlayerView::new(c6_sim::World::from_parts(r, &s, &rt), actor).unwrap();
    test(&v, &s, first, second, major);
}

#[test]
fn wartime_wall_value_uses_other_cities_reviews_and_training_history_without_sightings() {
    independent(None, |v, _, first, second, major| {
        let (research, outputs) = Research::forecasts(v);
        let safe = *outputs.iter().find(|f| f.city().id == second).unwrap();
        let mut reports = Reviews::default();
        reports.review(v, safe.city(), &[], &[]);
        let bid = |reports: &Reviews| {
            let military = Military::reviewed(v, safe.city(), &[], Default::default(), reports);
            assert_eq!(military.threat, None);
            let eval = Evaluation::new(v, safe, &outputs, research, military, 0);
            let wall = BuildingKind::MedievalWalls;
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
            kind: c6_core::UnitKind::Horseman,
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
    independent(Some(&d["independent"]), |v, state, city, other, _| {
        let (research, outputs) = Research::forecasts(v);
        // Neither city has a Campus. Both know Writing and both are
        // building something else. Charge a switch for each missing step.
        let library = v.rules().building(BuildingKind::Library);
        for (id, saved) in [(city, first), (other, second)] {
            let forecast = *outputs.iter().find(|f| f.city().id == id).unwrap();
            let eval = Evaluation::new(v, forecast, &outputs, research, Military::default(), 0);
            let rate = saved["production"].as_i64().unwrap() as i32;
            let turns = |cost| (cost * 256 + rate - 1) / rate;
            let campus = d["campus_cost"].as_i64().unwrap() as i32;
            let start = turns(campus) + 10 + turns(library.cost) + 10;
            assert_eq!(
                eval.building_at(BuildingKind::Library, start, false),
                saved["library"].as_i64().unwrap() as i32
            );
        }
        let forecast = *outputs.iter().find(|f| f.city().id == city).unwrap();
        let eval = Evaluation::new(v, forecast, &outputs, research, Military::default(), 0);
        let turns = |city, kind, row: &serde_json::Value| {
            c6_sim::economy::production_turns_q8(
                v.rules(),
                state,
                city,
                ProductionItem::Building(kind),
                row["production"].as_i64().unwrap(),
                0,
            )
            .unwrap()
        };
        for (name, delay, key) in [
            ("museum_art", 0, "score"),
            ("museum_artifact", 10, "archaeology"),
        ] {
            let b = v
                .rules()
                .available_buildings()
                .find(|b| b.key == name)
                .unwrap();
            let turn = turns(eval.c, b.kind, first) + delay;
            assert_ne!(
                v.building_output(city, b.kind).unwrap().culture,
                b.yields.culture
            );
            assert_eq!(
                eval.building_at(b.kind, turn, false),
                first[key].as_i64().unwrap() as i32
            );
        }
        let safe = *outputs.iter().find(|f| f.city().id == other).unwrap();
        assert_eq!(v.minor_wall_pressure(other), Some((true, true)));
        let mut military = Military::default();
        military.any_threat = first["threat"].as_i64().unwrap() >= 0;
        let eval = Evaluation::new(v, safe, &outputs, research, military, 0);
        let turn = turns(eval.c, BuildingKind::MedievalWalls, second);
        assert_eq!(turn, 5);
        assert_eq!(
            eval.building_at(BuildingKind::MedievalWalls, turn, false),
            second["score"].as_i64().unwrap() as i32
        );
    });
}

#[test]
fn completed_host_and_research_control_era_credit_independently_of_build_orders() {
    let r = stock_rules();
    let museum = r
        .available_buildings()
        .find(|b| b.key == "museum_art")
        .unwrap();
    for (complete, known) in [(false, true), (true, false), (true, true)] {
        with_city(
            |w, p, city| {
                let center = w.state().cities().get(city).unwrap().districts[0];
                let template = *w.state().districts().get(center).unwrap();
                for (kind, plot) in [
                    (DistrictKind::TheaterSquare, 54),
                    (DistrictKind::Campus, 56),
                ] {
                    w.insert_district(c6_sim::state::District {
                        plot: PlotId::new(plot),
                        kind,
                        completed: complete,
                        pillaged: complete,
                        ..template
                    });
                }
                let player = w.player_mut(p).unwrap();
                player.era = Era::Modern;
                if known {
                    player.civics.insert(museum.prereq_civic.unwrap().index());
                    player.techs.insert(TechKind::Writing.index());
                }
            },
            |eval| {
                for b in [museum, r.building(BuildingKind::Library)] {
                    assert_eq!(eval.building_era_bonus_applies(b), complete && known);
                    assert!(
                        eval.v
                            .production_cost(eval.c.id, ProductionItem::Building(b.kind))
                            .is_none()
                    );
                }
                let income = if complete && known { 7 } else { 2 };
                assert_eq!(
                    eval.building_at(BuildingKind::Library, 5, false),
                    eval.stream(income * 256, 5)
                );
            },
        );
    }
}
