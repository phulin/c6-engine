use super::*;
use c6_core::{BeliefId, UnitKind};
use c6_rules::{Difficulty, GovernorKind};
use c6_view::TurnReview::*;

fn human(w: &mut WorldMut<'_>) {
    w.player_mut(A)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Prince));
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
    assert!(v.can_end_turn());
    assert_eq!(
        v.iter_ready_units()
            .filter(|u| u.overstacked)
            .map(|u| u.unit)
            .collect::<Vec<_>>(),
        [guard, charge, other]
    );
    assert!(!v.can_sleep(charge) && !v.can_fortify(guard) && !v.can_skip(other));
    let mut deleted = restore(&s);
    deleted
        .execute(A, Command::Unit(UnitOrder::Delete { unit: other }))
        .unwrap();
    assert!(view(&deleted).can_sleep(charge) && view(&deleted).can_fortify(guard));
    assert!(
        s.execute(A, Command::Movement(SkipUnit { unit: charge }))
            .is_err()
    );
    issue(
        &mut s,
        MoveUnit {
            unit: other,
            to: plot(5),
        },
    );
    assert!(
        view(&s)
            .iter_ready_units()
            .any(|u| u.unit == other && u.formation_moved && !u.overstacked)
    );
    issue(&mut s, SkipUnit { unit: charge });
    assert_eq!(view(&s).iter_ready_units().count(), 1);
    issue(&mut s, Wake { unit: charge });
    issue(&mut s, Sleep { unit: charge });
    issue(&mut s, SkipUnit { unit: other });
    assert_eq!(view(&s).iter_ready_units().count(), 0);
    next(&mut s);
    assert_eq!(
        view(&s)
            .iter_ready_units()
            .map(|u| u.unit)
            .collect::<Vec<_>>(),
        [other]
    );
}

#[test]
fn considering_a_title_or_envoy_spends_nothing_and_new_opportunities_reopen_review() {
    let (mut sim, city) = scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::CityState,
        ],
        |w| {
            human(w);
            let city = found(w, A, 3);
            found(w, B, 20);
            found(w, C, 9);
            found(w, PlayerId::new(3), 15);
            let mut p = w.player_mut(A).unwrap();
            p.set_governor_titles(1);
            p.set_envoys_available(1);
            *p.faith_mut() = 2500;
            w.set_pantheon_founder(Some(A));
            w.set_met(C, A);
            city
        },
    );
    assert_eq!(
        view(&sim).turn_reviews(),
        [Pantheon, Envoys, AppointGovernor]
    );
    sim.execute(A, Command::ConsiderGovernors).unwrap();
    sim.execute(A, Command::ConsiderEnvoys).unwrap();
    let mut sim = restore(&sim);
    assert_eq!(view(&sim).turn_reviews(), [Pantheon]);
    assert_eq!(view(&sim).player().envoys_available, 1);
    let governor = GovernorKind::Victor;
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::AppointGovernor { governor }),
    )
    .unwrap();
    assert_eq!(view(&sim).turn_reviews(), [Pantheon, IdleGovernor]);
    sim.execute(
        A,
        Command::Progression(ProgressionOrder::AssignGovernor { governor, city }),
    )
    .unwrap();
    assert_eq!(view(&sim).turn_reviews(), [Pantheon]);
    let mut snapshot = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = snapshot.world_mut(&mut context);
    w.set_met(A, PlayerId::new(3));
    w.player_mut(A).unwrap().set_governor_titles(1);
    let mut sim = Simulator::from_snapshot(snapshot).with_runtime_verification(true);
    assert_eq!(
        view(&sim).turn_reviews(),
        [Pantheon, Envoys, AppointOrPromoteGovernor]
    );
    sim.execute(A, Command::ConsiderEnvoys).unwrap();
    let mut snapshot = sim.snapshot();
    snapshot
        .world_mut(&mut context)
        .player_mut(A)
        .unwrap()
        .set_envoys_available(2);
    let sim = Simulator::from_snapshot(snapshot);
    assert!(view(&sim).turn_reviews().contains(&Envoys));
}

#[test]
fn force_cannot_skip_an_active_disposition() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        found(w, A, 2);
        let city = found(w, B, 8);
        w.edit_city(city, |c| c.hp = 1);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let mut sim = restore(&sim);
    assert!(!view(&sim).can_force_end_turn());
    assert_eq!(
        sim.execute(A, Command::ForceEndTurn),
        Err(CommandError::PendingObligation(Obligation::ResolveCapture(
            city
        )))
    );
    assert!(view(&sim).turn_reviews().is_empty());
    assert_eq!(view(&sim).iter_ready_units().count(), 0);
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
            w.edit_unit(first, |u| u.standing_order = StandingOrder::Skip);
            w.edit_unit(second, |u| u.standing_order = StandingOrder::Fortify);
            (first, second)
        });
        let mut restored = restore(&s);
        let declare = Command::Diplomacy(c6_sim::DiplomacyOrder::DeclareWar { target: B });
        assert_eq!(
            s.execute(A, declare.clone()).unwrap().events,
            restored.execute(A, declare).unwrap().events
        );
        assert_eq!(s.state(), restored.state());
        let v = view(&s);
        let a = v.own_unit(first).unwrap();
        let b = v.own_unit(second).unwrap();
        assert_eq!(*first_exit.get_or_insert(a.plot), a.plot);
        assert_ne!(a.plot, b.plot);
        assert_ne!(a.plot, plot(11));
        assert_ne!(b.plot, plot(11));
        assert_eq!(
            v.iter_ready_units().map(|u| u.unit).collect::<Vec<_>>(),
            [first, second]
        );
        for id in [first, second] {
            assert!(v.can_skip(id) && !v.is_overstacked(id));
        }
    }
}

#[test]
fn prophet_checks_escort_stack_before_founding_and_can_detach() {
    let (mut s, prophet) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        let city = found(w, A, 3);
        found(w, B, 20);
        w.player_mut(A)
            .unwrap()
            .set_pantheon(Some(BeliefId::ReligiousSettlements));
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
    assert!(view(&s).is_overstacked(prophet));
    assert_eq!(view(&s).founding_beliefs(prophet).count(), 0);
    assert!(s.execute(A, cmd.clone()).is_err());
    issue(&mut s, BreakEscort { unit: prophet });
    assert!(!view(&s).is_overstacked(prophet));
    assert!(view(&s).founding_beliefs(prophet).next().is_some());
    s.execute(A, cmd).unwrap();
}
