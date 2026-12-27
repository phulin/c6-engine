use super::*;
use c6_state::{
    congress::{Resolution, Target},
    diplomacy::{GrievanceReason::*, PromiseKind::*},
};

#[test]
fn return_uses_current_resolution_on_original_penalty_then_clips_to_net() {
    for (support, charged, refund) in [(false, 37, 18), (true, 37, 37)] {
        let (mut sim, city) = pending(WarCause::Territorial, |_, _, _| {});
        resolve(&mut sim, city, Choice::Keep);
        let mut state = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.edit_congress(|c| {
            c.resolutions.push(Resolution {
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
            let entries = v.grievance_log(b).unwrap().collect::<Vec<_>>();
            assert_eq!(entries.len(), 2);
            assert_eq!(entries[0].reason, CityOccupied("City 8".into()));
            assert_eq!(entries[1].reason, CityReturned("Renamed".into()));
            assert_eq!((entries[0].amount, entries[1].amount), (charged, -refund));
            assert_eq!((entries[0].turn, entries[1].turn), (1, 12));
            let tension = v.tension(b).unwrap();
            assert_eq!(tension.score, charged);
            assert_eq!(tension.last_increase, Some(1));
        }
        assert_eq!(points(&settled, B), charged - refund);
        let v = PlayerView::from_simulator(&settled, C).unwrap();
        assert_eq!(v.grievance_log(B).unwrap().count(), 0);
        assert_eq!(
            v.grievance_log(A)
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
        for kind in [Settlement, Excavation] {
            for (owner, other) in [(A, B), (C, B), (B, C), (A, C)] {
                w.record_incursion(owner, other, kind);
                w.record_incursion(owner, other, kind);
            }
        }
        (city, spawn(w, A, stock_rules().1.warrior, 7))
    });
    attack(&mut sim, unit, 8);
    resolve(&mut sim, city, Choice::Keep);
    let sim = reload(&sim, A, 6);
    let d = sim.state().diplomacy();
    for kind in [Settlement, Excavation] {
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
        (city, spawn(w, A, stock_rules().1.warrior, 7))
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
        let report = observer.grievance_log(A).unwrap().next().unwrap();
        assert_eq!(report.reason, reason);
        assert_eq!(report.amount, value);
        assert_eq!(observer.grievance_log(B).unwrap().count(), 0);
    }
}
