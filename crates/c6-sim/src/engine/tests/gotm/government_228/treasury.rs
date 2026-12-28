//! End-of-turn inventory and opening tax are different snapshots.
use super::*;
use c6_rules::MilitaryFormation::{Army, Corps, Single};
use c6_state::diplomacy::{Deal, Terms};
use c6_state::income::TICK;

pub(super) fn check(d: &Value, state: &GameState) {
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let saved = &d["treasury"];
    let mut trial = state.clone();
    let mut log = DeltaLog::new();
    let mut w = trial.world_mut(&mut log);
    w.set_lowland(
        PlotId::new(num(&saved["lowland"])),
        c6_state::climate::Lowland::OneMeter,
    );
    for u in saved["units"].as_array().unwrap() {
        let kind = r.units.iter().find(|k| u[0] == k.key).unwrap().kind;
        let id = spawn_unit(r, &mut w, actor, kind, PlotId::new(num(&u[1])), None);
        w.edit_unit(id, |unit| {
            unit.formation = [Single, Corps, Army][num(&u[2]) as usize]
        });
    }
    let budget = |s: &GameState| economy::treasury::budget(r, ids, s, actor, |_, _| {});
    let before = budget(w.state());
    assert_eq!(before.unit_disc, saved["discount"]);
    assert_eq!(before.gold.units, 2700);
    // The Chancery is the only damaged ordinary building. The barrier
    // cost uses a phase-zero control, with one saved lowland.
    assert_eq!(before.gold.reported_buildings, before.gold.buildings + 200);
    assert_eq!(before.gold.reported_districts, before.gold.districts);
    for row in saved["payments"].as_array().unwrap() {
        let mut terms = Terms::default();
        terms.give.gold_per_turn = num(&row[3]) as u16;
        w.add_deal(Deal {
            from: PlayerId::new(num(&row[0])),
            to: PlayerId::new(num(&row[1])),
            active: true,
            expires: num(&row[2]),
            terms,
        });
    }
    let current = budget(w.state());
    let bill = current.gold;
    assert_eq!((bill.incoming, bill.outgoing), (18000, 35000));
    assert_eq!(bill.income_excluding_trade(), before.gold.income + 35000);
    assert_eq!(
        current.net_precise(),
        before.net_precise() - 170 * 256 * TICK
    );
    assert_eq!((bill.buildings, bill.districts), (10700, 2700));
    assert_eq!(current.total.gold, 427772);
    assert_eq!(current.net_precise(), (427772 - 511 * 256) * TICK);

    // Compare the saved turn samples directly. Transactions outside the
    // activation can move the balance by whole amounts.
    let graph = d["graphs"]["TOTALGOLD"].as_array().unwrap();
    let balance = |i: usize| (graph[i - 1][1].as_f64().unwrap() * 256.) as i64;
    for i in 1..203 {
        assert_eq!(balance(i) / 256, d["turns"][i - 1]["stats"]["Gold"], "T{i}");
    }
    let net = saved["net"].as_i64().unwrap();
    assert_eq!(balance(203) - balance(202) - net, -14 * 256);
    assert_eq!(
        saved["balance"].as_i64().unwrap() - balance(203) - net,
        750 * 256
    );
    // Feed just the two saved inputs into balance settlement. No attempt
    // to apply the later inventory to the opening bill.
    w.set_treasury_precise(actor, balance(203) * TICK, 0);
    economy::treasury::settle_precise(
        r,
        &mut w,
        actor,
        net * TICK,
        current.unit_disc,
        &mut Vec::new(),
    );
    assert_eq!(
        w.state().players().get(actor).unwrap().gold_precise(),
        (saved["balance"].as_i64().unwrap() - 750 * 256) * TICK
    );

    // Project one collection and one fuel payment from the saved stocks,
    // without any fresh construction or trades.
    let fuel = [("coal", ids.coal), ("oil", ids.oil)];
    for (name, k) in fuel {
        w.player_mut(actor).unwrap().strategic_stock_mut()[k.index()] =
            num(&saved[name]["stock"]) as i32;
    }
    climate::sample(d, &mut w);
    let extraction = economy::stockpile::collect(r, &mut w, actor);
    economy::power::military_upkeep(r, &mut w, actor);
    economy::power::dispatch(r, &mut w, actor, Some(extraction));
    let p = w.state().players().get(actor).unwrap();
    for (name, k) in fuel {
        let n = |key: &str| num(&saved[name][key]) as i32;
        assert_eq!(extraction[k.index()] * 256, n("extracted"));
        assert_eq!(
            p.strategic_amount(k),
            n("stock") + n("extracted") / 256 + n("free") - n("units") - n("power") / 256
        );
    }
    climate::rail(d, &mut w);
}

#[test]
fn treasury_reports_inventory_separately_from_the_city_bill() {
    let (r, i) = stock_rules();
    let (mut s, actor, city) = grassland_city();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let center = w.state().cities().get(city).unwrap().districts[0];
    let mut d = *w.state().districts().get(center).unwrap();
    d.kind = i.campus;
    d.plot = PlotId::new(42);
    d.max_hp = 0;
    w.claim_plot_for_city(city, d.plot);
    let first = w.insert_district(d);
    d.plot = PlotId::new(43);
    w.claim_plot_for_city(city, d.plot);
    let second = w.insert_district(d);
    let bill = |s: &GameState| economy::treasury::gold_budget(r, i, s, actor);
    let both = bill(w.state());
    assert_eq!((both.districts, both.reported_districts), (100, 200));
    w.edit_district(first, |v| v.pillaged = true);
    w.edit_district(second, |v| v.completed = false);
    let mixed = bill(w.state());
    assert_eq!((mixed.districts, mixed.reported_districts), (100, 0));
    w.edit_district(second, |v| v.pillaged = true);
    assert_eq!(bill(w.state()).districts, 0);
    w.add_city_building(city, i.library);
    let intact = bill(w.state());
    w.pillage_building(city, i.library);
    let damaged = bill(w.state());
    assert_eq!(damaged.reported_buildings, intact.reported_buildings);
    assert_eq!(damaged.maintenance + 100, intact.maintenance);
}

#[test]
#[ignore = "requires the prepared 228 pair with collections"]
fn gotm_228_opening_gold() {
    let path = std::env::var("C6_GOTM_228_WORKS").unwrap();
    let d: Value = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    let (r, ids) = stock_rules();
    let actor = PlayerId::new(0);
    let mut state = opening(&d, Leader::BullMoose);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let gold = |turn: usize| {
        (d["graphs"]["TOTALGOLD"][turn - 1][1].as_f64().unwrap() * 256.) as i64 * TICK
    };
    w.set_treasury_precise(actor, gold(1), 0);
    for q in [2826, 2828] {
        let key = d["start"]["plots"][q]["r"].as_str().unwrap();
        let res = r
            .resources
            .iter()
            .find(|k| k.key.eq_ignore_ascii_case(&key[9..]))
            .unwrap();
        w.set_resource(PlotId::new(q as u32), res.kind);
    }
    let capital = &d["cities"][0];
    let history = report(&d, capital);
    w.set_turn(num(&capital["founded"]));
    let city = crate::lifecycle::apply_found_city(
        r,
        ids,
        &mut w,
        actor,
        UnitId::NONE,
        PlotId::new(num(&capital["plot"])),
        String::new(),
    );
    // Reconstruct the jobs from the opening terrain and city samples.
    // The first civic and simultaneous +1 Faith and Gold suggest God King.
    for turn in 3..=11 {
        w.set_turn(turn as u32);
        let t = turn.to_string();
        let population = num(&history["Population"][&t]) as u16;
        if turn == 9 {
            w.claim_plot_for_city(city, PlotId::new(2826));
        }
        w.edit_city(city, |c| {
            c.population = population;
            c.worked_plots = vec![PlotId::new(2828)];
            if population == 2 {
                c.worked_plots.push(PlotId::new(2826));
            }
        });
        if turn == 10 {
            assert_eq!(d["turns"][turn - 1]["stats"]["CivicsAcquired"], 1);
            let mut p = w.player_mut(actor).unwrap();
            p.insert_civic(ids.c_code_of_laws);
            p.active_policies_mut().push(ids.god_king);
        }
        assert_eq!(
            w.state().players().get(actor).unwrap().gold_precise(),
            gold(turn)
        );
        let b = economy::treasury::budget(r, ids, w.state(), actor, |_, y| {
            assert_eq!(y.income.gold / 256, history["Gold"][&t]);
            assert_eq!(y.income.faith / 256, history["Faith"][&t]);
            assert_eq!(y.food_q8 / 256, history["Food"][&t]);
            assert_eq!(y.production_q8 / 256, history["Production"][&t]);
        });
        economy::treasury::settle_precise(
            r,
            &mut w,
            actor,
            b.net_precise(),
            b.unit_disc,
            &mut Vec::new(),
        );
        assert_eq!(
            w.state().players().get(actor).unwrap().gold_precise(),
            gold(turn + 1)
        );
    }
}

#[test]
#[ignore = "requires the prepared 228 pair with resource allocations"]
fn gotm_228_resource_assignments() {
    let (d, mut state) = restored();
    let (r, _) = stock_rules();
    let actor = PlayerId::new(0);
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    // Relative pre-allocation net levels inferred from the changing order of
    // the four recipients. Only differences matter. The editor supplies the
    // missing local amenity sources as a single adjustment for this control.
    for (q, level) in [
        (2912, 8),
        (2741, 6),
        (2905, 5),
        (2916, 5),
        (2578, 6),
        (3329, 8),
        (3662, 5),
        (3586, 7),
        (3657, 2),
        (3151, 3),
        (3750, 3),
        (4169, 1),
        (4090, 0),
        (4009, 1),
        (3991, 2),
    ] {
        let (id, city) = w.state().city_at_plot(PlotId::new(q)).unwrap();
        let net = economy::city_net_amenities(r, w.state(), id) - i32::from(city.luxury_amenities);
        w.edit_city(id, |c| c.engineers.amenities += (level - net) as i16);
    }
    // Supply the recorded available copies without reconstructing deals.
    let account = &d["treasury"];
    let copies = account["luxuries"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(key, amounts)| {
            let k = r.resources.iter().find(|v| v.key == *key).unwrap().kind;
            (k, (num(&amounts[0]) + num(&amounts[1])) as u8)
        })
        .collect();
    *w.player_mut(actor).unwrap().free_luxuries_mut() = copies;
    economy::allocate_luxuries(r, &mut w, actor);
    let s = w.state();
    let grants = &s.players().get(actor).unwrap().luxury_allocations;
    assert_eq!(grants.len(), 60);
    for (&(id, kind), saved) in grants
        .iter()
        .zip(account["allocations"].as_array().unwrap())
    {
        let c = s.cities().get(id).unwrap();
        assert_eq!(c.plot.index(), num(&saved[0]) as usize);
        assert_eq!(r.resource(kind).key, saved[1]);
    }
    for &id in &s.players().get(actor).unwrap().cities {
        let c = s.cities().get(id).unwrap();
        assert_eq!(
            grants.iter().filter(|row| row.0 == id).count(),
            c.luxury_amenities as usize
        );
    }
}
