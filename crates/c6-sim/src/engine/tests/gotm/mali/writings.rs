//! The T239 regular session and the T240 creators in 785829.
use super::*;
use crate::{
    progression::{culture, great_people::actions, works},
    world::spawn_unit,
};
use c6_rules::{great_people::individuals, works::WorkId};
use c6_state::{
    congress::{Resolution, Target, WorkObject},
    great_people::Past,
    works::{Authorship, Slot, Venue, Work},
};

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_writing_resolution_and_unfinished_creators() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let person = |key: &str| individuals().find(|(_, p)| p.key == key).unwrap().0;
    let building = |key: &str| r.buildings.iter().find(|b| b.key == key).unwrap().kind;
    let amphitheater = building("amphitheater");
    let mut theater = |center, site| {
        let city = shows::found(&mut w, actor, center);
        let plot = PlotId::new(site);
        w.set_feature(plot, Feature::None);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            &mut w,
            &rt,
            city,
            ProductionItem::District {
                kind: i.theater_square,
                plot,
            },
        );
        w.add_city_building(city, amphitheater);
        (city, plot)
    };
    let (city, _) = theater(2708, 2791);
    let (wells, writing) = theater(3476, 3477);
    let (joplin, music) = theater(3649, 3648);
    w.add_city_building(joplin, building("broadcast_center"));
    // Isolate the two writings displayed at 2708 at submission. Their
    // creation dates and origins are known. Earlier display dates are not.
    for (index, key, origin, turn) in [(0, "geoffrey_chaucer", 2, 105), (1, "sun_tzu", 1, 118)] {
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
    }
    let mut p = w.player_mut(actor).unwrap();
    p.insert_tech(i.printing);
    p.insert_tech(i.computers);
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
    // Supply arrivals at the final venues, and Joplin's first work
    // already created on T235. Neither creator exhausts the catalogue.
    w.set_turn(240);
    for (key, destination, plot, ordinal) in [
        ("scott_joplin", joplin, music, 1),
        ("hg_wells", wells, writing, 0),
    ] {
        let person = person(key);
        let kind = r.great_people_units[person.definition().unwrap().class as usize].unwrap();
        let creator = spawn_unit(r, &mut w, actor, kind, plot, None);
        w.edit_great_people(|g| {
            g.past.push(Past {
                cost: 0,
                person,
                turn: 235,
                recipient: Some((actor, creator)),
            });
            if ordinal == 1 {
                g.created.push(WorkId { person, ordinal: 0 });
            }
        });
        w.edit_unit(creator, |u| u.charges = 1);
        assert!(works::creation(r, w.state(), actor, creator).is_none());
        w.edit_unit(creator, |u| u.charges = 0);
        let work = works::creation(r, w.state(), actor, creator).unwrap();
        assert_eq!(work.slot.city, destination);
        assert_eq!(work.authorship.unwrap().id, WorkId { person, ordinal });
        let rt = SimRuntime::rebuild(w.state());
        actions::prepare(i, r, w.state(), &rt, actor, creator)
            .unwrap()
            .apply(r, i, &mut w, &rt, actor, &mut vec![]);
        assert!(
            w.state()
                .cities()
                .get(destination)
                .unwrap()
                .works
                .contains(&work)
        );
        assert!(actions::prepare(i, r, w.state(), &rt, actor, creator).is_none());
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
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_cantemir_and_the_submitted_displays_at_2387() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let (r, i) = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    // The Bank's two wildcard slots survive in 785829. Supply Medici's
    // arrival before the two works, then branch at the occupied Bank.
    let mut composer = UnitId::NONE;
    for (turn, key, recruited, cost) in [
        (172, "giovanni_de_medici", 140, 310),
        (172, "dimitrie_cantemir", 172, 420),
        (173, "dimitrie_cantemir", 172, 420),
    ] {
        w.set_turn(turn);
        if turn == 173 {
            culture::settle_tourism(r, &mut w, actor);
        }
        let id = person(key);
        let def = id.definition().unwrap();
        let unit = if turn == 173 {
            w.edit_unit(composer, |u| u.movement = u.movement_start);
            composer
        } else {
            let kind = r.great_people_units[def.class as usize].unwrap();
            let u = spawn_unit(r, &mut w, actor, kind, bank, None);
            w.edit_unit(u, |u| u.charges = def.action_charges);
            w.edit_great_people(|g| {
                g.past.push(Past {
                    cost,
                    person: id,
                    turn: recruited,
                    recipient: Some((actor, u)),
                })
            });
            u
        };
        let rt = SimRuntime::rebuild(w.state());
        actions::prepare(i, r, w.state(), &rt, actor, unit)
            .unwrap_or_else(|| panic!("{key} at the Suguba on T{turn}"))
            .apply(r, i, &mut w, &rt, actor, &mut vec![]);
        if def.action_charges == 0 {
            composer = unit;
            let slot = (turn - 172) as u8;
            let work = w.state().cities().get(city).unwrap().works[slot as usize];
            assert_eq!(
                work.slot,
                Slot {
                    city,
                    venue: Venue::Building(i.bank),
                    index: slot
                }
            );
            assert_eq!(
                work.authorship,
                Some(Authorship {
                    id: WorkId {
                        person: id,
                        ordinal: slot
                    },
                    origin: actor,
                    turn
                })
            );
        }
    }
    w.set_turn(174);
    culture::settle_tourism(r, &mut w, actor);
    w.edit_unit(composer, |u| u.movement = u.movement_start);
    let rt = SimRuntime::rebuild(w.state());
    assert!(actions::prepare(i, r, w.state(), &rt, actor, composer).is_none());
    assert_eq!(
        works::remaining_works(w.state(), person("dimitrie_cantemir")).count(),
        1
    );
    // Exercise a same-turn transfer without assuming a T174 journey.
    // The save establishes the end slots only. Move the first work out,
    // publish in the newly free slot, then exchange the two works.
    let first = Slot {
        city,
        venue: Venue::Building(i.bank),
        index: 0,
    };
    let palace = Slot {
        city: home,
        venue: Venue::Building(i.palace),
        index: 0,
    };
    let transfer = works::Order::Move {
        from: first,
        to: palace,
    };
    works::validate(r, w.state(), actor, transfer).unwrap();
    works::apply(r, &mut w, transfer);
    let rt = SimRuntime::rebuild(w.state());
    actions::prepare(i, r, w.state(), &rt, actor, composer)
        .unwrap()
        .apply(r, i, &mut w, &rt, actor, &mut vec![]);
    assert!(w.state().units().get(composer).is_none());
    works::validate(r, w.state(), actor, transfer).unwrap();
    works::apply(r, &mut w, transfer);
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
            w.player_mut(actor).unwrap().insert_tech(i.computers);
        }
        if turn == 237 {
            w.player_mut(actor).unwrap().insert_civic(environmentalism);
        }
        culture::settle_tourism(r, &mut w, actor);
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
        i.theater_square,
        "DISTRICT_THEATER",
    );
    republic::district(&pair, &mut w, city, 2302, i.holy_site, "DISTRICT_HOLY_SITE");
    for b in [
        i.ancient_walls,
        i.medieval_walls,
        i.renaissance_walls,
        building("amphitheater"),
        building("museum_art"),
        building("broadcast_center"),
        building("cathedral"),
    ] {
        economy::create_building(r, &mut w, city, b);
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
    p.insert_tech(i.printing);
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
        w.set_improvement(q, i.ski_resort);
    }
    let row = pair["city_entities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["plot"] == 2387)
        .unwrap();
    let rate = culture::city_tourism_per_turn(r, w.state(), city).unwrap();
    assert_eq!(row["Tourism"]["243"], rate);
    culture::settle_tourism(r, &mut w, actor);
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
