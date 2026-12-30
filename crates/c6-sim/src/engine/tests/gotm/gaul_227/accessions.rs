use super::*;
use crate::CaptureDisposition;
use crate::diplomacy::loyalty::{self, LoyaltyTrend, Rebellion};
use crate::lifecycle::{free_cities, ownership};
use c6_core::CityId;
use c6_core::{BuildingKind, ResourceKind, UnitKind};
use c6_rules::Difficulty;

fn center(w: &mut WorldMut<'_>, seat: u32, plot: u32) -> CityId {
    crate::lifecycle::apply_found_city(
        w,
        PlayerId::new(seat),
        UnitId::NONE,
        PlotId::new(plot),
        String::new(),
    )
}

fn capitals(pair: &Value) -> GameState {
    let mut s = opening(pair, Leader::Ambiorix);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for c in pair["city_entities"].as_array().unwrap() {
        if c["id"] == 65536 && num(&c["owner"]) < 8 {
            center(&mut w, num(&c["owner"]), num(&c["plot"]));
        }
    }
    w.player_mut(A)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Deity));
    s
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_claimants_across_accessions() {
    let pair = pair();
    let mut s = capitals(&pair);
    let mut context = crate::SimRuntime::setup();
    let mut site = None;
    for (index, (plot, old, next)) in [
        (2308, 1, 4),
        (2308, 4, 1),
        (2675, 3, 0),
        (1958, 5, 1),
        (2308, 1, 4),
    ]
    .into_iter()
    .enumerate()
    {
        let record = &pair["independent_cities"][index];
        assert_eq!(*record, serde_json::json!([plot, 0, 4, 0]));
        let saved = &pair["closing_claimants"][plot.to_string()];
        let mut w = s.world_mut(&mut context);
        let city = if plot == 2308 {
            *site.get_or_insert_with(|| center(&mut w, old, plot))
        } else {
            center(&mut w, old, plot)
        };
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.original_owner, PlayerId::new(num(&saved["founder"])));
        assert_eq!(c.owner, PlayerId::new(old));
        let free = ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(c.identity.independent.as_ref().unwrap().turns_since_unit, 0);
        assert_eq!(c.identity.inherited_urban_defenses, 0);
        // Isolate the final disposition. The earlier intervals give no
        // individual balances, so supply the ledger only at the last one.
        let last = index >= 2;
        let mut claims = Vec::new();
        if last {
            assert_eq!(saved["owner"], next);
            for row in saved["claims"].as_array().unwrap() {
                claims.push((PlayerId::new(num(&row[0])), i64::from(num(&row[1]))));
            }
        }
        let recipient = PlayerId::new(next);
        if next != 0 {
            w.player_mut(recipient)
                .unwrap()
                .set_computer_difficulty(Some(Difficulty::Deity));
            if last {
                assert_eq!(claims.len(), 3);
                assert_eq!(claims.iter().max_by_key(|v| v.1).unwrap().0, recipient);
            }
        }
        w.edit_city(city, |c| c.identity.accumulated = claims.clone());
        w.set_active_player(free);
        ownership::rebel(&mut w, city, Rebellion::Join(recipient)).unwrap();
        w.set_active_player(recipient);
        ownership::queue_accession(&mut w, recipient);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        assert_eq!(sim.state().pending_capture().unwrap().city, city);
        assert!(sim.validate(recipient, &Command::EndTurn).is_err());
        let report = sim.execute(recipient, Command::ForceEndTurn).unwrap();
        assert_eq!(report.events.iter().any(|e|matches!(e,GameEvent::CaptureResolved{city:id,disposition:CaptureDisposition::Keep,..} if *id==city)),next==0);
        s = sim.snapshot();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.owner, recipient);
        assert!(c.identity.rebelled_from.is_none() && c.identity.independent.is_none());
        assert_eq!(c.identity.accumulated, claims);
    }
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_five_free_city_activations() {
    let pair = pair();
    let saved = &pair["closing_claimants"]["2181"];
    let r = stock_rules();
    let mut state = capitals(&pair);
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let city = center(&mut w, 7, 2181);
    w.edit_city(city, |c| c.population = 2);
    economy::create_building(&mut w, city, BuildingKind::Monument);
    w.player_mut(PlayerId::new(7))
        .unwrap()
        .insert_tech(r.urban_defenses.unwrap().0);
    let free = ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
    assert_eq!(saved["owner"], 62);
    assert_eq!(saved["founder"], 7);
    assert_eq!(saved["population"], 2);
    // Use pressure multipliers consistent with the closing identity totals.
    for (seat, age) in [(0, Age::Golden), (2, Age::Dark), (7, Age::Dark)] {
        w.edit_age(PlayerId::new(seat), |a| a.age = age);
    }
    for turn in 216..=220 {
        w.set_turn(turn);
        for plot in [2176, 1937, 1850, 2691, 2514, 2851, 2518] {
            let source = pair["city_entities"]
                .as_array()
                .unwrap()
                .iter()
                .find(|c| c["plot"] == plot)
                .unwrap();
            let Some(pop) = source["Population"][(turn + 1).to_string()].as_u64() else {
                continue;
            };
            let id = match w.state().city_at_plot(PlotId::new(plot)) {
                Some((id, _)) => id,
                None => center(&mut w, num(&source["owner"]), plot),
            };
            w.edit_city(id, |c| c.population = pop as u16);
        }
        assert!(!loyalty::settle_city_loyalty(&mut w, city));
        free_cities::activate(&mut w, free);
        let c = w.state().cities().get(city).unwrap();
        assert_eq!(
            c.identity.independent.as_ref().unwrap().turns_since_unit,
            ((turn - 215) % 5) as u8
        );
    }
    let c = w.state().cities().get(city).unwrap();
    assert_eq!(c.owner, free);
    assert_eq!(c.original_owner, PlayerId::new(7));
    assert_eq!(
        pair["independent_cities"][5],
        serde_json::json!([2181, 1, 0, c.identity.inherited_urban_defenses])
    );
    assert_eq!(c.outer_max_hp, 400);
    assert_eq!(saved["loyalty"], c.loyalty_q8());
    assert_eq!(saved["change"], c.identity.last_change_q8);
    assert_eq!(saved["outcome"], 1);
    assert_eq!(saved["turns"], 7);
    assert_eq!(c.identity.trend, LoyaltyTrend::Losing { turns: 7 });
    assert_eq!(c.identity.accumulated.len(), 3);
    for row in saved["claims"].as_array().unwrap() {
        assert!(
            c.identity
                .accumulated
                .contains(&(PlayerId::new(num(&row[0])), i64::from(num(&row[1])))),
            "{row:?} {:?}",
            c.identity.accumulated
        );
    }
}

fn pressure_sample(w: &mut WorldMut<'_>, pair: &Value, plot: u32, turn: u32) {
    w.set_turn(turn);
    for row in pair["pressure_ages"].as_array().unwrap() {
        if (num(&row[0])..num(&row[0]) + 40).contains(&turn) {
            w.edit_age(PlayerId::new(num(&row[1])), |a| {
                a.age = match row[2].as_str().unwrap() {
                    "NORMAL" => Age::Normal,
                    "GOLDEN" => Age::Golden,
                    "HEROIC" => Age::Heroic,
                    "DARK" => Age::Dark,
                    _ => unreachable!(),
                };
            });
        }
    }
    let sample = (turn + 1).to_string();
    for row in pair["city_entities"].as_array().unwrap() {
        let q = num(&row["plot"]);
        let Some(pop) = row["Population"][&sample].as_u64() else {
            continue;
        };
        if q == plot
            || w.state()
                .board()
                .geometry()
                .distance(PlotId::new(plot), PlotId::new(q))
                > 9
        {
            continue;
        }
        let id = match w.state().city_at_plot(PlotId::new(q)) {
            Some((id, _)) => id,
            None => center(w, num(&row["owner"]), q),
        };
        // The next opening includes casualties from the round boundary.
        // Here each affected volcano has just one city among its plots,
        // and its death count exactly explains that city's population drop.
        let mut before = pop as u16;
        for site in pair["hazard_sites"].as_array().unwrap() {
            if site["active"].is_null()
                || !site["plots"].as_array().unwrap().iter().any(|p| *p == q)
            {
                continue;
            }
            for event in site["events"].as_array().unwrap() {
                if event[0] == turn + 1 && event[3] != 0 {
                    let lost = num(&event[3]) as u16;
                    assert!(matches!(
                        (turn + 1, q, lost),
                        (115, 2810, 1) | (144, 2299, 3)
                    ));
                    before += lost;
                    assert_eq!(row["Population"][turn.to_string()], before);
                }
            }
        }
        w.edit_city(id, |c| c.population = before);
    }
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_independence_before_eruption_casualties() {
    let pair = pair();
    let r = stock_rules();
    for plot in [2308, 1958] {
        let mut s = capitals(&pair);
        let mut context = crate::SimRuntime::setup();
        let city = center(
            &mut s.world_mut(&mut context),
            num(&pair["closing_claimants"][plot.to_string()]["founder"]),
            plot,
        );
        let rows = pair["city_entities"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["plot"] == plot)
            .collect::<Vec<_>>();
        let records = pair["independent_cities"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(_, record)| record[0] == plot);
        assert_eq!(records.clone().count(), rows.len() - 1);
        for (sites, (index, record)) in rows.windows(2).zip(records) {
            let old = PlayerId::new(num(&sites[0]["owner"]));
            let next = PlayerId::new(num(&sites[1]["owner"]));
            let turns = |row: &Value| {
                row["Population"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(|k| k.parse::<u32>().unwrap())
                    .collect::<Vec<_>>()
            };
            let start = *turns(sites[0]).iter().max().unwrap();
            let stop = *turns(sites[1]).iter().min().unwrap();
            assert_eq!(stop - start, 10);
            let mut w = s.world_mut(&mut context);
            assert_eq!(w.state().cities().get(city).unwrap().owner, old);
            w.set_turn(start);
            w.edit_city(city, |c| {
                c.population = num(&sites[0]["Population"][start.to_string()]) as u16
            });
            // Supply only the unlocks represented in the old city's saved
            // training options. No strategic stock or major orders are inferred.
            let pool = pair["independent_units"][index].as_array().unwrap();
            let expected = [
                &["line_infantry", "musketman", "man_at_arms"][..],
                &["field_cannon", "crossbowman"],
                &["cavalry", "courser"],
                &["builder"],
            ]
            .map(|options| {
                let key = options
                    .iter()
                    .find(|key| {
                        pool.iter()
                            .any(|k| k == &format!("UNIT_{}", key.to_ascii_uppercase()))
                    })
                    .unwrap();
                let def = r.units.iter().find(|d| d.key == *key).unwrap();
                if let Some(t) = def.prereq_tech {
                    w.player_mut(old).unwrap().insert_tech(t);
                }
                Some(def.kind)
            });
            let free = ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
            w.set_active_player(free);
            let f = w
                .state()
                .cities()
                .get(city)
                .unwrap()
                .identity
                .independent
                .as_ref()
                .unwrap();
            assert_eq!(f.recruits, expected);
            assert_eq!(f.roster.len(), 2);
            assert!(
                f.roster
                    .iter()
                    .all(|&id| Some(w.state().units().get(id).unwrap().kind) == expected[0])
            );
            for t in start..stop {
                let mut w = s.world_mut(&mut context);
                pressure_sample(&mut w, &pair, plot, t);
                let opening = economy::opening_yields(
                    &mut crate::modifiers::YieldBatch::new(r, w.state()),
                    city,
                );
                let target = loyalty::settle(&mut w, city, opening);
                if t + 1 == stop {
                    assert_eq!(target, Some(Rebellion::Join(next)));
                    let f = w
                        .state()
                        .cities()
                        .get(city)
                        .unwrap()
                        .identity
                        .independent
                        .as_ref()
                        .unwrap();
                    assert_eq!(record[2], f.turns_since_unit);
                    let force = f.roster.clone();
                    ownership::rebel(&mut w, city, target.unwrap()).unwrap();
                    assert!(force.iter().all(|&id| w.state().units().get(id).is_none()));
                    continue;
                }
                assert_eq!(target, None);
                let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
                sim.continue_activation(free, &mut vec![]);
                s = sim.snapshot();
                let f = s
                    .cities()
                    .get(city)
                    .unwrap()
                    .identity
                    .independent
                    .as_ref()
                    .unwrap();
                assert_eq!(f.roster.len(), if t < start + 4 { 2 } else { 3 });
                for (i, &id) in f.roster.iter().enumerate() {
                    let u = s.units().get(id).unwrap();
                    assert_eq!(u.eligible_to_heal, i < 2 || t > start + 4);
                }
            }
        }
        let ledger = &s.cities().get(city).unwrap().identity.accumulated;
        let saved = pair["closing_claimants"][plot.to_string()]["claims"]
            .as_array()
            .unwrap();
        assert_eq!(ledger.len(), saved.len());
        for ((player, ticks), row) in ledger.iter().zip(saved) {
            assert_eq!(*player, PlayerId::new(num(&row[0])));
            assert_eq!(*ticks, i64::from(num(&row[1])));
        }
    }
}

#[test]
#[ignore = "requires GOTM 227 volcanoes_227.py"]
fn gotm_227_independent_treasury_and_defenders() {
    use crate::state::income::TICK;
    use crate::{
        combat,
        economy::{power, stockpile, treasury},
    };
    let pair = pair();
    let r = stock_rules();
    let mut s = capitals(&pair);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let city = center(&mut w, 7, 2181);
    let old = PlayerId::new(7);
    w.edit_city(city, |c| c.population = 2);
    economy::create_building(&mut w, city, BuildingKind::Monument);
    let mut founder = w.player_mut(old).unwrap();
    founder.insert_tech(r.urban_defenses.unwrap().0);
    founder.insert_tech(r.unit(UnitKind::Infantry).prereq_tech.unwrap());
    // Distinguish the original owner's militia from the current battery.
    founder.set_highest_melee_strength(75);
    founder.set_highest_ranged_strength(85);
    let free = ownership::rebel(&mut w, city, Rebellion::Free).unwrap();
    w.set_active_player(free);
    // Two supplied land jobs produce the saved zero gross Gold.
    w.edit_city(city, |c| {
        c.worked_plots = vec![PlotId::new(2097), PlotId::new(2265)]
    });
    let guards = w.state().players().get(free).unwrap().units.clone();
    assert_eq!(guards.len(), 2);
    assert!(
        guards
            .iter()
            .all(|&id| w.state().units().get(id).unwrap().kind == UnitKind::Infantry)
    );
    let rt = SimRuntime::rebuild(w.state());
    let (strength, bonus) =
        combat::city_defense_profile(crate::World::from_parts(r, w.state(), &rt), city).unwrap();
    assert_eq!(strength - bonus, 65);
    assert_eq!(combat::evaluate_city_ranged_strength(w.state(), city), 3);
    // Controlled branch with no opening reserves or receipts. The save
    // establishes the final bill but does not date the first unit loss.
    for turn in 216..=220 {
        w.set_turn(turn);
        let first = turn == 216;
        let budget = treasury::budget(r, w.state(), free, |_, _| {});
        assert_eq!(budget.total.gold, 0);
        assert_eq!(budget.gold.units, if first { 1200 } else { 600 });
        let mut events = vec![];
        treasury::settle_precise(
            &mut w,
            free,
            budget.net_precise(),
            budget.unit_disc,
            &mut events,
        );
        assert_eq!(
            events.contains(&GameEvent::UnitDisbanded {
                player: free,
                unit: guards[0]
            }),
            first
        );
        stockpile::collect(&mut w, free);
        power::military_upkeep(&mut w, free);
        combat::history::snapshot(&mut w, free);
        let p = w.state().players().get(free).unwrap();
        assert_eq!(p.units, [guards[1]]);
        assert_eq!(
            p.resource_rate(ResourceKind::Oil).units,
            if first { 2 } else { 1 }
        );
        assert_eq!(p.strategic_amount(ResourceKind::Oil), 0);
        assert_eq!(w.state().units().get(guards[1]).unwrap().fuel_penalty, 0);
        assert_eq!(p.land_military_strength, if first { 150 } else { 75 });
        if turn == 220 {
            let saved = &pair["free_treasury"];
            assert_eq!(saved["net"], budget.net_precise() / TICK);
            assert_eq!(saved["penalty"], p.bankruptcy_amenities);
            assert_eq!(saved["balance"], p.gold_precise() / TICK);
            assert_eq!(
                pair["free_forces"],
                serde_json::json!([
                    p.highest_melee_strength,
                    p.highest_ranged_strength,
                    p.highest_bombard_strength,
                    p.military_strength,
                    p.military_strength - p.military_strength_without_gold,
                    p.air_military_strength,
                    p.land_military_strength,
                    p.naval_military_strength
                ])
            );
        }
        let mut pass = p.unit_turn_end();
        while pass.next_instance(w.state()).is_some() {}
        w.finish_unit_turn(pass);
    }
}
