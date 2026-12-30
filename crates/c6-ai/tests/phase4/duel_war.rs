use super::pacts::reload;
use super::*;
use c6_rules::{Era, Leader};
use c6_sim::{DiplomacyOrder::*, diplomacy};
use c6_sim::state::PlayerKind::{CityState, Major};
use c6_sim::state::diplomacy::WarCause::{Protectorate, Reconquest, Surprise, Suzerain};

const D: PlayerId = PlayerId::new(3);

fn duel(w: &mut WorldMut<'_>) {
    found(w, A, 2);
    found(w, B, 14);
    w.player_mut(A).unwrap().set_leader(Some(Leader::Trajan));
    w.player_mut(B)
        .unwrap()
        .set_leader(Some(Leader::QinShiHuang));
    w.set_met(A, B);
}
fn view(sim: &Simulator, p: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, p).unwrap()
}
fn decay(sim: &Simulator) -> GameState {
    let mut s = sim.snapshot();
    diplomacy::decay_grievances(
        stock_rules().0,
        &mut s.world_mut(&mut c6_sim::SimRuntime::setup()),
    );
    s
}

#[test]
fn capture_peace_checkpoint_and_reconquest_preserve_claim_until_return() {
    let ids = stock_rules().1;
    let (mut sim, city) = scenario(&[Major, Major], |w| {
        duel(w);
        w.player_mut(B)
            .unwrap()
            .insert_civic(ids.c_defensive_tactics);
        let city = found(w, B, 8);
        w.edit_city(city, |c| c.hp = 1);
        city
    });
    sim.execute(A, Command::Diplomacy(DeclareWar { target: B }))
        .unwrap();
    let mut state = sim.snapshot();
    let unit = spawn(
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
        A,
        ids.warrior,
        7,
    );
    c6_sim::visibility::refresh_all(
        stock_rules().0,
        &mut state.world_mut(&mut c6_sim::SimRuntime::setup()),
    );
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    attack(&mut sim, unit, 8);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    let charge = sim.state().diplomacy().get(A, B).grievances;
    assert_eq!(charge, 225);
    assert_eq!(decay(&sim).diplomacy().get(A, B).grievances, charge);
    let mut sim = reload(&sim, B, 10);
    assert!(!view(&sim, B).can_make_peace(A));
    assert!(
        sim.execute(B, Command::Diplomacy(MakePeace { target: A }))
            .is_err()
    );
    let mut sim = reload(&sim, B, 11);
    assert!(view(&sim, B).can_make_peace(A));
    sim.execute(B, Command::Diplomacy(MakePeace { target: A }))
        .unwrap();
    assert!(sim.state().cities().get(city).unwrap().occupied);
    super::pacts::accept_peace(&mut sim, B, A);
    assert!(!sim.state().cities().get(city).unwrap().occupied);
    assert_eq!(
        decay(&sim).diplomacy().get(A, B).grievances,
        charge + 75 - 9
    );
    sim.execute(B, Command::Diplomacy(Denounce { target: A }))
        .unwrap();
    let mut sim = reload(&sim, B, 20);
    let war = Command::Diplomacy(DeclareWarWithCause {
        target: A,
        cause: Reconquest,
    });
    assert!(sim.execute(B, war.clone()).is_err());
    let mut sim = reload(&sim, B, 21);
    assert!(view(&sim, B).can_declare_war_with_cause(A, Reconquest));
    sim.execute(B, war).unwrap();
    assert_eq!(sim.state().diplomacy().get(B, A).grievances, 25);
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(city, B);
    assert!(!s.diplomacy().get(A, B).occupies_original_city);
}

#[test]
fn only_met_major_balances_decay_and_possession_is_distinct_from_a_gift() {
    let (sim, ()) = scenario(&[Major, Major, CityState, Major], |w| {
        duel(w);
        found(w, C, 8);
        found(w, D, 21);
        w.set_met(A, C);
        w.add_grievances(A, C, 90);
        w.add_grievances(A, D, 90);
        w.add_grievances(A, B, 90);
        w.add_grievances(B, A, 20);
        let gift = found(w, B, 17);
        w.transfer_city(gift, A);
    });
    let mut s = decay(&sim);
    assert_eq!(s.diplomacy().get(A, C).grievances, 90);
    assert_eq!(s.diplomacy().get(A, D).grievances, 90);
    assert_eq!(s.diplomacy().get(A, B).grievances, 80);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Future);
    let cap = w.state().players().get(B).unwrap().capital;
    w.transfer_city(cap, A);
    diplomacy::decay_grievances(stock_rules().0, &mut w);
    assert_eq!(w.state().diplomacy().get(A, B).grievances, 81);
}

#[test]
fn protectorate_replaces_direct_war_expel_and_peace_follow_the_patron() {
    let ids = stock_rules().1;
    let (mut sim, ()) = scenario(&[Major, Major, CityState, CityState], |w| {
        duel(w);
        found(w, C, 8);
        found(w, D, 21);
        w.set_met(A, C);
        w.set_met(B, C);
        w.add_envoys(A, C, 1);
        w.add_envoys(B, C, 3);
        w.add_envoys(A, D, 3);
        w.player_mut(A).unwrap().set_envoys_available(1);
        w.player_mut(B)
            .unwrap()
            .insert_civic(ids.c_defensive_tactics);
    });
    sim.execute(A, Command::Diplomacy(DeclareWar { target: C }))
        .unwrap();
    assert_eq!(sim.state().diplomacy().war_cause(A, C), Some(Surprise));
    assert_eq!(sim.state().diplomacy().get(A, B).grievances, 100);
    assert_eq!(sim.state().effective_envoys(A, C), 0);
    assert!(sim.state().is_at_war(D, C));
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let visitor = spawn(&mut w, A, ids.warrior, 7);
    w.edit_unit(visitor, |u| u.standing_order = StandingOrder::Sleep);
    w.set_active_player(B);
    w.set_turn(3);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(B, Command::Diplomacy(Denounce { target: A }))
        .unwrap();
    sim.execute(
        B,
        Command::Diplomacy(DeclareWarWithCause {
            target: A,
            cause: Protectorate,
        }),
    )
    .unwrap();
    let d = sim.state().diplomacy();
    assert_eq!(d.war_cause(A, C), Some(Suzerain(B)));
    assert_eq!(d.get(A, C).war_declared_turn, 3);
    let unit = sim.state().units().get(visitor).unwrap();
    assert_ne!(sim.state().board().owner(unit.plot), Some(C));
    assert_eq!(unit.standing_order, StandingOrder::None);
    let mut sim = reload(&sim, A, 13);
    assert!(!view(&sim, A).can_send_envoy(C));
    assert!(!view(&sim, A).can_make_peace(C));
    sim.execute(A, Command::Diplomacy(MakePeace { target: B }))
        .unwrap();
    super::pacts::accept_peace(&mut sim, A, B);
    for id in [A, B, C, D] {
        assert!(sim.state().diplomacy().war_mask(id).is_empty());
    }
    assert_eq!(sim.state().diplomacy().get(A, C).peace_until, 23);
}

#[test]
fn a_tied_envoy_ends_inherited_wars_on_both_fronts_without_a_major_truce() {
    let ids = stock_rules().1;
    let (mut sim, ()) = scenario(&[Major, Major, CityState, CityState], |w| {
        duel(w);
        found(w, C, 8);
        found(w, D, 21);
        w.set_met(A, C);
        w.set_met(B, C);
        w.add_envoys(A, C, 2);
        w.add_envoys(B, C, 3);
        w.add_envoys(A, D, 3);
        w.player_mut(A).unwrap().set_envoys_available(2);
    });
    sim.execute(A, Command::Diplomacy(DeclareWar { target: B }))
        .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.change_weariness(A, C, 2050);
    let visitor = spawn(&mut w, A, ids.warrior, 7);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let send = Command::Diplomacy(SendEnvoy { city_state: C });
    sim.execute(A, send.clone()).unwrap();
    assert_eq!(sim.state().suzerain(C), None);
    assert!(sim.state().diplomacy().war_mask(C).is_empty());
    assert_eq!(sim.state().diplomacy().get(A, C).weariness, 50);
    assert!(view(&sim, A).can_declare_war(C));
    assert_ne!(
        sim.state()
            .board()
            .owner(sim.state().units().get(visitor).unwrap().plot),
        Some(C)
    );
    sim.execute(A, send).unwrap();
    assert_eq!(sim.state().suzerain(C), Some(A));
    assert!(sim.state().diplomacy().has_open_borders(C, A));
    assert_eq!(sim.state().diplomacy().war_cause(C, B), Some(Suzerain(A)));
    assert!(!sim.state().is_at_war(C, D));
}

#[test]
fn destruction_records_a_truce_for_the_returning_minor_even_with_noncombatants() {
    let (sim, ()) = scenario(&[Major, Major, CityState], |w| {
        duel(w);
        let city = found(w, C, 8);
        w.set_turn(6);
        w.set_met(A, C);
        w.begin_war(B, C, Surprise);
        w.change_weariness(B, C, 2030);
        w.transfer_city(city, B);
        assert_eq!(lifecycle::reconcile_defeats(stock_rules().0, w), [C]);
        w.transfer_city(city, C);
    });
    for p in [A, B] {
        assert_eq!(sim.state().diplomacy().get(p, C).peace_until, 16);
        assert!(!view(&sim, p).can_declare_war(C));
        assert!(view(&reload(&sim, p, 16), p).can_declare_war(C));
    }
    assert_eq!(sim.state().diplomacy().get(B, C).weariness, 2030);
}

#[path = "duel_war/domination.rs"]
mod domination;
