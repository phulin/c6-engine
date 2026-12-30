//! Isolate the two CityBuild center calculations from the hidden order dates.
use super::*;
use crate::npc::homeland::Reviews;
use c6_core::{BuildingKind, DistrictKind, TechKind};
use c6_core::{PlayerId, UnitId};
use c6_rules::{Era, Terrain, stock_rules};
use c6_sim::state::{Board, GameState, Player};
use c6_sim::{lifecycle, visibility};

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
    w.edit_player_facts(actor, |facts| {
        facts.civics.insert(museum.prereq_civic.unwrap().index())
    });
    w.edit_player_facts(actor, |facts| facts.techs.insert(TechKind::Writing.index()));
    w.add_city_building(second, BuildingKind::AncientWalls);
    w.edit_player(major, |player| player.highest_melee_strength = 75);
    w.edit_player_facts(actor, |facts| facts.era = Era::Modern);
    w.edit_player_facts(actor, |facts| facts.techs.insert(TechKind::Castles.index()));
    if let Some(saved) = saved {
        use c6_sim::state::congress::{Resolution, Target};
        w.edit_congress(|congress| {
            congress.resolutions.push(Resolution {
                target: Target::District(DistrictKind::CityCenter),
                support: true,
            })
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
    visibility::refresh_all(&mut w);
    let sim = c6_sim::Simulator::from_snapshot(s.clone());
    let v = PlayerView::from_simulator(&sim, actor).unwrap();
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
                w.edit_player_facts(p, |player| {
                    player.era = Era::Modern;
                    if known {
                        player.civics.insert(museum.prereq_civic.unwrap().index());
                        player.techs.insert(TechKind::Writing.index());
                    }
                })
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
