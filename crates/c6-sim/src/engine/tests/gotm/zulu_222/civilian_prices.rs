use super::*;
use c6_core::UnitKind;

#[test]
#[ignore = "requires GOTM 222 pair and ratings with civilian costs"]
fn gotm_222_civilian_prices() {
    let read = |key| -> Value {
        serde_json::from_reader(std::fs::File::open(std::env::var(key).unwrap()).unwrap()).unwrap()
    };
    let pair = read("C6_GOTM_222");
    let ratings = read("C6_GOTM_222_RATINGS");
    let r = stock_rules();
    let actor = PlayerId::new(0);
    let mut s = opening(&pair, Leader::Shaka);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = crate::lifecycle::apply_found_city(
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(1578),
        String::new(),
    );
    w.edit_city(city, |c| c.population = 7);
    let capital = report(&pair, &pair["cities"][0]);
    let settler = ProductionItem::Unit(UnitKind::Settler);
    for t in 1..=98 {
        w.set_turn(t);
        if t == 87 || t == 91 {
            assert_eq!(
                ratings["actions"]["settlers"][if t == 87 { 2 } else { 3 }],
                t
            );
            let stats = &pair["turns"][t as usize - 1]["stats"];
            let p = w.state().players().get(actor).unwrap();
            assert_eq!(stats["TechsAcquired"], p.techs.count());
            assert_eq!(stats["CivicsAcquired"], p.civics.count());
            assert_eq!(
                economy::current_unit_cost(r, w.state(), actor, UnitKind::Trader),
                65
            );
            assert_eq!(stats["Faith"], 0);
            // Supply ordinary construction at the preceding creation dates.
            let price = if t == 87 { 140 } else { 170 };
            assert_eq!(
                economy::current_unit_cost(r, w.state(), actor, UnitKind::Settler),
                price
            );
            let gold = economy::gold_purchase_cost_hundredths(r, w.state(), city, settler).unwrap();
            assert_eq!(gold, i64::from(price) * 400);
            assert!(gold > stats["Gold"].as_i64().unwrap() * 100);
            assert!(
                economy::faith_purchase_cost_hundredths(r, w.state(), city, UnitKind::Settler)
                    .is_err()
            );
            if t == 91 {
                w.edit_age(actor, |a| {
                    a.age = Age::Golden;
                    a.dedications.insert(Dedication::Monumentality as usize);
                });
                assert_eq!(
                    economy::gold_purchase_cost_hundredths(r, w.state(), city, settler),
                    Some(47500)
                );
                assert_eq!(
                    economy::faith_purchase_cost_hundredths(r, w.state(), city, UnitKind::Settler),
                    Ok(23500)
                );
            }
        }
        if [25, 52, 87].contains(&t) {
            w.player_mut(actor)
                .unwrap()
                .record_training(UnitKind::Settler);
        }
        policies::discoveries(&mut w, actor, t);
    }
    assert_eq!(capital["Population"]["87"], 7);
    for t in 88..=98 {
        assert_eq!(capital["Population"][t.to_string()], 6);
    }
    assert_eq!(capital["Population"]["99"], 7);
    assert_eq!(capital["BuildingsConstructed"]["98"], 4);
    assert_eq!(capital["BuildingsConstructed"]["99"], 5);

    // Independently import the final known vectors, including discoveries
    // too old to enter the gossip history. Unit counts exclude captures.
    let p = w.player_mut(actor).unwrap();
    for tech in &r.techs {
        if ratings["techs"][0]["known"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == tech.collection_index)
        {
            p.techs.insert(tech.kind.index());
        }
    }
    for civic in &r.civics {
        if ratings["civics"][0]["known"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == civic.collection_index)
        {
            p.civics.insert(civic.kind.index());
        }
    }
    assert_eq!(p.techs.count(), 52);
    assert_eq!(p.civics.count(), 39);
    for (key, kind, count, price) in [
        ("settler", UnitKind::Settler, 5, 230),
        ("builder", UnitKind::Builder, 31, 174),
        ("trader", UnitKind::Trader, 17, 120),
    ] {
        assert_eq!(
            ratings["civilian_costs"][key],
            serde_json::json!([count, price])
        );
        let p = w.player_mut(actor).unwrap();
        for _ in p.unit_built_count(kind)..count {
            p.record_training(kind);
        }
        assert_eq!(economy::current_unit_cost(r, w.state(), actor, kind), price);
    }
}
