//! The T239 regular session and the T240 creators in 785829.
use super::*;
use crate::{
    progression::{culture, works},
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
        works::apply(
            r,
            &mut w,
            works::Order::Create {
                creator,
                slot: work.slot,
            },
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
}
