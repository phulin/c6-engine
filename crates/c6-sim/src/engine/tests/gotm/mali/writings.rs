//! The T239 regular session and the T240 creators in 785829.
use super::*;
use crate::state::{
    congress::{Resolution, Target, WorkObject},
    great_people::{Offer, Past},
    works::{Authorship, Slot, Venue, Work},
};
use crate::{
    progression::{
        culture,
        great_people::{self, actions},
        works,
    },
    world::spawn_unit,
};
use c6_core::{BuildingKind, DistrictKind, TechKind};
use c6_rules::{great_people::individuals, works::WorkId};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_writing_resolution_and_unfinished_creators() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let person = |key: &str| individuals().find(|(_, p)| p.key == key).unwrap().0;
    let building = |key: &str| r.buildings.iter().find(|b| b.key == key).unwrap().kind;
    let amphitheater = building("amphitheater");
    let home = shows::found(&mut w, actor, 3059);
    let taj = r.wonders.iter().find(|d| d.key == "taj_mahal").unwrap();
    assert_eq!(
        pair["end"]["plots"][2976]["wonder_type"],
        "BUILDING_TAJ_MAHAL"
    );
    w.complete_wonder(taj.kind, home, PlotId::new(2976));
    let mut theater = |center, site| {
        let city = shows::found(&mut w, actor, center);
        let plot = PlotId::new(site);
        w.set_feature(plot, Feature::None);
        economy::complete_item(
            &mut w,
            city,
            ProductionItem::District {
                kind: DistrictKind::TheaterSquare,
                plot,
            },
        );
        economy::create_building(&mut w, city, amphitheater);
        (city, plot)
    };
    let (first_display, _) = theater(2888, 2971);
    let (city, _) = theater(2708, 2791);
    let (wells, writing) = theater(3476, 3477);
    let (joplin, music) = theater(3649, 3648);
    let broadcast = building("broadcast_center");
    let museum = building("museum_art");
    economy::create_building(&mut w, first_display, museum);
    economy::create_building(&mut w, first_display, broadcast);
    w.add_city_building(joplin, broadcast);
    // Serial 2081 fixes Gold patronage, city and score. Supply a sufficient
    // treasury and zero points. Neither balance follows from the Moment.
    w.set_turn(234);
    w.edit_city(joplin, |c| c.population = 13);
    let id = person("scott_joplin");
    let class = id.definition().unwrap().class;
    w.edit_great_people(|g| {
        g.current[class as usize] = Some(Offer {
            person: id,
            cost: 660,
            claimant: None,
            passed: Default::default(),
        })
    });
    w.player_mut(actor).unwrap().set_gold(2_000_000);
    let patronize = great_people::Order::Patronize(id, great_people::Currency::Gold);
    let score = |s: &GameState| s.players().get(actor).unwrap().ages.era_score;
    let initial = score(w.state());
    great_people::validate(r, w.state(), actor, patronize).unwrap();
    great_people::apply(&mut w, actor, patronize);
    assert_eq!(score(w.state()) - initial, 4);
    let past = w.state().great_people().past.last().unwrap();
    assert_eq!((past.turn, past.person, past.cost), (234, id, 660));
    let composer = past.recipient.unwrap().1;
    let u = w.state().units().get(composer).unwrap();
    assert_eq!(u.plot, PlotId::new(3649));
    assert!(u.movement.is_zero() && u.has_moved && u.acted_this_turn);
    let rt = SimRuntime::rebuild(w.state());
    assert!(
        crate::movement::prepare_step(
            crate::World::from_parts(r, w.state(), &rt),
            actor,
            composer,
            music
        )
        .is_err()
    );
    // Supply readiness and an adjacent publication site. The dates and
    // end displays are recorded, the site and transfer turn are open.
    let refresh = |w: &mut crate::WorldMut<'_>| {
        w.edit_unit(composer, |u| {
            u.movement = u.movement_start;
            u.has_moved = false;
            u.acted_this_turn = false;
        })
    };
    w.set_turn(235);
    refresh(&mut w);
    let rt = SimRuntime::rebuild(w.state());
    let step = crate::movement::prepare_step(
        crate::World::from_parts(r, w.state(), &rt),
        actor,
        composer,
        music,
    )
    .unwrap();
    crate::movement::apply_step(&mut w, step);
    let rt = SimRuntime::rebuild(w.state());
    actions::prepare(crate::World::from_parts(r, w.state(), &rt), actor, composer)
        .unwrap()
        .apply(&mut w, actor, &mut vec![]);
    let first = w.state().cities().get(joplin).unwrap().works[0];
    assert_eq!(
        first.authorship,
        Some(Authorship {
            id: WorkId {
                person: id,
                ordinal: 0
            },
            origin: actor,
            turn: 235
        })
    );
    let transfer = works::Order::Move {
        from: first.slot,
        to: Slot {
            city: first_display,
            venue: Venue::Building(broadcast),
            index: 0,
        },
    };
    // Isolate the two writings displayed at 2708 at submission. Their
    // creation dates and origins are known. Earlier display dates are not.
    let display = |w: &mut crate::WorldMut<'_>, city, index, key: &str, origin, turn| {
        let id = WorkId {
            person: person(key),
            ordinal: 0,
        };
        w.edit_great_people(|g| g.created.push(id));
        w.edit_works(city, |v| {
            v.push(Work {
                slot: Slot {
                    city,
                    venue: Venue::Building(amphitheater),
                    index,
                },
                creator: UnitId::NONE,
                authorship: Some(Authorship {
                    id,
                    origin: PlayerId::new(origin),
                    turn,
                }),
                kind: c6_rules::WorkKind::Writing,
                movable_on: turn,
                relic: None,
                artifact: None,
            })
        });
    };
    display(&mut w, city, 0, "geoffrey_chaucer", 2, 105);
    display(&mut w, city, 1, "sun_tzu", 1, 118);
    let mut p = w.player_mut(actor).unwrap();
    p.insert_tech(TechKind::Printing);
    p.insert_tech(TechKind::Computers);
    p.insert_civic(
        r.civics
            .iter()
            .find(|c| c.key == "environmentalism")
            .unwrap()
            .kind,
    );
    w.set_turn(239);
    w.edit_congress(|c| {
        c.resolutions.push(Resolution {
            target: Target::Heritage(WorkObject::Writing),
            support: true,
        })
    });
    let rate = |s: &GameState| culture::city_tourism_per_turn(r, s, city).unwrap();
    let before = rate(w.state());
    w.edit_congress(|c| c.resolutions.clear());
    let after = rate(w.state());
    assert_eq!((before, after), (18, 12));
    for center in [3476, 2708, 3649, 2896, 2288, 3885] {
        let row = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["plot"] == center && v["Tourism"]["240"].is_number())
            .unwrap();
        assert_eq!(
            num(&row["Tourism"]["239"]) - num(&row["Tourism"]["240"]),
            (before - after) as u32
        );
    }
    // Retain the T234 musician. Supply Wells's arrival at his final venue.
    w.set_turn(240);
    culture::settle_tourism(&mut w, actor);
    works::validate(r, w.state(), actor, transfer).unwrap();
    works::apply(&mut w, transfer, &mut Vec::new());
    refresh(&mut w);
    let writer = person("hg_wells");
    let kind = r.great_people_units[writer.definition().unwrap().class as usize].unwrap();
    let author = spawn_unit(&mut w, actor, kind, writing, None);
    w.edit_great_people(|g| {
        g.past.push(Past {
            cost: 1245,
            person: writer,
            turn: 231,
            recipient: Some((actor, author)),
        })
    });
    for (person, destination, creator, ordinal) in
        [(id, joplin, composer, 1), (writer, wells, author, 0)]
    {
        w.edit_unit(creator, |u| u.charges = 1);
        assert!(works::creation(r, w.state(), actor, creator).is_none());
        w.edit_unit(creator, |u| u.charges = 0);
        let work = works::creation(r, w.state(), actor, creator).unwrap();
        assert_eq!(work.slot.city, destination);
        assert_eq!(work.authorship.unwrap().id, WorkId { person, ordinal });
        let rt = SimRuntime::rebuild(w.state());
        actions::prepare(crate::World::from_parts(r, w.state(), &rt), actor, creator)
            .unwrap()
            .apply(&mut w, actor, &mut vec![]);
        assert!(
            w.state()
                .cities()
                .get(destination)
                .unwrap()
                .works
                .contains(&work)
        );
        assert!(
            actions::prepare(crate::World::from_parts(r, w.state(), &rt), actor, creator).is_none()
        );
        let unit = w.state().units().get(creator).unwrap();
        assert_eq!(unit.charges, 0);
        assert!(unit.movement.is_zero());
        assert_eq!(
            works::remaining_works(w.state(), person).collect::<Vec<_>>(),
            [WorkId {
                person,
                ordinal: ordinal + 1
            }]
        );
    }

    // Supply the two imported writings and the artist's arrival after
    // settlement. No items or venues are identified by the deal gossip.
    display(&mut w, first_display, 0, "miguel_de_cervantes", 7, 147);
    display(&mut w, first_display, 1, "qu_yuan", 4, 83);
    recorded_policy(&mut w, "heritage_tourism", None);
    recorded_policy(&mut w, "satellite_broadcasts", None);
    // Complete the other two submitted locations. Work 126 is a
    // transferred relic. Its acquisition and earlier display are undated.
    republic::district(
        &pair,
        &mut w,
        first_display,
        2973,
        DistrictKind::HolySite,
        "DISTRICT_HOLY_SITE",
    );
    for b in [
        BuildingKind::AncientWalls,
        BuildingKind::MedievalWalls,
        BuildingKind::RenaissanceWalls,
        building("temple"),
        building("cathedral"),
    ] {
        economy::create_building(&mut w, first_display, b);
    }
    w.player_mut(actor).unwrap().insert_civic(
        r.civics
            .iter()
            .find(|c| c.key == "conservation")
            .unwrap()
            .kind,
    );
    let greco = WorkId {
        person: person("el_greco"),
        ordinal: 0,
    };
    w.edit_great_people(|g| g.created.push(greco));
    w.edit_works(first_display, |v| {
        for (key, kind, authorship, relic, movable_on) in [
            ("temple", c6_rules::WorkKind::Relic, None, Some(12), 220),
            (
                "cathedral",
                c6_rules::WorkKind::Art,
                Some(Authorship {
                    id: greco,
                    origin: actor,
                    turn: 177,
                }),
                None,
                187,
            ),
        ] {
            v.push(Work {
                slot: Slot {
                    city: first_display,
                    venue: Venue::Building(building(key)),
                    index: 0,
                },
                creator: UnitId::NONE,
                authorship,
                kind,
                movable_on,
                relic,
                artifact: None,
            });
        }
    });
    let sample = &pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 2888)
        .unwrap()["Tourism"];
    let person = person("edmonia_lewis");
    let class = person.definition().unwrap().class;
    let site = PlotId::new(2971);
    let unit = spawn_unit(
        &mut w,
        actor,
        r.great_people_units[class as usize].unwrap(),
        site,
        None,
    );
    w.edit_great_people(|g| {
        g.past.push(Past {
            cost: 1245,
            person,
            turn: 232,
            recipient: Some((actor, unit)),
        })
    });
    let ledger = |s: &GameState| {
        s.players()
            .get(actor)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|l| l.plot == site)
            .map_or(0, |l| l.lifetime)
    };
    assert_eq!(ledger(w.state()), 0);
    for (ordinal, lifetime) in [(0, 36), (1, 75), (2, 117)] {
        if ordinal > 0 {
            w.edit_unit(unit, |u| {
                u.movement = u.movement_start;
                u.has_moved = false;
                u.acted_this_turn = false;
            });
        }
        let work = works::creation(r, w.state(), actor, unit).unwrap();
        assert_eq!(
            work.slot,
            Slot {
                city: first_display,
                venue: Venue::Building(museum),
                index: ordinal
            }
        );
        assert_eq!(work.authorship.unwrap().id, WorkId { person, ordinal });
        assert_eq!(work.movable_on, 250 + u32::from(ordinal));
        let rt = SimRuntime::rebuild(w.state());
        actions::prepare(crate::World::from_parts(r, w.state(), &rt), actor, unit)
            .unwrap()
            .apply(&mut w, actor, &mut vec![]);
        assert_eq!(w.state().units().get(unit).is_none(), ordinal == 2);
        w.set_turn(241 + u32::from(ordinal));
        culture::settle_tourism(&mut w, actor);
        assert_eq!(ledger(w.state()), lifetime);
        let rate = culture::city_tourism_per_turn(r, w.state(), first_display).unwrap();
        assert_eq!(rate, [63, 66, 69][ordinal as usize]);
        assert_eq!(
            num(&sample[(241 + u32::from(ordinal)).to_string()]) as i32 - rate,
            if ordinal == 1 { 3 } else { 0 }
        );
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_cantemir_and_the_submitted_displays_at_2387() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let home = shows::found(&mut w, actor, 3059);
    let city = shows::found(&mut w, actor, 2387);
    let bank = PlotId::new(2303);
    w.player_mut(actor)
        .unwrap()
        .unique_districts_mut()
        .insert(republic::hub().index());
    let person = |key: &str| individuals().find(|(_, p)| p.key == key).unwrap().0;
    let building = |key: &str| r.buildings.iter().find(|b| b.key == key).unwrap().kind;
    republic::district(
        &pair,
        &mut w,
        city,
        2303,
        republic::hub(),
        "DISTRICT_SUGUBA",
    );
    // Supply Medici's arrival at the Bank. Only Cantemir's T172
    // recruitment location is fixed by the creator Moment here.
    w.set_turn(172);
    let merchant = person("giovanni_de_medici");
    let def = merchant.definition().unwrap();
    let unit = spawn_unit(
        &mut w,
        actor,
        r.great_people_units[def.class as usize].unwrap(),
        bank,
        None,
    );
    w.edit_unit(unit, |u| u.charges = def.action_charges);
    w.edit_great_people(|g| {
        g.past.push(Past {
            cost: 310,
            person: merchant,
            turn: 140,
            recipient: Some((actor, unit)),
        })
    });
    let rt = SimRuntime::rebuild(w.state());
    actions::prepare(crate::World::from_parts(r, w.state(), &rt), actor, unit)
        .unwrap()
        .apply(&mut w, actor, &mut vec![]);
    // A Gold or Faith grant cannot publish on its recruitment turn.
    let id = person("dimitrie_cantemir");
    let class = id.definition().unwrap().class;
    w.change_person_points(actor, class, 42_000);
    w.edit_great_people(|g| {
        g.current[class as usize] = Some(Offer {
            person: id,
            cost: 420,
            claimant: Some(actor),
            passed: Default::default(),
        })
    });
    let recruit = great_people::Order::Recruit(id);
    great_people::validate(r, w.state(), actor, recruit).unwrap();
    great_people::apply(&mut w, actor, recruit);
    let composer = w
        .state()
        .great_people()
        .past
        .last()
        .unwrap()
        .recipient
        .unwrap()
        .1;
    let u = w.state().units().get(composer).unwrap();
    assert_eq!(u.plot, PlotId::new(3059));
    assert!(!u.movement.is_zero() && !u.has_moved && !u.acted_this_turn);
    let first = Slot {
        city,
        venue: Venue::Building(BuildingKind::Bank),
        index: 0,
    };
    let palace = Slot {
        city: home,
        venue: Venue::Building(BuildingKind::Palace),
        index: 0,
    };
    // Hold the composer at his recorded origin. An available Palace
    // slot and both immediate transfers are controlled inputs.
    for ordinal in 0..3u8 {
        if ordinal > 0 {
            w.set_turn(172 + u32::from(ordinal));
            culture::settle_tourism(&mut w, actor);
            w.edit_unit(composer, |u| {
                u.movement = u.movement_start;
                u.has_moved = false;
                u.acted_this_turn = false;
            });
        }
        let rt = SimRuntime::rebuild(w.state());
        actions::prepare(crate::World::from_parts(r, w.state(), &rt), actor, composer)
            .unwrap()
            .apply(&mut w, actor, &mut vec![]);
        if ordinal < 2 {
            let u = w.state().units().get(composer).unwrap();
            assert!(u.movement.is_zero() && u.has_moved && u.acted_this_turn);
            let transfer = works::Order::Move {
                from: palace,
                to: Slot {
                    index: ordinal,
                    ..first
                },
            };
            works::validate(r, w.state(), actor, transfer).unwrap();
            works::apply(&mut w, transfer, &mut Vec::new());
            assert!(works::creation(r, w.state(), actor, composer).is_none());
        }
    }
    assert!(w.state().units().get(composer).is_none());
    for (slot, ordinal) in [(first, 0), (Slot { index: 1, ..first }, 1), (palace, 2)] {
        let work = w
            .state()
            .cities()
            .get(slot.city)
            .unwrap()
            .works
            .iter()
            .find(|work| work.slot == slot)
            .unwrap();
        assert_eq!(
            work.authorship,
            Some(Authorship {
                id: WorkId {
                    person: person("dimitrie_cantemir"),
                    ordinal
                },
                origin: actor,
                turn: 172 + u32::from(ordinal),
            })
        );
    }

    // Research and cultural progress precede RecordTourism. Card edits
    // happen after that activation. Hold both Bank slots fixed throughout.
    let environmentalism = r
        .civics
        .iter()
        .find(|c| c.key == "environmentalism")
        .unwrap()
        .kind;
    for turn in 175..243 {
        w.set_turn(turn);
        if turn == 209 {
            w.player_mut(actor)
                .unwrap()
                .insert_tech(TechKind::Computers);
        }
        if turn == 237 {
            w.player_mut(actor).unwrap().insert_civic(environmentalism);
        }
        culture::settle_tourism(&mut w, actor);
        if turn == 217 {
            recorded_policy(&mut w, "satellite_broadcasts", None);
        }
    }
    let bank_total = |s: &GameState| {
        s.players()
            .get(actor)
            .unwrap()
            .tourism
            .locations
            .iter()
            .find(|l| l.plot == bank)
            .unwrap()
            .lifetime
    };
    let before = bank_total(w.state());
    w.set_turn(243);
    republic::district(
        &pair,
        &mut w,
        city,
        2470,
        DistrictKind::TheaterSquare,
        "DISTRICT_THEATER",
    );
    republic::district(
        &pair,
        &mut w,
        city,
        2302,
        DistrictKind::HolySite,
        "DISTRICT_HOLY_SITE",
    );
    for b in [
        BuildingKind::AncientWalls,
        BuildingKind::MedievalWalls,
        BuildingKind::RenaissanceWalls,
        building("amphitheater"),
        building("museum_art"),
        building("broadcast_center"),
        building("cathedral"),
    ] {
        economy::create_building(&mut w, city, b);
    }
    for (venue, index, key, ordinal, origin, turn) in [
        ("amphitheater", 0, "qu_yuan", 1, 4, 93),
        ("amphitheater", 1, "li_bai", 1, 3, 173),
        ("museum_art", 0, "angelica_kauffman", 2, 0, 210),
        ("museum_art", 1, "sofonisba_anguissola", 1, 5, 220),
        ("museum_art", 2, "kamal_ud_din_behzad", 2, 0, 156),
        ("cathedral", 0, "rembrandt_van_rijn", 2, 0, 193),
        ("broadcast_center", 0, "wolfgang_amadeus_mozart", 1, 0, 207),
    ] {
        let id = WorkId {
            person: person(key),
            ordinal,
        };
        let kind = id.object().unwrap().kind();
        w.edit_great_people(|g| g.created.push(id));
        w.edit_works(city, |v| {
            v.push(Work {
                slot: Slot {
                    city,
                    venue: Venue::Building(building(venue)),
                    index,
                },
                creator: UnitId::NONE,
                authorship: Some(Authorship {
                    id,
                    origin: PlayerId::new(origin),
                    turn,
                }),
                kind,
                movable_on: turn
                    + if kind == c6_rules::WorkKind::Art {
                        10
                    } else {
                        0
                    },
                relic: None,
                artifact: None,
            })
        });
    }
    recorded_policy(&mut w, "heritage_tourism", None);
    let mut p = w.player_mut(actor).unwrap();
    p.insert_tech(TechKind::Printing);
    p.insert_civic(
        r.civics
            .iter()
            .find(|c| c.key == "conservation")
            .unwrap()
            .kind,
    );
    let eiffel = r
        .wonders
        .iter()
        .find(|d| d.collection_index == 72)
        .unwrap()
        .kind;
    w.complete_wonder(eiffel, home, PlotId::new(3060));
    for q in [2556, 2637].map(PlotId::new) {
        w.transfer_territory(city, q);
        w.set_improvement(q, c6_core::ImprovementKind::SkiResort);
    }
    let row = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 2387)
        .unwrap();
    let rate = culture::city_tourism_per_turn(r, w.state(), city).unwrap();
    assert_eq!(row["Tourism"]["243"], rate);
    culture::settle_tourism(&mut w, actor);
    assert_eq!(bank_total(w.state()) - before, 36);
    let ledger = &w.state().players().get(actor).unwrap().tourism.locations;
    for (plot, value) in [
        (2303, 1196),
        (2470, 66),
        (2302, 6),
        (2387, 9),
        (2556, 9),
        (2637, 9),
    ] {
        assert_eq!(
            ledger
                .iter()
                .find(|l| l.plot == PlotId::new(plot))
                .unwrap()
                .lifetime,
            value,
            "{plot}"
        );
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_joan_grants_a_relic_from_the_capital() {
    use crate::state::works::{Relic, RelicSource};
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let r = stock_rules();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let actor = PlayerId::new(7);
    let capital = shows::found(&mut w, actor, 3438);
    let other = shows::found(&mut w, actor, 3774);
    let temple = r.buildings.iter().find(|b| b.key == "temple").unwrap().kind;
    let plot = PlotId::new(3857);
    assert_eq!(pair["end"]["plots"][3857]["saved_owner"], 7);
    economy::complete_item(
        &mut w,
        other,
        ProductionItem::District {
            kind: DistrictKind::HolySite,
            plot,
        },
    );
    economy::create_building(&mut w, other, temple);
    // Supply a remote activation next to the second city's Temple to
    // distinguish the two search origins. Only recruitment is located.
    let person = individuals()
        .find(|(_, p)| p.key == "joan_of_arc")
        .unwrap()
        .0;
    let class = person.definition().unwrap().class;
    w.set_turn(133);
    let unit = spawn_unit(
        &mut w,
        actor,
        r.great_people_units[class as usize].unwrap(),
        plot,
        None,
    );
    w.edit_unit(unit, |u| u.charges = 1);
    w.edit_great_people(|g| {
        g.past.push(Past {
            cost: 240,
            person,
            turn: 132,
            recipient: Some((actor, unit)),
        })
    });
    assert_eq!(
        works::relic_slot(r, w.state(), actor, plot).unwrap().city,
        other
    );
    let rt = SimRuntime::rebuild(w.state());
    actions::prepare(crate::World::from_parts(r, w.state(), &rt), actor, unit)
        .unwrap()
        .apply(&mut w, actor, &mut vec![]);
    let s = w.state();
    assert!(s.units().get(unit).is_none());
    let work = s.cities().get(capital).unwrap().works[0];
    assert_eq!(work.slot.venue, Venue::Building(BuildingKind::Palace));
    assert_eq!(
        s.relic_history(),
        &[Relic {
            index: work.relic.unwrap(),
            origin: actor,
            turn: 133,
            source: RelicSource::Unspecified
        }]
    );
    for (center, city) in [(3438, capital), (3774, other)] {
        let row = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["plot"] == center && v["owner"] == 7)
            .unwrap();
        assert_eq!(
            num(&row["Tourism"]["134"]) - num(&row["Tourism"]["133"]),
            culture::city_tourism_per_turn(r, s, city).unwrap() as u32
        );
    }
}
