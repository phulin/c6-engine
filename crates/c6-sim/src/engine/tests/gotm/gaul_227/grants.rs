//! The award timeline and building counters are observations. Balances,
//! activation sites, movement and the cause of each pair are inputs.
use super::*;
use crate::progression::great_people as gp;
use c6_core::{CityId, MovementPoints};
use c6_rules::great_people::individuals;

fn recruit(w: &mut WorldMut<'_>, pair: &Value, index: usize) -> UnitId {
    let r = stock_rules().0;
    let row = &pair["awards"][index];
    let turn = num(&row[0]);
    assert_eq!(row[1], 0);
    assert_eq!(
        pair["graphs"]["GREATPEOPLEEARNED"][index],
        serde_json::json!([turn, 1.0])
    );
    w.set_turn(turn);
    let (person, def) = individuals().find(|(_, d)| row[2] == d.key).unwrap();
    let cost = num(&row[3]) as i32;
    w.edit_great_people(|g| {
        let offer = g.current[def.class as usize].as_mut().unwrap();
        offer.person = person;
        offer.cost = cost;
    });
    w.change_person_points(A, def.class, cost * 100);
    let order = gp::Order::Recruit(person);
    gp::validate(r, w.state(), A, order).unwrap();
    gp::apply(r, w, A, order);
    let past = w.state().great_people().past.last().unwrap();
    assert_eq!((past.turn, past.person), (turn, person));
    past.recipient.unwrap().1
}

fn found(w: &mut WorldMut<'_>, record: &Value) -> CityId {
    let (r, i) = stock_rules();
    w.set_turn(num(&record["founded"]));
    crate::lifecycle::apply_found_city(
        r,
        i,
        w,
        A,
        UnitId::NONE,
        PlotId::new(num(&record["plot"])),
        String::new(),
    )
}

fn activate(w: &mut WorldMut<'_>, unit: UnitId, pair: &Value, index: usize, site: u32, turn: u32) {
    let (r, i) = stock_rules();
    let record = &pair["cities"][index];
    let city = w
        .state()
        .city_at_plot(PlotId::new(num(&record["plot"])))
        .unwrap()
        .0;
    let plot = PlotId::new(site);
    let counts = &report(pair, record)["BuildingsConstructed"];
    w.set_turn(turn);
    let mut before = num(&counts[turn.to_string()]) as usize;
    // The last interval also contains a Granary before the two defenses.
    if site == 3670 {
        assert_eq!(record["building_keys"][before], "BUILDING_GRANARY");
        w.add_city_building(city, i.granary);
        before += 1;
    }
    assert_eq!(counts[(turn + 1).to_string()], before + 2);
    let keys = &record["building_keys"];
    let expected = if plot == w.state().cities().get(city).unwrap().plot {
        assert_eq!(keys[before], "BUILDING_CASTLE");
        assert_eq!(keys[before + 1], "BUILDING_WALLS");
        [i.medieval_walls, i.ancient_walls]
    } else {
        assert_eq!(keys[before], "BUILDING_LIBRARY");
        assert_eq!(keys[before + 1], "BUILDING_UNIVERSITY");
        [i.library, i.university]
    };
    w.move_unit(unit, plot);
    w.edit_unit(unit, |u| u.movement = MovementPoints::ONE);
    let rt = SimRuntime::rebuild(w.state());
    let action = gp::actions::prepare(i, r, w.state(), &rt, A, unit).unwrap();
    let start = w.state().cities().get(city).unwrap().building_eras.len();
    action.apply(r, i, w, &rt, A, &mut Vec::new());
    let c = w.state().cities().get(city).unwrap();
    let added: Vec<_> = c.building_eras[start..].iter().map(|&(k, _)| k).collect();
    assert_eq!(added, expected);
    assert!(expected.iter().all(|&k| c.has_operating_building(k)));
    if expected[0] == i.medieval_walls {
        assert_eq!((c.outer_hp, c.outer_max_hp), (200, 200));
    }
}

#[test]
#[ignore = "requires GOTM 227 grants_227.py JSON"]
fn gotm_227_newton_and_four_wall_pairs() {
    let pair = pair();
    let (r, i) = stock_rules();
    let mut s = opening(&pair, Leader::Ambiorix);
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let records = pair["cities"].as_array().unwrap();
    let mut cities: Vec<_> = records[..5]
        .iter()
        .map(|record| found(&mut w, record))
        .collect();
    w.set_world_era(Era::Medieval);
    for (n, site) in [3344, 3590, 2670, 3262, 3290].into_iter().enumerate() {
        let record = &records[n];
        let city = cities[n];
        w.edit_city(city, |c| {
            c.population = num(&record["population"]["117"]) as u16
        });
        districts::complete(&mut w, city, record, i.campus, site);
        if n < 4 {
            w.add_city_building(city, i.library);
            w.add_city_building(city, i.university);
        }
    }
    gp::initialize(r, &mut w);
    let newton = recruit(&mut w, &pair, 0);
    let james = recruit(&mut w, &pair, 1);
    assert_eq!(w.state().units().get(james).unwrap().charges, 3);
    activate(&mut w, newton, &pair, 4, 3290, 120);
    assert!(w.state().units().get(newton).is_none());
    for record in &records[5..8] {
        cities.push(found(&mut w, record));
    }
    activate(&mut w, james, &pair, 1, 3338, 129);
    assert_eq!(w.state().units().get(james).unwrap().charges, 2);
    let mausoleum = r
        .wonders
        .iter()
        .find(|d| d.key == "halicarnassus_mausoleum")
        .unwrap()
        .kind;
    assert_eq!(records[3]["wonders"][0]["plot"], 2929);
    let count = &report(&pair, &records[3])["WondersConstructed"];
    assert_eq!(count["129"], 0);
    assert_eq!(count["130"], 1);
    let plot = PlotId::new(2929);
    w.transfer_territory(cities[3], plot);
    let rt = SimRuntime::rebuild(w.state());
    economy::complete_item(
        r,
        &mut w,
        &rt,
        cities[3],
        ProductionItem::Wonder {
            kind: mausoleum,
            plot,
        },
    );
    assert_eq!(w.state().units().get(james).unwrap().charges, 3);
    for (n, site, turn) in [(0, 3427, 131), (5, 3877, 160), (7, 3670, 162)] {
        activate(&mut w, james, &pair, n, site, turn);
    }
    assert!(w.state().units().get(james).is_none());
}
