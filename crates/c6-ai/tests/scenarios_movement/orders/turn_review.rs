use super::*;
use c6_core::{BeliefId, UnitKind};
use c6_rules::Difficulty;

fn human(w: &mut WorldMut<'_>) {
    w.set_human_difficulty(A, Some(Difficulty::Prince));
}

#[test]
fn temporary_stack_restricts_the_formation_until_a_member_leaves_or_is_deleted() {
    let (mut s, (guard, charge, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        spawn(w, B, UnitKind::Settler, 20);
        let guard = spawn(w, A, UnitKind::Warrior, 4);
        let charge = spawn(w, A, UnitKind::Settler, 4);
        w.link_escort(guard, charge);
        (guard, charge, spawn(w, A, UnitKind::Warrior, 4))
    });
    let v = view(&s);
    assert!(
        !c6_sim::movement::orders::can_sleep(s.state(), v.actor(), charge)
            && !v.can_fortify(guard)
            && !v.can_skip(other)
    );
    let mut deleted = restore(&s);
    deleted
        .execute(A, Command::Unit(UnitOrder::Delete { unit: other }))
        .unwrap();
    assert!(
        c6_sim::movement::orders::can_sleep(deleted.state(), view(&deleted).actor(), charge)
            && view(&deleted).can_fortify(guard)
    );
    assert!(
        !s.submit_operation(A, Command::Movement(SkipUnit { unit: charge }))
            .unwrap()
    );
    issue(
        &mut s,
        MoveUnit {
            unit: other,
            to: plot(5),
        },
    );
    issue(&mut s, SkipUnit { unit: charge });
    issue(&mut s, Wake { unit: charge });
    issue(&mut s, Sleep { unit: charge });
    issue(&mut s, SkipUnit { unit: other });
    next(&mut s);
}

#[test]
fn force_keeps_an_unhandled_conquest_before_handing_off() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        found(w, A, 2);
        let city = found(w, B, 8);
        w.set_city_hp(city, 1);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let mut sim = restore(&sim);
    sim.execute(A, Command::ForceEndTurn).unwrap();
    let s = sim.state();
    assert!(s.pending_capture().is_none());
    assert_eq!(s.cities().get(city).unwrap().owner, A);
    assert_eq!(s.victory().unwrap().winner, A);
}

#[test]
fn reused_local_slot_gets_first_war_exit_and_both_units_wake() {
    let mut first_exit = None;
    for reuse in [false, true] {
        let (mut s, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
            human(w);
            found(w, A, 3);
            found(w, B, 12);
            w.set_met(A, B);
            let first = spawn(w, A, UnitKind::Warrior, 11);
            let second = spawn(w, A, UnitKind::Warrior, 11);
            let first = if reuse {
                w.remove_unit(first);
                spawn(w, A, UnitKind::Warrior, 11)
            } else {
                first
            };
            w.set_unit_orders(first, UnitOrders::SKIP);
            w.set_unit_orders(
                second,
                UnitOrders::active(c6_sim::state::UnitOperation::Fortify),
            );
            (first, second)
        });
        let mut restored = restore(&s);
        let declare = Command::Diplomacy(c6_sim::DiplomacyOrder::DeclareWar { target: B });
        assert_eq!(
            s.execute(A, declare.clone()).unwrap(),
            restored.execute(A, declare).unwrap()
        );
        assert_eq!(s.state(), restored.state());
        let v = view(&s);
        let a = v.own_unit(first).unwrap();
        let b = v.own_unit(second).unwrap();
        assert_eq!(*first_exit.get_or_insert(a.plot), a.plot);
        assert_ne!(a.plot, b.plot);
        assert_ne!(a.plot, plot(11));
        assert_ne!(b.plot, plot(11));
        for id in [first, second] {
            assert!(
                v.can_skip(id)
                    && !v
                        .own_unit(id)
                        .is_some_and(|u| c6_sim::movement::orders::observed_crowded(s.state(), u))
            );
        }
    }
}

#[test]
fn prophet_checks_escort_stack_before_founding_and_can_detach() {
    let (mut s, prophet) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        let city = found(w, A, 3);
        found(w, B, 20);
        w.set_pantheon(A, Some(BeliefId::ReligiousSettlements));
        economy::complete_item(
            w,
            city,
            c6_sim::state::ProductionItem::District {
                kind: c6_core::DistrictKind::HolySite,
                plot: plot(4),
            },
        );
        let prophet = spawn(w, A, UnitKind::GreatProphet, 4);
        let guard = spawn(w, A, UnitKind::Warrior, 4);
        w.link_escort(guard, prophet);
        spawn(w, A, UnitKind::Warrior, 4);
        prophet
    });
    let cmd = Command::Religion(c6_sim::ReligionOrder::FoundReligion {
        prophet,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
    });
    assert!(
        view(&s)
            .own_unit(prophet)
            .is_some_and(|u| c6_sim::movement::orders::observed_crowded(s.state(), u))
    );
    assert!(s.execute(A, cmd.clone()).is_err());
    issue(&mut s, BreakEscort { unit: prophet });
    assert!(
        !view(&s)
            .own_unit(prophet)
            .is_some_and(|u| c6_sim::movement::orders::observed_crowded(s.state(), u))
    );
    s.execute(A, cmd).unwrap();
}
