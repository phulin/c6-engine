use super::*;
use c6_core::UnitKind;
use c6_sim::state::{
    congress::{Resolution, Target},
    diplomacy::{GrievanceReason::*, PromiseKind::*},
};

#[test]
fn return_uses_current_resolution_on_original_penalty_then_clips_to_net() {
    for (support, charged, refund) in [(false, 37, 18), (true, 37, 37)] {
        let (mut sim, city) = pending(WarCause::Territorial, |_, _, _| {});
        resolve(&mut sim, city, Choice::Keep);
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.edit_congress(|congress| {
            congress.resolutions.push(Resolution {
                target: Target::Grievances(B),
                support,
            })
        });
        w.edit_city(city, |c| c.name = "Renamed".into());
        let sim = reload(&Simulator::from_snapshot(state), A, 11);
        let mut proposal = terms(&sim);
        proposal.peace.as_mut().unwrap()[0].settlement = CitySettlement::Return;
        let settled = reload(&agree(sim, proposal), A, 13);
        for (a, b) in [(A, B), (B, A)] {
            let v = PlayerView::from_simulator(&settled, a).unwrap();
            let entries = v
                .relation(b)
                .map(|_| settled.state().diplomacy().grievance_log(a, b))
                .unwrap()
                .collect::<Vec<_>>();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0].reason, CityOccupied("City 8".into()));
            assert_eq!(entries[1].reason, CityReturned("Renamed".into()));
            assert_eq!((entries[0].amount, entries[1].amount), (charged, -refund));
            assert_eq!((entries[0].turn, entries[1].turn), (1, 12));
            let tension = v
                .relation(b)
                .map(|_| settled.state().diplomacy().tension(a, b))
                .unwrap();
            assert_eq!(tension.score, charged);
            assert_eq!(tension.last_increase, Some(1));
        }
        assert_eq!(points(&settled, B), charged - refund);
        let v = PlayerView::from_simulator(&settled, C).unwrap();
        assert_eq!(
            v.relation(B)
                .map(|_| settled.state().diplomacy().grievance_log(C, B))
                .unwrap()
                .count(),
            0
        );
        assert_eq!(
            v.relation(A)
                .map(|_| settled.state().diplomacy().grievance_log(C, A))
                .unwrap()
                .map(|e| e.amount)
                .collect::<Vec<_>>(),
            [9, -9]
        );
    }
}

#[test]
fn eliminated_offender_loses_each_observers_incursions_but_keeps_its_own() {
    let (mut sim, (city, unit)) = scenario(&[MAJOR; 3], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        found(w, C, 20);
        w.edit_city(city, |c| c.hp = 1);
        w.set_turn(5);
        w.begin_war(A, B, WarCause::Formal);
        w.set_met(A, C);
        w.set_met(B, C);
        for kind in [Settlement, Excavation, Espionage, Conversion] {
            for (owner, other) in [(A, B), (C, B), (B, C), (A, C)] {
                w.record_incursion(owner, other, kind);
                w.record_incursion(owner, other, kind);
            }
        }
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    resolve(&mut sim, city, Choice::Keep);
    let sim = reload(&sim, A, 6);
    let d = sim.state().diplomacy();
    for kind in [Settlement, Excavation, Espionage, Conversion] {
        assert_eq!(d.incursions(A, B, kind), 0);
        assert_eq!(d.incursions(C, B, kind), 0);
        assert_eq!(d.incursions(B, C, kind), 2);
        assert_eq!(d.incursions(A, C, kind), 2);
    }
    assert_eq!(
        d.grievance_log(C, A).last().unwrap().reason,
        LastCityOccupied("City 8".into())
    );
}

#[test]
fn city_state_conquest_and_raze_preserve_the_incident_name_after_removal() {
    let (mut sim, (city, unit)) = scenario(&[MAJOR, MINOR, MAJOR], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        found(w, C, 20);
        w.edit_city(city, |c| c.hp = 1);
        w.set_met(A, C);
        w.set_met(B, C);
        w.begin_war(A, B, WarCause::Surprise);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    for (choice, reason, value) in [
        (Choice::Keep, CityStateConquered("City 8".into()), 50),
        (Choice::Raze, CityStateRazed("City 8".into()), 100),
    ] {
        let mut branch = reload(&sim, A, 1);
        resolve(&mut branch, city, choice);
        let branch = reload(&branch, C, 2);
        let observer = PlayerView::from_simulator(&branch, C).unwrap();
        let report = observer
            .relation(A)
            .map(|_| branch.state().diplomacy().grievance_log(C, A))
            .unwrap()
            .next()
            .unwrap();
        assert_eq!(report.reason, reason);
        assert_eq!(report.amount, value);
        assert_eq!(
            observer
                .relation(B)
                .map(|_| branch.state().diplomacy().grievance_log(C, B))
                .unwrap()
                .count(),
            0
        );
    }
}

#[test]
fn occupation_uses_each_listeners_current_defensive_balance() {
    for (decision, base) in [(Choice::Keep, 50), (Choice::Raze, 150)] {
        let (mut sim, city) = pending(WarCause::Formal, |w, _, _| w.add_grievances(B, A, 25));
        resolve(&mut sim, city, decision);
        assert_eq!(points(&sim, C), base / 4);
        assert_eq!(
            sim.state().players().get(C).unwrap().city_captured_turn,
            (decision == Choice::Keep).then_some(1)
        );
    }
}

#[test]
fn conquest_reports_the_defender_but_disposition_charges_the_preoccupation_owner() {
    let d = PlayerId::new(3);
    let (mut sim, (city, unit)) = scenario(&[MAJOR; 4], |w| {
        for (id, x) in [(A, 2), (B, 14), (C, 19), (d, 23)] {
            found(w, id, x);
        }
        let city = found(w, C, 8);
        w.transfer_city(city, B);
        w.edit_city(city, |c| {
            c.hp = 1;
            c.occupied = true;
            c.owner_before_occupation = Some(d);
            c.occupation_grievances = vec![(C, 42)];
        });
        w.begin_war(A, B, WarCause::Formal);
        w.begin_war(A, d, WarCause::Holy);
        w.set_met(A, C);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    assert_eq!(sim.state().pending_capture().unwrap().previous_owner, B);
    let mut raze = reload(&sim, A, 1);
    resolve(&mut raze, city, Choice::Raze);
    let mut keep = reload(&sim, A, 1);
    resolve(&mut keep, city, Choice::Keep);
    assert_eq!(
        keep.state()
            .cities()
            .get(city)
            .unwrap()
            .occupation_grievances,
        [(d, 25)]
    );
    for (branch, reason, n) in [
        (&raze, CityRazed("City 8".into()), 1),
        (&keep, CityOccupied("City 8".into()), 0),
    ] {
        let view = PlayerView::from_simulator(branch, A).unwrap();
        assert_eq!(view.relation(d).unwrap().history.cities_razed, n);
        assert_eq!(
            view.relation(d)
                .map(|_| branch.state().diplomacy().grievance_log(A, d))
                .unwrap()
                .last()
                .unwrap()
                .reason,
            reason
        );
        assert_eq!(points(branch, d), 25);
        for other in [B, C] {
            assert_eq!(view.relation(other).unwrap().history.cities_razed, 0);
            assert_eq!(points(branch, other), 0);
        }
    }
}

#[test]
fn defeated_major_retains_automatic_cessions_in_owner_slot_order_before_last_city() {
    let (mut sim, (capital, unit)) = scenario(&[MAJOR; 3], |w| {
        found(w, A, 2);
        let capital = found(w, B, 8);
        found(w, C, 22);
        let earlier = found(w, B, 13);
        let later = found(w, B, 17);
        for (city, charge) in [(later, 34), (earlier, 11)] {
            w.transfer_city(city, A);
            w.edit_city(city, |c| {
                c.owner_before_occupation = Some(B);
                c.occupied = true;
                c.occupation_grievances = vec![(B, charge)];
            });
        }
        w.edit_city(capital, |c| c.hp = 1);
        w.begin_war(A, B, WarCause::Formal);
        (capital, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    assert!(!sim.state().players().get(B).unwrap().alive);
    assert_eq!(points(&sim, B), 45);
    resolve(&mut sim, capital, Choice::Keep);
    let sim = reload(&sim, A, 2);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.relation(B)
            .map(|_| sim.state().diplomacy().grievance_log(A, B))
            .unwrap()
            .map(|e| (e.amount, e.reason.clone()))
            .collect::<Vec<_>>(),
        [
            (34, CityCeded("City 17".into())),
            (11, CityCeded("City 13".into())),
            (150, LastCityOccupied("City 8".into()))
        ]
    );
    assert_eq!(
        view.relation(B)
            .map(|rel| sim.state().diplomacy().get(B, A).grievances - rel.grievances),
        Some(-195)
    );
    assert_eq!(
        view.relation(B)
            .map(|_| sim.state().diplomacy().tension(A, B))
            .unwrap()
            .score,
        195
    );
}

#[test]
fn minor_raze_signals_all_contacts_and_liberation_counts_the_recipient() {
    let d = PlayerId::new(3);
    let (mut sim, (city, unit)) = scenario(&[MAJOR, MINOR, MAJOR, MINOR], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        found(w, C, 15);
        found(w, d, 21);
        w.edit_city(city, |c| c.hp = 1);
        w.set_met(A, d);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    resolve(&mut sim, city, Choice::Raze);
    let sim = reload(&sim, A, 2);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(view.relation(B).unwrap().history.cities_razed, 1);
    assert_eq!(
        view.relation(d)
            .map(|rel| sim.state().diplomacy().get(d, A).grievances - rel.grievances),
        Some(-100)
    );
    for kind in [MAJOR, MINOR] {
        let (sim, _) = revival(kind, Era::Medieval, false);
        let d = sim.state().diplomacy();
        assert_eq!(d.get(A, C).history.cities_liberated, 1);
        assert_eq!(d.get(A, B).history.cities_liberated, 0);
    }
}
