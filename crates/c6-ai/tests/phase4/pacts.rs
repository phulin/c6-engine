use super::*;
use c6_core::UnitKind;
use c6_rules::Alliance;
use c6_sim::DiplomacyOrder;
use c6_sim::diplomacy;
use c6_sim::state::{
    TradeRoute,
    diplomacy::{Deal, Payment, Terms, WarCause},
};

const D: PlayerId = PlayerId::new(3);
const E: PlayerId = PlayerId::new(4);
const F: PlayerId = PlayerId::new(5);
const MAJOR: PlayerKind = PlayerKind::Major;
const MINOR: PlayerKind = PlayerKind::CityState;

pub(super) fn agreement(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId, kind: Option<Alliance>) {
    w.set_met(a, b);
    w.add_deal(Deal {
        from: a,
        to: b,
        active: true,
        expires: 31,
        terms: Terms {
            friendship: kind.is_none(),
            alliance: kind,
            ..Default::default()
        },
    });
}
pub(super) fn reload(sim: &Simulator, actor: PlayerId, turn: u32) -> Simulator {
    let mut state: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn);
    w.set_active_player(actor);
    Simulator::from_snapshot(state)
}
pub(super) fn accept_peace(
    sim: &mut Simulator,
    from: PlayerId,
    to: PlayerId,
) -> Vec<c6_sim::Observation> {
    assert!(sim.state().is_at_war(from, to));
    let turn = sim.state().turn();
    *sim = reload(sim, to, turn);
    let result = sim
        .trace_decision(to, Command::Deal(diplomacy::deals::Order::Accept { from }))
        .unwrap();
    *sim = reload(sim, from, turn);
    result
}
fn wars(sim: &mut Simulator, target: PlayerId) -> Vec<(PlayerId, PlayerId)> {
    sim.trace_decision(A, Command::Diplomacy(DiplomacyOrder::DeclareWar { target }))
        .unwrap()
        .into_iter()
        .filter_map(|e| match e {
            c6_sim::Observation::WarDeclared { aggressor, target } => Some((aggressor, target)),
            _ => None,
        })
        .collect()
}
fn four(w: &mut WorldMut<'_>) -> [CityId; 4] {
    w.set_met(A, B);
    [
        found(w, A, 2),
        found(w, B, 8),
        found(w, C, 14),
        found(w, D, 21),
    ]
}

#[test]
fn pact_defenders_join_once_force_contact_and_do_not_chain() {
    let (mut sim, _) = scenario(&[MAJOR; 4], |w| {
        four(w);
        agreement(w, B, C, Some(Alliance::Research));
        agreement(w, C, D, Some(Alliance::Cultural));
        agreement(w, A, D, Some(Alliance::Military));
    });
    assert!(!sim.state().diplomacy().has_met(A, C));
    assert_eq!(wars(&mut sim, B), [(A, B), (C, A)]);
    let s = sim.state();
    let d = s.diplomacy();
    assert_eq!(d.get(A, B).initiated_war, Some(WarCause::Surprise));
    assert_eq!(d.get(A, C).initiated_war, None);
    assert_eq!(d.get(C, A).initiated_war, Some(WarCause::DefensivePact));
    assert!(d.has_met(A, C));
    assert!(!s.is_at_war(D, B));
    assert!(!s.is_at_war(D, C));
    assert_eq!(d.get(A, B).grievances, 150);
    assert_eq!(d.get(A, C).grievances, 18);
    assert_eq!(d.get(C, A).grievances, 0);
    for id in [A, B] {
        assert!(
            s.players()
                .get(id)
                .unwrap()
                .civic_boosts
                .contains(c6_core::CivicKind::DefensiveTactics.index())
        );
    }
    for id in [A, C] {
        assert!(
            s.players()
                .get(id)
                .unwrap()
                .tech_boosts
                .contains(c6_core::TechKind::Writing.index())
        );
    }
    let mut early = reload(&sim, A, 10);
    assert!(
        early
            .trace_decision(
                A,
                Command::Diplomacy(DiplomacyOrder::MakePeace { target: C })
            )
            .is_err()
    );
    let mut ready = reload(&sim, A, 11);
    ready
        .execute(
            A,
            Command::Diplomacy(DiplomacyOrder::MakePeace { target: B }),
        )
        .unwrap();
    accept_peace(&mut ready, A, B);
    assert!(ready.state().is_at_war(A, C));
    assert!(!ready.state().is_at_war(A, B));
    assert!(
        ready
            .trace_decision(
                A,
                Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B })
            )
            .is_err()
    );
}

#[test]
fn pact_respects_friendship_alliance_peace_and_existing_war() {
    for mode in 0..4 {
        let (mut sim, _) = scenario(&[MAJOR; 4], |w| {
            four(w);
            agreement(w, B, C, Some(Alliance::Military));
            agreement(w, B, D, None);
            w.set_met(A, D);
            w.set_met(A, C);
            match mode {
                0 => agreement(w, A, C, None),
                1 => agreement(w, A, C, Some(Alliance::Religious)),
                2 => {
                    w.set_war(A, C, true);
                    w.set_war(A, C, false);
                }
                _ => w.set_war(A, C, true),
            }
            w.set_turn(5);
        });
        assert_eq!(wars(&mut sim, B), [(A, B)]);
        let d = sim.state().diplomacy();
        assert_eq!(d.at_war(A, C), mode == 3);
        if mode == 3 {
            assert_eq!(d.get(A, C).war_declared_turn, 1);
        }
        assert!(!d.at_war(A, D));
        assert_eq!(d.get(A, D).grievances, 9);
        assert_eq!(d.get(A, C).grievances, 18);
    }
}

#[test]
fn defending_ally_recalls_trade_and_cancels_only_opponent_agreements() {
    let (mut sim, trader) = scenario(&[MAJOR; 4], |w| {
        let [a, _, c, _] = four(w);
        agreement(w, B, C, Some(Alliance::Economic));
        let trader = spawn(w, C, UnitKind::Trader, 12);
        w.add_trade_route(TradeRoute {
            owner: C,
            origin: c,
            destination: a,
            path: vec![],
            started_turn: 1,
            turns_remaining: 15,
            trader_unit: trader,
        });
        for active in [true, false] {
            w.add_deal(Deal {
                from: C,
                to: A,
                active,
                expires: 21,
                terms: Terms {
                    give: Payment {
                        open_borders: true,
                        gold_per_turn: 5,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            });
        }
        trader
    });
    assert!(sim.state().diplomacy().has_open_borders(C, A));
    wars(&mut sim, B);
    let s = sim.state();
    assert_eq!(sim.state().diplomacy().deals().iter().filter(|d|d.partner(C).is_some() && !(d.active && sim.state().is_at_war(d.from,d.to))).count(), 1);
    assert_eq!(
        sim.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.active && d.partner(C).is_some() && sim.state().is_at_war(d.from, d.to)
            })
            .count(),
        1
    );
    assert!(
        sim.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.active && d.partner(C).is_some() && sim.state().is_at_war(d.from, d.to)
            })
            .next()
            .unwrap()
            .active
    );
    assert!(s.diplomacy().get(C, B).alliance);
    assert!(!s.diplomacy().has_open_borders(C, A));
    assert!(s.trade_routes().is_empty());
    assert_eq!(s.units().get(trader).unwrap().plot, plot(14));
    sim.execute(A, Command::ForceEndTurn).unwrap();
    assert_eq!(sim.state().diplomacy().deals().len(), 1);
    assert!(sim.state().diplomacy().get(C, B).alliance);
}

#[test]
fn opposing_city_states_follow_suzerains_and_cannot_make_separate_peace() {
    let (mut sim, _) = scenario(&[MAJOR, MAJOR, MINOR, MINOR], |w| {
        four(w);
        w.add_envoys(A, C, 3);
        w.add_envoys(B, D, 3);
        w.add_envoys(A, D, 2);
        w.set_met(A, D);
        w.set_war(C, B, true);
        w.set_war(C, B, false);
    });
    let edges = wars(&mut sim, B);
    assert_eq!(edges, [(A, B), (C, B), (D, C), (D, A), (C, D)]);
    let d = sim.state().diplomacy();
    for (a, b) in [(A, B), (C, B), (D, A), (C, D)] {
        assert!(d.at_war(a, b));
    }
    assert_eq!(d.war_cause(B, C), Some(WarCause::Suzerain(A)));
    assert_eq!(d.get(A, D).envoys_sent, 2);
    assert_eq!(d.get(A, D).grievances, 0);
    let mut sim = reload(&sim, A, 11);
    assert!(
        sim.trace_decision(
            A,
            Command::Diplomacy(DiplomacyOrder::MakePeace { target: D })
        )
        .is_err()
    );
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::MakePeace { target: B }),
    )
    .unwrap();
    let events = accept_peace(&mut sim, A, B);
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, c6_sim::Observation::PeaceMade { .. }))
            .count(),
        4
    );
    for id in [A, B, C, D] {
        assert!(sim.state().diplomacy().war_mask(id).is_empty());
    }
}

#[test]
fn envoy_ties_end_only_inherited_wars_and_new_suzerains_join_immediately() {
    let (mut sim, _) = scenario(&[MAJOR, MAJOR, MAJOR, MINOR, MAJOR, MINOR], |w| {
        four(w);
        spawn(w, E, UnitKind::Settler, 17);
        spawn(w, F, UnitKind::Settler, 19);
        for minor in [D, F] {
            w.set_met(C, minor);
            w.set_met(A, minor);
            // Only D's patron goes to war with A.
            w.add_envoys(if minor == D { B } else { E }, minor, 3);
            w.add_envoys(C, minor, 2);
        }
        w.player_mut(C).unwrap().set_envoys_available(3);
        w.set_war(C, E, true);
    });
    wars(&mut sim, F);
    wars(&mut sim, B);
    assert!(sim.state().is_at_war(A, D));
    let mut sim = reload(&sim, C, 2);
    for minor in [D, F] {
        sim.execute(
            C,
            Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: minor }),
        )
        .unwrap();
        assert_eq!(sim.state().suzerain(minor), None);
    }
    let d = sim.state().diplomacy();
    assert_eq!(d.get(A, D).peace_until, 0);
    assert!(!d.at_war(A, D));
    assert!(d.at_war(A, F));
    assert!(diplomacy::can_declare_war(sim.state(), A, D).is_ok());
    sim.execute(
        C,
        Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state: D }),
    )
    .unwrap();
    assert_eq!(sim.state().suzerain(D), Some(C));
    assert_eq!(
        sim.state().diplomacy().war_cause(D, E),
        Some(WarCause::Suzerain(C))
    );
}

#[test]
fn only_the_aggressor_loses_envoy_access_until_peace() {
    let (mut sim, _) = scenario(&[MAJOR, MAJOR, MAJOR, MINOR, MINOR], |w| {
        four(w);
        spawn(w, E, UnitKind::Settler, 17);
        for minor in [D, E] {
            w.set_met(A, minor);
            w.add_envoys(A, minor, 2);
        }
        w.add_envoys(B, D, 3);
        w.player_mut(A).unwrap().set_envoys_available(2);
    });
    wars(&mut sim, E);
    wars(&mut sim, B);
    let send = |city_state| Command::Diplomacy(DiplomacyOrder::SendEnvoy { city_state });
    assert!(sim.state().is_at_war(A, D));
    assert!(sim.state().is_at_war(A, E));
    assert!(sim.trace_decision(A, send(E)).is_err());
    sim.execute(A, send(D)).unwrap();
    assert_eq!(sim.state().suzerain(D), None);
    assert!(!sim.state().is_at_war(A, D));
    assert_eq!(sim.state().effective_envoys(A, D), 3);

    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    diplomacy::apply_send_envoy(&mut w, A, E);
    assert_eq!(w.state().effective_envoys(A, E), 0);
    assert_eq!(w.state().players().get(A).unwrap().envoys_available, 1);
    w.end_war(A, E, true);
    assert!(diplomacy::can_send_envoy(w.state(), A, E).is_ok());
}

#[test]
fn attack_on_minor_removes_attackers_envoys_and_grieves_met_stakeholders() {
    let (mut sim, _) = scenario(&[MAJOR, MAJOR, MAJOR, MINOR], |w| {
        four(w);
        w.set_met(A, C);
        w.set_met(A, D);
        w.add_envoys(A, D, 2);
        w.add_envoys(B, D, 3);
        w.add_envoys(C, D, 1);
    });
    assert_eq!(wars(&mut sim, D), [(A, D)]);
    let d = sim.state().diplomacy();
    assert_eq!(d.get(A, D).envoys_sent, 0);
    assert_eq!(d.get(A, B).grievances, 100);
    assert_eq!(d.get(A, C).grievances, 50);
    assert_eq!(d.war_cause(A, D), Some(WarCause::Surprise));
    assert!(!d.at_war(A, B));
}

#[test]
fn defensive_pact_weariness_uses_zero_declaration_modifier_on_both_sides() {
    let (mut sim, unit) = scenario(&[MAJOR; 4], |w| {
        four(w);
        agreement(w, B, C, Some(Alliance::Military));
        w.set_world_era(c6_rules::Era::Medieval);
        spawn(w, C, UnitKind::Warrior, 5);
        spawn(w, A, UnitKind::Warrior, 4)
    });
    wars(&mut sim, B);
    let mut sim = reload(&sim, A, 2);
    attack(&mut sim, unit, 5);
    let d = sim.state().diplomacy();
    assert_eq!(d.get(A, C).weariness, 32);
    assert_eq!(d.get(C, A).weariness, 32);
}

#[test]
fn defensive_grievance_share_truncates_before_alliance_and_friendship_percentages() {
    let (mut sim, _) = scenario(&[MAJOR; 4], |w| {
        four(w);
        w.set_met(A, D);
        agreement(w, B, C, Some(Alliance::Military));
        agreement(w, B, D, None);
        w.add_grievances(A, B, 10);
    });
    wars(&mut sim, B);
    let d = sim.state().diplomacy();
    assert_eq!(d.get(A, B).grievances, 160);
    assert_eq!(d.get(A, C).grievances, 18);
    assert_eq!(d.get(A, D).grievances, 9);
}

#[test]
fn declaration_charges_the_victim_between_earlier_and_later_friends() {
    for (credit, later) in [(0, 9), (149, 9), (150, 37), (151, 37)] {
        let (mut sim, _) = scenario(&[MAJOR; 4], |w| {
            four(w);
            w.set_met(A, C);
            w.set_met(A, D);
            agreement(w, B, C, None);
            agreement(w, C, D, None);
            w.add_grievances(C, A, credit);
        });
        wars(&mut sim, C);
        let d = sim.state().diplomacy();
        assert_eq!(
            d.grievance_history()
                .iter()
                .map(|e| (e.target, e.amount))
                .collect::<Vec<_>>(),
            [(B, 37), (C, 150), (D, later)]
        );
    }
}
