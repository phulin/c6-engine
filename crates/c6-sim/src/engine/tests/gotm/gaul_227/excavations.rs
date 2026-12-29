//! The saved sources, chosen owners and displays are independent of the
//! supplied archaeologist arrivals and representative definition rolls.
use super::*;
use crate::{
    progression::{self, archaeology, works},
    world::spawn_unit,
};
use c6_core::StockRng;
use c6_state::{
    archaeology::{Record, Source},
    intelligence::{CitizenId, Gossip, Occurrence},
};

#[test]
#[ignore = "requires volcanoes_227.py"]
fn gotm_227_excavation_reports_and_museum() {
    let pair = pair();
    assert_eq!(
        pair["excavations"],
        serde_json::json!([
            [180, 3169, 61, 2, 0, 1, 0, 0, -1, null],
            [183, 3677, 62, 14, 63, 3, 0, 2, 63, 2],
            [190, 3833, 72, 8, 1, 2, 1, 1, -1, null],
        ])
    );
    assert!(
        pair["eurekas"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "TECH_COMBUSTION")
    );
    assert!(
        pair["actions"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!([
                182,
                "RESEARCH_TECH",
                "TECH_COMBUSTION"
            ]))
    );
    let (r, i) = stock_rules();
    let d = r.archaeology.unwrap();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(2924),
        String::new(),
    );
    let reports = report(&pair, &pair["cities"][2]);
    assert_eq!(reports["plot"], 2924);
    w.add_city_building(city, d.museum);
    w.player_mut(A).unwrap().insert_civic(d.history);
    actions::contact(&mut w, 2);
    let unit = spawn_unit(r, &mut w, A, d.archaeologist, PlotId::new(3169), None);
    archaeology::assign(r, &mut w, city, d.archaeologist, unit);
    // Citizen list index for the stored Gaul modern female 9.
    w.edit_archaeology(|a| a.assignments[0].citizen = CitizenId(38));
    let mut events = Vec::new();
    crate::engine::turn::income::report_progress(&mut w, &mut events);
    let barb = PlayerId::new(63);
    let rival = PlayerId::new(1);
    for (n, (source, actor, era, opponent, seed)) in [
        (Source::Village, A, Era::Ancient, None, 2),
        (
            Source::Battle,
            A,
            Era::Medieval,
            Some((barb, Era::Medieval)),
            11,
        ),
        (Source::Camp, rival, Era::Classical, None, 3),
    ]
    .into_iter()
    .enumerate()
    {
        let row = &pair["excavations"][n];
        let turn = num(&row[0]);
        let plot = PlotId::new(num(&row[1]));
        let origin = PlayerId::new(num(&row[4]));
        let site = Record {
            plot,
            source,
            actor,
            era,
            opponent,
        };
        w.set_turn(turn);
        w.set_resource(plot, d.antiquity);
        w.edit_archaeology(|a| a.sites.push(site));
        if n != 0 {
            w.move_unit(unit, plot);
        }
        w.edit_unit(unit, |u| {
            u.movement = u.movement_start;
            u.has_moved = false;
        });
        assert_eq!(archaeology::extractable(r, w.state(), A, unit), Some(site));
        // Each era's five definitions are still unused at this dig.
        *w.gameplay_rng() = StockRng::from_seed(seed);
        events.clear();
        let artifact = archaeology::extract(r, &mut w, A, unit, site, &mut events);
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        assert_eq!(artifact.kind as u32, num(&row[3]));
        assert_eq!(artifact.origin, actor);
        assert_eq!(
            &events[..2],
            &[
                GameEvent::ArtifactChoiceRequired { player: A },
                GameEvent::ArtifactExtracted { unit, artifact }
            ]
        );
        assert!(matches!(
            events[2],
            GameEvent::EraScoreAwarded {
                player: A,
                points: 1,
                dedication: None,
                ..
            }
        ));
        assert_eq!(
            events
                .iter()
                .any(|e| matches!(e, GameEvent::ResearchBoosted { .. })),
            n == 0
        );
        let Occurrence::Incident(item) = w.state().intelligence().occurrences().last().unwrap()
        else {
            panic!()
        };
        assert_eq!(
            (item.turn, item.subject, item.kind),
            (turn, A, Gossip::Artifact(artifact.kind))
        );
        assert!(archaeology::choices(w.state(), A).any(|p| p == origin));
        events.clear();
        let work = archaeology::choose(r, &mut w, A, origin, &mut events).unwrap();
        let placed = work.artifact.unwrap();
        assert_eq!(placed.origin, origin);
        assert_eq!(work.slot.index as usize, n);
        assert_eq!(
            w.state().archaeology().excavation(placed).unwrap().citizen,
            CitizenId(38)
        );
        assert_eq!(events[0], GameEvent::ArtifactPlaced { work });
        assert_eq!(
            events.contains(&GameEvent::UnitDisbanded { player: A, unit }),
            n == 2
        );
        let c = w.state().cities().get(city).unwrap();
        let tourism = works::owner_output(r, w.state(), c).1;
        assert_eq!(
            tourism,
            (num(&reports["Tourism"][(turn + 1).to_string()]) - num(&reports["Tourism"]["180"]))
                as i32
        );
        if n == 0 {
            w.set_turn(182);
            progression::grant_technology(r, &mut w, A, d.combustion);
            crate::engine::turn::income::report_progress(&mut w, &mut events);
        }
    }
    assert!(w.state().units().get(unit).is_none());
}

#[test]
fn extraction_signal_precedes_combustion_and_retires_in_local_slot_order() {
    let (r, i) = stock_rules();
    let d = r.archaeology.unwrap();
    let mut s = GameState::new(
        1,
        1,
        500,
        Board::new(10, 10, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for kind in [PlayerKind::Major, PlayerKind::CityState] {
        w.add_player(Player::new(
            PlayerId::NONE,
            String::new(),
            kind,
            100,
            r.techs.len(),
            r.civics.len(),
            r.units.len(),
            r.resources.len(),
            i.chiefdom,
        ));
    }
    actions::contact(&mut w, 3);
    let minor = PlayerId::new(1);
    let city = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        A,
        UnitId::NONE,
        PlotId::new(22),
        String::new(),
    );
    let other = crate::lifecycle::apply_found_city(
        r,
        i,
        &mut w,
        minor,
        UnitId::NONE,
        PlotId::new(77),
        String::new(),
    );
    w.add_city_building(city, d.museum);
    w.add_city_building(other, d.museum);
    let reserved = spawn_unit(r, &mut w, A, i.scout, PlotId::new(29), None);
    let older = spawn_unit(r, &mut w, A, d.archaeologist, PlotId::new(23), None);
    w.remove_unit(reserved);
    let newer = spawn_unit(r, &mut w, A, d.archaeologist, PlotId::new(24), None);
    let outside = spawn_unit(r, &mut w, minor, d.archaeologist, PlotId::new(76), None);
    for (id, home) in [(older, city), (newer, city), (outside, other)] {
        archaeology::assign(r, &mut w, home, d.archaeologist, id);
    }
    let t = r.tech(d.combustion);
    let price = progression::scaled_research_cost(t.cost, t.era, w.state().world_era());
    let mut p = w.player_mut(A).unwrap();
    p.set_current_tech(Some(d.combustion));
    p.set_tech_progress_precise(d.combustion.index(), i64::from(price) * 64 - 1);
    w.edit_age(A, |a| {
        a.dedications.insert(Dedication::WishYouWereHere as usize);
    });
    let mut events = Vec::new();
    crate::engine::turn::income::report_progress(&mut w, &mut events);
    for (actor, unit, q) in [
        (A, older, 23),
        (A, older, 25),
        (A, older, 26),
        (minor, outside, 76),
    ] {
        let plot = PlotId::new(q);
        let site = Record {
            plot,
            source: Source::Village,
            actor,
            era: Era::Ancient,
            opponent: None,
        };
        if q == 25 || q == 26 {
            w.move_unit(unit, plot);
        }
        w.set_resource(plot, d.antiquity);
        w.edit_archaeology(|a| a.sites.push(site));
        let start = w.state().intelligence().occurrences().len();
        events.clear();
        archaeology::extract(r, &mut w, actor, unit, site, &mut events);
        crate::engine::turn::income::report_progress(&mut w, &mut events);
        let news = &w.state().intelligence().occurrences()[start..];
        if q == 23 {
            let kinds: Vec<_> = news
                .iter()
                .filter_map(|event| match event {
                    Occurrence::Incident(item) => Some(item.kind),
                    _ => None,
                })
                .collect();
            assert!(
                matches!(kinds.as_slice(), [Gossip::Artifact(_), Gossip::Technology(k)] if *k == d.combustion),
                "{kinds:?}"
            );
            assert!(
                matches!(
                    events.as_slice(),
                    [
                        GameEvent::ArtifactChoiceRequired { .. },
                        GameEvent::ArtifactExtracted { .. },
                        GameEvent::EraScoreAwarded {
                            dedication: Some(Dedication::WishYouWereHere),
                            ..
                        },
                        GameEvent::EraScoreAwarded {
                            dedication: None,
                            ..
                        },
                        GameEvent::ResearchBoosted { .. },
                        ..
                    ]
                ),
                "{events:?}"
            );
        }
        if actor == minor {
            assert!(news.is_empty());
        }
        events.clear();
        archaeology::choose(r, &mut w, actor, actor, &mut events).unwrap();
        if q == 26 {
            assert_eq!(
                &events[1..],
                &[
                    GameEvent::UnitDisbanded {
                        player: A,
                        unit: newer
                    },
                    GameEvent::UnitDisbanded {
                        player: A,
                        unit: older
                    }
                ]
            );
        }
    }
}
