//! Follow tax, construction and fuel across actual round boundaries.
use super::*;
use crate::state::UnitInstance;
use economy::treasury::gold_budget;

fn check(sim: &mut Simulator) -> PowerForecast {
    let (r, i) = stock_rules();
    assert_eq!(sim.state().active_player(), ROME);
    let s = sim.snapshot();
    let expected = predict(&s, None);
    assert_eq!(expected.opening.tax, gold_budget(r, i, &s, CHINA));
    let mut restored =
        Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap())
            .with_runtime_verification(true);
    let mut actual_events = vec![];
    let mut replay_events = vec![];
    sim.finish_activation(ROME, &mut actual_events);
    restored.finish_activation(ROME, &mut replay_events);
    assert_eq!(actual_events, replay_events);
    assert_eq!(sim.state(), restored.state());
    let after = sim.state();
    sim.runtime().verify_matches_rebuild(after).unwrap();
    let p = after.players().get(CHINA).unwrap();
    let opening = &expected.opening;
    assert_eq!(p.gold_precise(), opening.gold_precise);
    assert_eq!(p.faith_precise(), opening.faith_precise);
    assert_eq!(p.bankruptcy_amenities, opening.bankruptcy_amenities);
    assert_eq!(p.active_policies, opening.active_policies);
    assert_eq!(p.strategic_stock, expected.stock);
    assert_eq!(p.power_fuel, expected.fuel);
    assert_eq!(p.shortages, expected.military_shortages);
    assert_eq!(expected.gold_budget, gold_budget(r, i, after, CHINA));
    for (a, power) in expected.activation.iter().zip(&expected.cities) {
        let c = after.cities().get(power.city).unwrap();
        assert_eq!(a.front, c.active_order().copied());
        assert_eq!(
            (a.food_stored, a.food_fraction, a.population),
            (c.food_stored, c.food_fraction, c.population)
        );
        assert_eq!(a.growth_notices, c.growth_notices);
        assert_eq!(a.worked_plots, c.worked_plots);
        assert_eq!(power::CityPower::current(r, after, c.id).unwrap(), *power);
    }
    expected
}

fn next(sim: &mut Simulator) {
    while sim.state().active_player() != ROME {
        sim.finish_activation(sim.state().active_player(), &mut vec![]);
    }
}

#[test]
fn two_tax_disbands_during_factory_and_market_repairs_then_recovery() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let iz = district(&mut w, home, i.industrial_zone);
    let site = w.state().districts().get(iz).unwrap().plot;
    let other = found(&mut w, site, 5);
    district(&mut w, other, i.commercial_hub);
    for (id, b) in [
        (home, building("workshop")),
        (home, i.factory),
        (home, i.coal_plant),
        (other, i.market),
    ] {
        w.add_city_building(id, b);
        if let Some(tech) = r.building(b).prereq_tech {
            w.player_mut(CHINA).unwrap().insert_tech(tech);
        }
    }
    w.pillage_building(home, i.factory);
    w.pillage_building(other, i.market);
    policy(&mut w, "retainers");
    let guards = [home, other].map(|id| {
        let plot = w.state().cities().get(id).unwrap().plot;
        spawn_unit(r, &mut w, CHINA, i.archer, plot, None)
    });
    let troops: Vec<_> = w
        .state()
        .board()
        .geometry()
        .neighborhood(site, 3)
        .filter(|&p| {
            w.state().board().is_passable_land(p)
                && !w.state().board().has_structure(p)
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        })
        .take(2)
        .collect();
    assert_eq!(troops.len(), 2);
    // Mechanized Infantry uses the same oil as Infantry. The extra upkeep
    // keeps the second deficit past the disband threshold after Market repair.
    let mechanized = r.unit(i.infantry).upgrade_to.unwrap();
    for (plot, kind) in troops.into_iter().zip([i.infantry, mechanized]) {
        spawn_unit(r, &mut w, CHINA, kind, plot, None);
    }
    let factory = RepairBuilding(i.factory);
    let market = RepairBuilding(i.market);
    let mut s = orders(s, &[(home, factory), (other, market)]);
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(CHINA).unwrap();
    p.set_gold(0);
    p.strategic_stock_mut()[i.coal.index()] = 3;
    p.strategic_stock_mut()[i.oil.index()] = 3;
    drop(p);
    let mut solvent = s.clone();
    solvent
        .world_mut(&mut context)
        .player_mut(CHINA)
        .unwrap()
        .set_gold(100000);
    let healthy = predict(&solvent, None);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let first = check(&mut sim);
    let tax = first.opening.tax;
    assert_eq!(tax.units, 1600);
    assert_eq!(tax.districts, 100);
    assert_eq!(
        tax.buildings,
        100 * i64::from(
            r.building(building("workshop")).maintenance + r.building(i.coal_plant).maintenance
        )
    );
    assert_eq!(first.opening.bankruptcy_amenities, 2, "{tax:?}");
    assert_eq!(first.opening.disbanded, [UnitInstance::Unit(guards[0])]);
    assert_eq!(first.activation[0].completed, Some(factory));
    assert_eq!(first.activation[1].completed, Some(market));
    assert_eq!(
        first.gold_budget.buildings,
        tax.buildings + 100 * i64::from(r.building(i.factory).maintenance)
    );
    assert_eq!(first.gold_budget.units, 1500);
    assert!(first.gold_budget.income > tax.income);
    assert_eq!(first.fuel, [(i.coal, 1)]);
    assert!(first.activation[1].production_q8 < healthy.activation[1].production_q8);
    assert!(first.activation[1].food_change_q8 < healthy.activation[1].food_change_q8);
    next(&mut sim);
    let second = check(&mut sim);
    assert_eq!(
        second.opening.bankruptcy_amenities, 2,
        "{:?}",
        second.opening.tax
    );
    assert_eq!(second.opening.disbanded, [UnitInstance::Unit(guards[1])]);
    assert_eq!(second.gold_budget.units, 1400);
    assert!(second.military_shortages.contains(i.oil.index()));
    next(&mut sim);
    let mut s = sim.snapshot();
    s.world_mut(&mut context)
        .player_mut(CHINA)
        .unwrap()
        .set_gold(10000);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let third = check(&mut sim);
    assert_eq!(third.opening.bankruptcy_amenities, 0);
    assert!(third.opening.disbanded.is_empty());
    assert!(third.opening.gold_precise > 0);
    assert!(third.activation[1].production_q8 > second.activation[1].production_q8);
}

#[test]
fn tax_uses_todays_imports_and_outgoing_payment_then_only_future_items_survive() {
    use crate::state::diplomacy::{Deal, Payment, Terms};
    let (_, i) = stock_rules();
    let mut s = duel();
    let city = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let turn = w.state().turn();
    w.set_met(ROME, CHINA);
    w.player_mut(ROME)
        .unwrap()
        .free_luxuries_mut()
        .push((i.silk, 1));
    w.edit_city(city, |c| c.population = 5);
    for (delay, payment) in [(0, 2), (1, 1)] {
        w.add_deal(Deal {
            from: CHINA,
            to: ROME,
            active: true,
            expires: turn + delay,
            terms: Terms {
                give: Payment {
                    gold_per_turn: payment,
                    ..Default::default()
                },
                request: Payment {
                    resources: if delay == 0 {
                        vec![(i.silk, 1)]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                },
                ..Default::default()
            },
        });
    }
    economy::reconcile_luxury_amenities(stock_rules().0, &mut w);
    assert_eq!(w.state().cities().get(city).unwrap().luxury_amenities, 1);
    let initial = economy::treasury::research_yields(stock_rules().0, i, w.state(), CHINA);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let preview = predict(sim.state(), None);
    assert_eq!(sim.state().diplomacy().deals().len(), 2);
    assert_eq!(preview.opening.tax.outgoing, 300);
    assert_eq!(preview.gold_budget.outgoing, 100);
    assert!(preview.opening_income_q8.research().culture < initial.culture);
    let mut events = vec![];
    sim.finish_activation(ROME, &mut events);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(
                e,
                GameEvent::DealChanged {
                    status: crate::diplomacy::deals::Status::Expired,
                    ..
                }
            ))
            .count(),
        1
    );
    assert_eq!(sim.state().diplomacy().deals().len(), 1);
    assert_eq!(sim.state().cities().get(city).unwrap().luxury_amenities, 0);
    assert_eq!(
        sim.state().players().get(CHINA).unwrap().gold_precise(),
        preview.opening.gold_precise
    );
    assert_eq!(
        gold_budget(stock_rules().0, i, sim.state(), CHINA),
        preview.gold_budget
    );
    next(&mut sim);
    // Rome opens the following round and takes the final payment.
    assert!(sim.state().diplomacy().deals().is_empty());
    assert_eq!(predict(sim.state(), None).opening.tax.outgoing, 0);
}

#[test]
fn restoration_keeps_god_king_slotted_without_faith_after_taxable_upkeep() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(home).unwrap().plot;
    spawn_unit(r, &mut w, CHINA, i.archer, center, None);
    let turn = w.state().turn();
    let mut p = w.player_mut(CHINA).unwrap();
    p.insert_civic(i.c_code_of_laws);
    p.set_gold(0);
    p.change_government(
        c6_core::GovernmentKind::NONE,
        turn,
        Some(crate::state::Anarchy {
            government: i.chiefdom,
            ends: turn,
            previous: vec![(c6_rules::PolicySlotKind::Economic, i.god_king)],
        }),
    );
    drop(p);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let expected = check(&mut sim);
    assert_eq!(expected.opening.tax.units, 100);
    assert_eq!(expected.opening.bankruptcy_amenities, 1);
    assert_eq!(expected.opening_income_q8.gold, 0);
    assert_eq!(expected.opening_income_q8.science, 0);
    assert!(expected.opening_income_q8.culture > 0);
    assert_eq!(expected.opening_income_q8.faith, 0);
    assert_eq!(expected.opening.active_policies, [i.god_king]);
    let player = sim.state().players().get(CHINA).unwrap();
    assert_eq!(player.government, i.chiefdom);
    assert!(player.has_policy(i.god_king));
    assert!(!player.has_policy_effects(i.god_king));
    assert!(expected.gold_budget.income > 0);
}

#[test]
fn mobilization_expires_conscription_after_charging_the_discounted_corps() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let center = w.state().cities().get(home).unwrap().plot;
    let archer = spawn_unit(r, &mut w, CHINA, i.archer, center, None);
    w.edit_unit(archer, |u| u.formation = c6_rules::MilitaryFormation::Corps);
    policy(&mut w, "conscription");
    let mobilization = r.policy(i.conscription).obsolete_civic.unwrap();
    let mut p = w.player_mut(CHINA).unwrap();
    p.set_current_civic(Some(mobilization));
    p.set_culture_overflow(1000000);
    drop(p);
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    let expected = check(&mut sim);
    assert_eq!(expected.opening.tax.units, 100);
    assert_eq!(expected.opening.civics, [mobilization]);
    assert!(expected.opening.active_policies.is_empty());
    assert_eq!(expected.gold_budget.units, 200);
}

#[cfg(feature = "native-replay")]
#[test]
fn opening_god_king_credits_faith_after_tax_on_civic_completion() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let cost = crate::progression::civic_cost(&s, r.civic(i.c_code_of_laws));
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mut p = w.player_mut(CHINA).unwrap();
    p.set_current_civic(Some(i.c_code_of_laws));
    p.set_culture_overflow(cost);

    let activate = |economic| {
        let mut sim = Simulator::from_snapshot(s.clone());
        sim.request_opening_policies(CHINA, vec![i.discipline, economic]);
        sim.finish_activation(ROME, &mut vec![]);
        sim.check_opening_policies().unwrap();
        let p = sim.state().players().get(CHINA).unwrap();
        assert!(p.has_civic(i.c_code_of_laws));
        assert!(p.has_policy(economic));
        (p.gold_precise(), p.faith_precise())
    };
    let (gold, faith) = activate(i.urban_planning);
    // The AI yield bonus rounds one faith to 276 Q8 ticks.
    assert_eq!(
        activate(i.god_king),
        (gold, faith + 276 * crate::state::income::TICK)
    );
}

#[cfg(feature = "native-replay")]
#[test]
fn opening_government_rebuilds_slots_before_faith_and_city_growth() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let cost = crate::progression::civic_cost(&s, r.civic(i.c_political_philosophy));
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(2);
    let mut p = w.player_mut(CHINA).unwrap();
    p.insert_civic(i.c_code_of_laws);
    p.insert_civic(i.c_early_empire);
    p.insert_civic(i.c_state_workforce);
    p.set_government(i.chiefdom);
    p.set_current_civic(Some(i.c_political_philosophy));
    p.set_culture_overflow(cost);

    let activate = |card| {
        let mut sim = Simulator::from_snapshot(s.clone());
        sim.request_opening_government(CHINA, i.classical_republic, vec![(3, card)]);
        sim.finish_activation(ROME, &mut vec![]);
        sim.check_opening_policies().unwrap();
        let p = sim.state().players().get(CHINA).unwrap();
        assert_eq!(p.government, i.classical_republic);
        let positions = crate::progression::government::policy_positions(r, sim.state(), p);
        assert_eq!(p.policy_positions(), [positions[3]]);
        p.faith_precise()
    };
    assert_eq!(
        activate(i.god_king) - activate(i.urban_planning),
        276 * crate::state::income::TICK
    );
}

#[cfg(feature = "native-replay")]
#[test]
fn opening_policy_waits_for_a_district_inspiration_before_the_next_city() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let origin = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, origin, 5);
    let cost = crate::progression::civic_cost(w.state(), r.civic(i.c_state_workforce));
    let mut p = w.player_mut(CHINA).unwrap();
    p.insert_tech(r.district(i.campus).prereq_tech.unwrap());
    p.insert_civic(i.c_code_of_laws);
    p.set_government(i.chiefdom);
    p.set_current_civic(Some(i.c_state_workforce));
    p.set_civic_progress_precise(i.c_state_workforce.index(), i64::from(cost) * 48);
    p.set_policy_unlocked_this_turn(false);
    policy(&mut w, "discipline");
    policy(&mut w, "urban_planning");
    let city = w.state().cities().get(home).unwrap();
    let campus =
        economy::district_sites(r, w.state(), city, w.state().players().get(CHINA).unwrap())
            .find(|item| matches!(item,District{kind,..} if *kind==i.campus))
            .unwrap();
    let mut s = orders(s, &[(home, campus), (other, Unit(i.builder))]);
    s.world_mut(&mut context)
        .edit_city(other, |c| c.queue[0].progress = 0);
    assert!(crate::progression::policy_unlock_cost(r, &s, CHINA) > 0);
    let activate = |change| {
        let mut sim = Simulator::from_snapshot(s.clone());
        if change {
            sim.request_opening_policies(CHINA, vec![i.discipline, i.god_king]);
        }
        sim.finish_activation(ROME, &mut vec![]);
        sim.check_opening_policies().unwrap();
        let p = sim.state().players().get(CHINA).unwrap();
        assert!(p.has_civic(i.c_state_workforce));
        assert_eq!(p.has_policy(i.god_king), change);
        let cities = sim.state().cities();
        (
            p.gold_precise(),
            p.faith_precise(),
            cities.get(home).unwrap().production_overflow,
            cities.get(other).unwrap().queue[0].progress,
        )
    };
    let (gold, faith, overflow, progress) = activate(false);
    let (after_gold, after_faith, after_overflow, after_progress) = activate(true);
    assert_eq!(
        (after_gold, after_faith, after_overflow),
        (gold, faith, overflow)
    );
    assert!(after_progress < progress);
}

#[cfg(feature = "native-replay")]
#[test]
fn growth_can_unlock_policies_without_finishing_production() {
    let (r, i) = stock_rules();
    let mut s = duel();
    let home = capital(&s, CHINA);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let origin = w.state().cities().get(home).unwrap().plot;
    let other = found(&mut w, origin, 5);
    // The capital's new citizen brings the empire to six.
    w.edit_city(home, |c| c.food_stored = 1499);
    w.edit_city(other, |c| c.population = 4);
    let civic = i.c_early_empire;
    let cost = crate::progression::civic_cost(w.state(), r.civic(civic));
    let mut p = w.player_mut(CHINA).unwrap();
    p.insert_civic(i.c_code_of_laws);
    p.set_government(i.chiefdom);
    p.set_current_civic(Some(civic));
    p.set_civic_progress_precise(civic.index(), i64::from(cost) * 48);
    p.set_policy_unlocked_this_turn(false);
    policy(&mut w, "discipline");
    policy(&mut w, "urban_planning");
    let mut s = orders(s, &[(home, Unit(i.builder)), (other, Unit(i.builder))]);
    for city in [home, other] {
        s.world_mut(&mut context)
            .edit_city(city, |c| c.queue[0].progress = 0);
    }
    let activate = |change| {
        let mut sim = Simulator::from_snapshot(s.clone());
        if change {
            sim.request_opening_policies(CHINA, vec![i.discipline, i.god_king]);
        }
        sim.finish_activation(ROME, &mut vec![]);
        sim.check_opening_policies().unwrap();
        let p = sim.state().players().get(CHINA).unwrap();
        assert!(p.has_civic(civic));
        assert_eq!(p.has_policy(i.god_king), change);
        assert_eq!(sim.state().cities().get(home).unwrap().population, 2);
        [home, other].map(|cid| sim.state().cities().get(cid).unwrap().queue[0].progress)
    };
    let [first, second] = activate(false);
    let [before, after] = activate(true);
    assert_eq!(before, first);
    assert!(after < second);
}
