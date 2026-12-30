//! The saved sources, chosen owners and displays are independent of the
//! supplied archaeologist arrivals and representative definition rolls.
use super::*;
use crate::state::{
    archaeology::{Record, Source},
    intelligence::{CitizenId, Gossip, Occurrence},
};
use crate::{
    progression::{self, archaeology, works},
    world::spawn_unit,
};
use c6_core::StockRng;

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
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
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

/// Supply both inventories exactly as stored, without attributing any
/// particular transfer orders to Gaul.
pub(super) fn displays(pair: &Value, w: &mut WorldMut<'_>, cities: &[(c6_core::CityId, &Value)]) {
    use crate::state::{
        archaeology::Artifact,
        works::{Authorship, Slot, Venue, Work},
    };
    use c6_rules::{
        WorkKind,
        great_people::individuals,
        works::{Artwork, Object, WorkId},
    };
    let (r, _) = stock_rules();
    let (city, capital) = cities[0];
    assert_eq!(capital["plot"], 3427);
    let art = r
        .buildings
        .iter()
        .find(|b| b.key == "museum_art")
        .unwrap()
        .kind;
    w.add_city_building(city, art);
    let venue = Venue::Building(art);
    assert_eq!(
        pair["landscapes"],
        serde_json::json!([
            [65, "hasegawa_tohaku", 0, 3, 185],
            [19, "kamal_ud_din_behzad", 1, 3, 121],
            [50, "qiu_ying", 2, 6, 164],
        ])
    );
    for (index, row) in pair["landscapes"].as_array().unwrap().iter().enumerate() {
        let person = individuals().find(|(_, p)| row[1] == p.key).unwrap().0;
        let id = WorkId {
            person,
            ordinal: num(&row[2]) as u8,
        };
        assert_eq!(id.object(), Some(Object::Art(Artwork::Landscape)));
        let turn = num(&row[4]);
        w.edit_great_people(|g| g.created.push(id));
        w.edit_works(city, |v| {
            v.push(Work {
                authorship: Some(Authorship {
                    id,
                    origin: PlayerId::new(num(&row[3])),
                    turn,
                }),
                slot: Slot {
                    city,
                    venue,
                    index: index as u8,
                },
                kind: WorkKind::Art,
                creator: UnitId::NONE,
                movable_on: turn + 10,
                artifact: None,
                relic: None,
            })
        });
    }
    let c = w.state().cities().get(city).unwrap();
    assert!(works::themed(r, c, venue));
    let (y, t) = works::owner_output(r, w.state(), c);
    assert_eq!((y.culture, t), (1800, 20));
    let reports = &report(pair, capital)["Tourism"];
    assert_eq!((num(&reports["195"]) - num(&reports["194"])) as i32, t);
    assert_eq!(pair["cultural_heritage"], serde_json::json!([1, 1, 0]));
    // Independent control. Check the Inspiration against the stored flag
    // without assuming when the submitted player earned it.
    let slot = c.works[2].slot;
    works::inspire_if_themed(r, w, slot);
    let d = r.archaeology.unwrap();
    assert!(
        w.state()
            .players()
            .get(A)
            .unwrap()
            .civic_boosts
            .contains(d.heritage.index())
    );
    let (city, record) = cities[2];
    assert_eq!(record["plot"], 2924);
    w.add_city_building(city, d.museum);
    let venue = Venue::Building(d.museum);
    for (index, (source, era, opponent)) in [
        (Source::Village, Era::Ancient, None),
        (
            Source::Battle,
            Era::Medieval,
            Some((PlayerId::new(63), Era::Medieval)),
        ),
        (Source::Camp, Era::Classical, None),
    ]
    .into_iter()
    .enumerate()
    {
        let row = &pair["excavations"][index];
        let turn = num(&row[0]);
        let site = Record {
            plot: PlotId::new(num(&row[1])),
            source,
            actor: PlayerId::new(num(&row[6])),
            era,
            opponent,
        };
        let artifact = Artifact {
            kind: num(&row[3]) as u8,
            origin: PlayerId::new(num(&row[4])),
            site,
            turn,
        };
        w.edit_works(city, |v| {
            v.push(Work {
                authorship: None,
                artifact: Some(artifact),
                relic: None,
                slot: Slot {
                    city,
                    venue,
                    index: index as u8,
                },
                kind: WorkKind::Artifact,
                creator: UnitId::NONE,
                movable_on: turn,
            })
        });
    }
    let c = w.state().cities().get(city).unwrap();
    assert!(!works::themed(r, c, venue));
    let (y, t) = works::owner_output(r, w.state(), c);
    assert_eq!((y.culture, t), (900, 9));
}
