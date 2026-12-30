use super::*;
use c6_core::{ResourceKind, TechKind, UnitKind};

fn legal(sim: &Simulator, city: CityId, k: UnitKind) -> bool {
    PlayerView::from_simulator(sim, A)
        .unwrap()
        .production_cost(city, Train(k))
        .is_some()
}

#[test]
fn successor_exclusions_are_major_only_but_both_obsolescence_cutoffs_apply_to_minors() {
    for kind in [PlayerKind::Major, PlayerKind::CityState] {
        for expired in [false, true] {
            let (sim, city) = scenario(&[kind, PlayerKind::Major, PlayerKind::Major], |w| {
                let city = found(w, A, 2);
                found(w, B, 11);
                found(w, C, 18);
                w.edit_player_facts(A, |p| {
                    p.techs.insert(TechKind::Masonry.index());
                    p.techs.insert(TechKind::Archery.index());
                    if expired {
                        p.techs.insert(TechKind::Machinery.index());
                        p.civics
                            .insert(c6_core::CivicKind::CivilEngineering.index());
                    }
                });
                city
            });
            assert_eq!(
                legal(&sim, city, UnitKind::Slinger),
                !expired && kind == PlayerKind::CityState
            );
            assert_eq!(legal(&sim, city, UnitKind::BatteringRam), !expired);
            assert!(!legal(&sim, city, UnitKind::SiegeTower));
        }
    }
}

#[test]
fn immediate_resource_threshold_uses_available_stock_and_holds_from_other_cities() {
    for amount in [19, 20, 39, 40] {
        let (mut sim, (city, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 2);
            let other = found(w, A, 8);
            found(w, B, 17);
            w.edit_player_facts(A, |p| {
                p.techs.insert(TechKind::IronWorking.index());
            });
            w.edit_player(A, |p| {
                p.strategic_stock[ResourceKind::Iron.index()] = amount;
            });
            (city, other)
        });
        assert_eq!(legal(&sim, city, UnitKind::Warrior), amount < 20);
        if amount >= 20 {
            set(&mut sim, other, Train(UnitKind::Swordsman));
            assert_eq!(legal(&sim, city, UnitKind::Warrior), amount < 40);
        }
    }
}

#[test]
fn active_queue_and_field_upgrades_traverse_all_unlocked_steps_and_retain_investment() {
    let r = stock_rules();
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 17);
        (city, spawn(w, A, UnitKind::Slinger, 3))
    });
    set(&mut sim, city, Train(UnitKind::Slinger));
    credit(&mut sim, city, 711);
    let mut state = sim.snapshot();
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.edit_player_facts(A, |p| {
            p.techs.insert(TechKind::Archery.index());
            p.techs.insert(TechKind::Machinery.index());
        });
        w.edit_player(A, |p| {
            p.set_gold(100000);
        });
    }
    let mut sim = Simulator::from_snapshot(state);
    let plan = economy::actions::prepare_upgrade(r, sim.state(), A, unit).unwrap();
    assert_eq!(plan.next_kind, UnitKind::Crossbowman);
    credit(&mut sim, city, 113);
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.active_order().unwrap().item, Train(UnitKind::Crossbowman));
    assert_eq!(work(&sim, city), (824, 0));
    assert_eq!(c.suspended.len(), 1);
    assert_eq!(
        (c.suspended[0].item, c.suspended[0].progress),
        (Train(UnitKind::Slinger), -113)
    );
}

#[test]
fn an_invested_warrior_charges_for_the_replacement_once() {
    let (mut sim, city) = setup(|w, _| {
        w.edit_player_facts(A, |facts| facts.techs.insert(TechKind::IronWorking.index()));
    });
    set(&mut sim, city, Train(UnitKind::Warrior));
    credit(&mut sim, city, 514);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_player(A, |player| {
            player.strategic_stock[ResourceKind::Iron.index()] = 20
        });
    let mut sim = Simulator::from_snapshot(state);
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
            Train(UnitKind::Swordsman)
        );
        assert_eq!(work(&sim, city), (514 + 100 * i, 0));
        assert_eq!(
            sim.state()
                .players()
                .get(A)
                .unwrap()
                .strategic_amount(ResourceKind::Iron),
            0
        );
    }
    // The replacement spent our Iron. Resuming the old type must
    // consume the outstanding Production before new investment begins.
    set(&mut sim, city, Train(UnitKind::Warrior));
    assert_eq!(work(&sim, city), (-100, 0));
    credit(&mut sim, city, 37);
    assert_eq!(work(&sim, city), (-63, 0));
    sim.execute(
        A,
        Command::City(CityOrder::CancelProduction { city, index: 0 }),
    )
    .unwrap();
    set(&mut sim, city, Train(UnitKind::Warrior));
    assert_eq!(work(&sim, city), (-63, 0));
    credit(&mut sim, city, 100);
    assert_eq!(work(&sim, city), (37, 0));
}

#[test]
fn a_replacement_finishing_on_first_credit_uses_the_original_overflow_limit() {
    let (mut sim, city) = setup(|_, _| {});
    set(&mut sim, city, Train(UnitKind::Slinger));
    credit(&mut sim, city, 1000);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_player_facts(A, |facts| facts.techs.insert(TechKind::Archery.index()));
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(credit(&mut sim, city, 5300), Some(Train(UnitKind::Archer)));
    let c = sim.state().cities().get(city).unwrap();
    assert_eq!(c.production_overflow, 2800);
}
