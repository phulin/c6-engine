use super::*;

fn legal(sim: &Simulator, city: CityId, k: UnitKind) -> bool {
    PlayerView::from_simulator(sim, A)
        .unwrap()
        .production_cost(city, Train(k))
        .is_some()
}

#[test]
fn successor_exclusions_are_major_only_but_both_obsolescence_cutoffs_apply_to_minors() {
    let (_, ids) = stock_rules();
    for kind in [PlayerKind::Major, PlayerKind::CityState] {
        for expired in [false, true] {
            let (sim, city) = scenario(&[kind, PlayerKind::Major, PlayerKind::Major], |w| {
                let city = found(w, A, 2);
                found(w, B, 11);
                found(w, C, 18);
                let mut p = w.player_mut(A).unwrap();
                p.insert_tech(ids.masonry);
                p.insert_tech(ids.archery);
                if expired {
                    p.insert_tech(ids.machinery);
                    p.insert_civic(ids.c_civil_engineering);
                }
                city
            });
            assert_eq!(
                legal(&sim, city, ids.slinger),
                !expired && kind == PlayerKind::CityState
            );
            assert_eq!(legal(&sim, city, ids.battering_ram), !expired);
            assert!(!legal(&sim, city, ids.siege_tower));
        }
    }
}

#[test]
fn immediate_resource_threshold_uses_available_stock_and_holds_from_other_cities() {
    let (_, ids) = stock_rules();
    for amount in [19, 20, 39, 40] {
        let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            let other = found(w, A, 8);
            found(w, B, 17);
            let mut p = w.player_mut(A).unwrap();
            p.insert_tech(ids.iron_working);
            p.strategic_stock_mut()[ids.iron.index()] = amount;
            (city, other)
        });
        assert_eq!(legal(&sim, city, ids.warrior), amount < 20);
        if amount >= 20 {
            set(&mut sim, other, Train(ids.swordsman));
            assert_eq!(legal(&sim, city, ids.warrior), amount < 40);
        }
    }
}

#[test]
fn active_queue_and_field_upgrades_traverse_all_unlocked_steps_and_retain_investment() {
    let (r, ids) = stock_rules();
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        (city, spawn(w, A, ids.slinger, 3))
    });
    set(&mut sim, city, Train(ids.slinger));
    credit(&mut sim, city, 711);
    let mut state = sim.snapshot();
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let mut p = w.player_mut(A).unwrap();
        p.insert_tech(ids.archery);
        p.insert_tech(ids.machinery);
        p.set_gold(100000);
    }
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let plan = economy::actions::prepare_upgrade(r, sim.state(), A, unit).unwrap();
    assert_eq!(plan.next_kind, ids.crossbowman);
    credit(&mut sim, city, 113);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.active_order().unwrap().item, Train(ids.crossbowman));
    assert_eq!(work(&sim, city), (824, 0));
    assert_eq!(c.suspended.len(), 1);
    assert_eq!(
        (c.suspended[0].item, c.suspended[0].progress),
        (Train(ids.slinger), -113)
    );
}

#[test]
fn an_invested_warrior_charges_for_the_replacement_once() {
    let (_, ids) = stock_rules();
    let (mut sim, city) = setup(|w, _| {
        w.player_mut(A).unwrap().insert_tech(ids.iron_working);
    });
    set(&mut sim, city, Train(ids.warrior));
    credit(&mut sim, city, 514);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .strategic_stock_mut()[ids.iron.index()] = 20;
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    for i in 1..=2 {
        credit(&mut sim, city, 100);
        assert_eq!(
            sim.state()
                .cities()
                .get(city)
                .unwrap()
                .active_order()
                .unwrap()
                .item,
            Train(ids.swordsman)
        );
        assert_eq!(work(&sim, city), (514 + 100 * i, 0));
        assert_eq!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .strategic_amount(ids.iron),
            0
        );
    }
    // The replacement spent our Iron. Resuming the old type must
    // consume the outstanding Production before new investment begins.
    set(&mut sim, city, Train(ids.warrior));
    assert_eq!(work(&sim, city), (-100, 0));
    credit(&mut sim, city, 37);
    assert_eq!(work(&sim, city), (-63, 0));
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    set(&mut sim, city, Train(ids.warrior));
    assert_eq!(work(&sim, city), (-63, 0));
    credit(&mut sim, city, 100);
    assert_eq!(work(&sim, city), (37, 0));
}

#[test]
fn a_replacement_finishing_on_first_credit_uses_the_original_overflow_limit() {
    let (_, ids) = stock_rules();
    let (mut sim, city) = setup(|_, _| {});
    set(&mut sim, city, Train(ids.slinger));
    credit(&mut sim, city, 1000);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .insert_tech(ids.archery);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert_eq!(credit(&mut sim, city, 5300), Some(Train(ids.archer)));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.production_overflow, 2800);
}
