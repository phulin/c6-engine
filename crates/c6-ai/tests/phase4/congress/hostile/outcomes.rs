//! Synthetic coalitions exercise the paths gated out of the two-major game.
use super::*;
use c6_core::ReligionId;
use c6_core::{BeliefId, UnitKind};
use c6_sim::state::{
    MomentKey, VictoryKind,
    congress::{Emergency as Incident, Entrant},
    diplomacy::{Promise, PromiseKind, PromiseStatus},
};

fn incident(kind: Kind, objective: Option<PlotId>) -> Incident {
    Incident {
        key: key(kind),
        stage: Stage::Active,
        objective,
        victim: Some(B),
        progress: 0,
        forced_failure: false,
        success: false,
        start: 1,
        end: 32,
        entrants: [B, C].map(|player| Entrant { player, score: 0 }).to_vec(),
    }
}

fn faith(w: &mut WorldMut<'_>, founder: PlayerId, x: u32) -> (CityId, ReligionId) {
    let holy_city = found(w, founder, x);
    let id = w.insert_religion(c6_sim::state::Religion {
        id: ReligionId::NONE,
        founder,
        holy_city,
        founder_belief: BeliefId::Tithe,
        follower_belief: BeliefId::WorkEthic,
        worship: None,
        enhancer: None,
    });
    (holy_city, id)
}

fn replay(sim: &mut Simulator, actor: PlayerId, order: Command) {
    let mut restored = branch(sim, actor, |_| {});
    let saved = bincode::serialize(&order).unwrap();
    let report = sim.execute(actor, order).unwrap();
    assert_eq!(
        restored
            .execute(actor, bincode::deserialize(&saved).unwrap())
            .unwrap(),
        report
    );
    assert_eq!(restored.state(), sim.state());
}

#[test]
fn successive_member_removals_trigger_nested_incidents_and_break_only_the_responsible_promise() {
    let (mut sim, (a, b, c, holy)) = scenario(&[MAJOR, MAJOR, MAJOR, PlayerKind::Barbarian], |w| {
        let (_, a) = faith(w, A, 10);
        let (holy, b) = faith(w, B, 5);
        let (_, c) = faith(w, C, 17);
        setup(w);
        w.set_met(B, C);
        w.set_turn(31);
        w.set_active_player(D);
        // B(400) remains ahead on the unattributed +250. Removing B
        // first leads to C(350), then removing C leads to A(250).
        w.edit_city(holy, |city| {
            city.add_religion_pressure(b, 200);
            city.add_religion_pressure(c, 350);
        });
        for victim in [B, C] {
            w.set_promise(
                victim,
                A,
                PromiseKind::Conversion,
                PromiseStatus {
                    promise: Some(Promise {
                        turn: 29,
                        accepted: true,
                        broken: false,
                        reported: false,
                        repeat_pending: false,
                        expired: false,
                    }),
                    ..Default::default()
                },
            );
        }
        w.edit_congress(|congress| {
            congress
                .emergencies
                .push(incident(Kind::Religious, Some(plot(5))))
        });
        (a, b, c, holy)
    });
    replay(&mut sim, D, Command::EndTurn);
    let s = sim.state();
    let city = s.cities().get(holy).unwrap();
    assert_eq!(
        [a, b, c].map(|f| city.pressure_q8(f)),
        [250, 150, 100].map(|n| n * 256)
    );
    assert_eq!(city.majority_religion(), Some(a));
    assert_eq!(
        s.victory().map(|v| (v.kind, v.winner)),
        Some((VictoryKind::Religion, A))
    );
    let nested = s
        .congress()
        .emergency(EmergencyKey {
            kind: Kind::Religious,
            target: C,
        })
        .unwrap();
    assert_eq!(
        (nested.stage, nested.victim, nested.start),
        (Stage::Proposed, Some(B), 32)
    );
    assert_eq!(
        nested.entrants.iter().map(|p| p.player).collect::<Vec<_>>(),
        [A, B]
    );
    assert_eq!(s.diplomacy().get(A, B).grievances, 150);
    assert_eq!(s.diplomacy().get(B, A).history.converted_on, Some(32));
    // C's own holy city changed majority on the gain alone.
    assert_eq!(s.diplomacy().get(A, C).grievances, 0);
    assert_eq!(s.diplomacy().get(C, A).history.converted_on, None);
    assert_eq!(s.congress().emergency_rewards.len(), 1);
}

#[test]
fn recycled_slots_order_sources_and_destinations_before_history_dispatch() {
    for sources in [true, false] {
        let (sim, (b, c)) = scenario(&[MAJOR; 4], |w| {
            setup(w);
            faith(w, A, 11);
            let (left, b) = faith(w, B, if sources { 0 } else { 4 });
            let (right, c) = faith(w, C, if sources { 23 } else { 18 });
            if sources {
                let early = found(w, A, 4);
                found(w, A, 19);
                w.transfer_city(early, C);
                w.transfer_city(early, A);
            } else {
                // Both holy cities now belong to one roster, where the
                // old slot precedes the more recently appended city.
                found(w, B, 0);
                found(w, C, 23);
                w.transfer_city(right, B);
                w.transfer_city(left, C);
                w.transfer_city(left, B);
            }
            spawn(w, D, UnitKind::Settler, 21);
            w.edit_congress(|congress| {
                congress.emergencies.push(incident(
                    Kind::Religious,
                    Some(if sources { plot(0) } else { plot(4) }),
                ))
            });
            (b, c)
        });
        let sim = step(&sim, 32);
        let converted = sim
            .state()
            .history()
            .iter()
            .filter_map(|&(owner, m)| match m {
                MomentKey::HolyCityConversion(f) if owner == A => Some(f),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(converted, [b, c]);
    }
}

#[test]
fn new_target_settlement_reuses_each_expired_reward_only_for_the_new_source() {
    let (sim, (faith_a, old, far)) = scenario(&[MAJOR; 4], |w| {
        setup(w);
        let (old, a) = faith(w, A, 2);
        faith(w, B, 8);
        let (far, _) = faith(w, C, 17);
        spawn(w, D, UnitKind::Settler, 22);
        w.edit_congress(|congress| {
            congress
                .emergencies
                .push(incident(Kind::Religious, Some(plot(8))))
        });
        (a, old, far)
    });
    let sim = step(&step(&sim, 32), 42);
    assert!(sim.state().congress().emergencies.is_empty());
    let before = sim.state().cities().get(old).unwrap().pressure_q8(faith_a);
    // Normal passive pressure has already crossed via B's city.
    let passive = sim.state().cities().get(far).unwrap().pressure_q8(faith_a);
    assert_eq!(passive, 2 * 256);
    let mut sim = branch(&sim, A, |w| {
        spawn(w, A, UnitKind::Settler, 12);
        refresh(w);
    });
    let settler = *sim.state().players().get(A).unwrap().units.last().unwrap();
    replay(
        &mut sim,
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler,
            name: "Ostia".into(),
        }),
    );
    let s = sim.state();
    assert_eq!(s.cities().get(old).unwrap().pressure_q8(faith_a), before);
    assert_eq!(
        s.cities().get(far).unwrap().pressure_q8(faith_a),
        passive + 250 * 256
    );
    assert_eq!(
        s.city_at_plot(plot(12)).unwrap().1.pressure_q8(faith_a),
        250 * 256
    );
    assert_eq!(s.congress().emergency_rewards.len(), 1);
}

fn refresh(w: &mut WorldMut<'_>) {
    c6_sim::visibility::refresh_all(w);
}

#[test]
fn liberation_latches_before_reoccupation_and_pays_only_the_scoring_member() {
    let (mut sim, (city, attacker)) = scenario(
        &[
            MAJOR,
            MAJOR,
            MAJOR,
            PlayerKind::CityState,
            PlayerKind::Barbarian,
        ],
        |w| {
            found(w, A, 2);
            found(w, B, 13);
            found(w, C, 19);
            let city = found(w, D, 8);
            setup(w);
            w.transfer_city(city, A);
            w.mark_defeated(D);
            w.set_war(A, B, true);
            w.set_active_player(B);
            w.edit_city(city, |c| c.hp = 1);
            w.edit_congress(|congress| {
                congress
                    .emergencies
                    .push(incident(Kind::CityState, Some(plot(8))))
            });
            (city, spawn(w, B, UnitKind::Warrior, 7))
        },
    );
    replay(
        &mut sim,
        B,
        Command::Combat(CombatOrder::Attack {
            attacker,
            plot: plot(8),
            mode: AttackMode::Melee,
        }),
    );
    let k = key(Kind::CityState);
    assert!(!sim.state().congress().emergency(k).unwrap().success);
    replay(
        &mut sim,
        B,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Liberate,
        }),
    );
    assert!(sim.state().congress().emergency(k).unwrap().success);
    assert_eq!(sim.state().cities().get(city).unwrap().owner, D);
    let last = PlayerId::new(4);
    let mut sim = branch(&sim, last, |w| {
        w.transfer_city(city, A);
        w.mark_defeated(D);
        refresh(w);
    });
    replay(&mut sim, last, Command::EndTurn);
    let g = sim.state().congress();
    assert!(g.emergency(k).unwrap().success);
    assert_eq!(g.emergency_envoy_gold(B), 1);
    assert_eq!(g.emergency_envoy_gold(C), 0);
}

#[test]
fn overlapping_nuclear_and_betrayal_bonuses_share_sight_through_the_first_result() {
    let sim = active(&betrayal(320), Kind::Betrayal);
    let sim = branch(&sim, D, |w| {
        let mut nuclear = incident(Kind::Nuclear, None);
        nuclear.stage = Stage::Approved;
        nuclear.start = 32;
        nuclear.end = 93;
        w.edit_congress(|congress| congress.emergencies.push(nuclear));
        w.set_open_borders(B, C, true);
    });
    let sim = step(&sim, 33);
    let g = sim.state().congress();
    assert_eq!(g.emergency_loyalty(plot(2)), 40);
    assert_eq!(g.emergency_movement(B, Some(A)), 2);
    assert_eq!(g.emergency_strength(A, C, true), -5);
    let sim = step(&sim, 92);
    assert!(sim.state().diplomacy().get(B, C).shared_emergency);
    assert_eq!(sim.state().congress().emergency_strength(A, C, true), -2);
    let sim = step(&sim, 93);
    let s = sim.state();
    assert!(!s.diplomacy().get(B, C).shared_emergency);
    assert!(s.diplomacy().has_open_borders(B, C));
    assert!(!s.diplomacy().has_open_borders(C, B));
    assert_eq!(s.congress().nuclear_pressure(B), -1);
    assert_eq!(s.congress().nuclear_pressure(C), -1);
    assert_eq!(s.congress().nuclear_pressure(A), 0);
    assert_eq!(s.congress().emergency_rewards.len(), 2);
}

#[test]
fn a_pending_or_locked_discussion_suppresses_the_counter_emergency() {
    for stage in [Stage::Proposed, Stage::Completed, Stage::Rejected] {
        let (mut sim, unit) = scenario(&[MAJOR; 4], |w| {
            found(w, A, 2);
            let city = found(w, B, 8);
            found(w, B, 13);
            found(w, C, 19);
            spawn(w, D, UnitKind::Settler, 23);
            setup(w);
            w.set_war(A, B, true);
            w.edit_player(A, |player| player.diplomatic_victory_points = 2);
            w.edit_city(city, |c| c.hp = 1);
            let mut e = incident(Kind::Religious, Some(plot(13)));
            e.key.target = B;
            e.entrants[0].player = A;
            e.stage = stage;
            e.end = if stage == Stage::Proposed { 0 } else { 29 };
            w.edit_congress(|congress| congress.emergencies.push(e));
            spawn(w, A, UnitKind::Warrior, 7)
        });
        attack(&mut sim, unit, 8);
        assert!(
            sim.state()
                .congress()
                .emergency(key(Kind::Military))
                .is_none()
        );
    }
}

#[test]
fn the_religious_goal_uses_half_the_adjusted_duration_plus_one() {
    use c6_rules::GameSpeed::*;
    for (speed, goal, duration) in [
        (Online, 11, 20),
        (Quick, 13, 25),
        (Standard, 16, 30),
        (Epic, 21, 40),
        (Marathon, 31, 60),
    ] {
        let (sim, ()) = scenario_at_speed(&[MAJOR; 4], speed, |w| {
            faith(w, A, 2);
            faith(w, B, 9);
            faith(w, C, 15);
            spawn(w, D, UnitKind::Settler, 22);
            setup(w);
            let mut e = incident(Kind::Religious, Some(plot(9)));
            e.start = 30;
            e.end = 31 + duration;
            e.progress = goal - 1;
            w.edit_congress(|congress| congress.emergencies.push(e));
        });
        let sim = step(&sim, 30 + duration);
        let e = sim
            .state()
            .congress()
            .emergency(key(Kind::Religious))
            .unwrap();
        assert_eq!((e.stage, e.progress), (Stage::Active, goal));
        assert!(
            step(&sim, 31 + duration)
                .state()
                .congress()
                .emergency(key(Kind::Religious))
                .unwrap()
                .success
        );
    }
}

#[test]
fn only_an_already_processed_lockout_releases_a_nested_holy_city_incident() {
    let other = EmergencyKey {
        kind: Kind::Religious,
        target: C,
    };
    for expired_first in [true, false] {
        let (sim, ()) = scenario(&[MAJOR; 4], |w| {
            setup(w);
            w.set_met(B, C);
            faith(w, A, 10);
            let (holy, b) = faith(w, B, 4);
            let (_, c) = faith(w, C, 17);
            spawn(w, D, UnitKind::Settler, 22);
            w.edit_city(holy, |city| {
                city.add_religion_pressure(b, 200);
                city.add_religion_pressure(c, 350);
            });
            let current = incident(Kind::Religious, Some(plot(4)));
            let mut old = incident(Kind::Religious, Some(plot(4)));
            old.key = other;
            old.stage = Stage::Rejected;
            old.entrants[1].player = A;
            old.start = 22;
            old.end = 22;
            w.edit_congress(|congress| {
                congress.emergencies = if expired_first {
                    vec![old, current]
                } else {
                    vec![current, old]
                }
            });
        });
        let sim = step(&sim, 32);
        let g = sim.state().congress();
        assert_eq!(
            g.emergency(other).map(|e| (e.stage, e.start)),
            expired_first.then_some((Stage::Proposed, 32))
        );
        assert_eq!(g.emergency_rewards.len(), 1);
        assert_eq!(g.emergency_rewards[0].key, key(Kind::Religious));
    }
}

#[test]
fn simultaneous_military_timeout_and_nuclear_success_settle_opposite_rewards() {
    let (sim, ()) = scenario(&[MAJOR; 4], |w| {
        setup(w);
        found(w, A, 2);
        found(w, B, 9);
        found(w, C, 16);
        spawn(w, D, UnitKind::Settler, 22);
        w.set_war(A, B, true);
        w.set_war(A, C, true);
        w.set_emergency_access(B, C, true);
        let military = incident(Kind::Military, Some(plot(2)));
        let mut nuclear = incident(Kind::Nuclear, Some(plot(9)));
        nuclear.end = 62;
        nuclear.entrants[0].score = 5;
        w.edit_congress(|congress| congress.emergencies.extend([military, nuclear]));
    });
    let mut sim = branch(&sim, D, |w| w.set_turn(31));
    replay(&mut sim, D, Command::EndTurn);
    let s = sim.state();
    assert!(!s.diplomacy().get(B, C).shared_emergency);
    let g = s.congress();
    assert_eq!(
        g.emergency_rewards
            .iter()
            .map(|r| r.success)
            .collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(g.emergency_strike(A, B), 2);
    assert_eq!(g.emergency_strike(A, C), 2);
    assert_eq!(g.emergency_strength(A, B, true), -3);
    assert_eq!(g.emergency_strength(A, C, true), 0);
    assert_eq!(g.emergency_strength(A, B, false), 0);
    assert_eq!(g.emergency_healing(B, Some(A)), 0);
    assert_eq!(g.nuclear_pressure(B), 0);
    assert_eq!(
        [A, B, C].map(|p| s.players().get(p).unwrap().diplomatic_favor),
        [300, 200, 100]
    );
}

#[test]
fn alliance_threshold_and_empty_capital_goal_use_the_actual_target_at_activation() {
    use c6_rules::GameSpeed::Online;
    for points in [159, 160] {
        let (mut sim, ()) = scenario_at_speed(&[MAJOR; 4], Online, |w| {
            spawn(w, A, UnitKind::Settler, 2);
            found(w, B, 9);
            found(w, C, 15);
            spawn(w, D, UnitKind::Settler, 22);
            setup(w);
            w.set_alliance_points(A, B, points);
        });
        replay(
            &mut sim,
            A,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
        );
        let k = key(Kind::Betrayal);
        assert_eq!(sim.state().congress().emergency(k).is_some(), points == 160);
        if points == 160 {
            let sim = active(&sim, k.kind);
            assert_eq!(sim.state().congress().emergency(k).unwrap().objective, None);
            let sim = step(&sim, 33);
            assert!(sim.state().congress().emergency(k).unwrap().success);
        }
    }
}

#[test]
fn rejected_vote_does_not_call_another_session_for_a_fresh_incident() {
    let kind = Kind::Betrayal;
    let mut sim = branch(&betrayal(320), B, |_| {});
    replay(&mut sim, B, proposal(kind));
    let mut sim = step(&sim, 31);
    replay(&mut sim, A, ballot(kind, false));
    replay(&mut sim, B, ballot(kind, false));
    replay(&mut sim, C, ballot(kind, true));
    assert_eq!(sim.state().congress().decided_proposals, [(B, key(kind))]);
    let sim = step(&sim, 32);
    assert!(sim.state().congress().emergency(key(kind)).is_none());
    let sim = branch(&sim, D, |w| {
        let mut renewed = incident(kind, None);
        renewed.start = 47;
        renewed.stage = Stage::Proposed;
        renewed.end = 0;
        w.edit_congress(|congress| congress.emergencies.push(renewed));
    });
    let sim = step(&sim, 48);
    assert!(sim.state().congress().agenda.is_empty());
    assert_eq!(sim.state().congress().last_special_session, Some(31));
    for (actor, allowed) in [(B, false), (C, true)] {
        assert_eq!(
            c6_sim::diplomacy::congress::emergency::proposals(sim.state(), actor)
                .any(|k| k == key(kind)),
            allowed
        );
    }
    let mut sim = branch(&sim, C, |_| {});
    replay(&mut sim, C, proposal(kind));
    let sim = step(&sim, 49);
    assert_eq!(sim.state().congress().agenda, [Issue::Emergency(key(kind))]);
}

#[test]
fn religious_participation_updates_joint_opinion_without_armed_access() {
    use c6_rules::modifier::opinion::Opinion::SharedEmergency;
    let sim = branch(&betrayal(320), D, |w| {
        let mut e = incident(Kind::Religious, Some(plot(9)));
        e.stage = Stage::Approved;
        e.start = 30;
        e.end = 61;
        w.edit_congress(|congress| congress.emergencies = vec![e]);
    });
    let sim = step(&sim, 31);
    let s = sim.state();
    for (id, count) in [(A, 0), (B, 1), (C, 1), (D, 0)] {
        assert_eq!(s.players().get(id).unwrap().emergencies_joined, count);
    }
    assert!(!s.diplomacy().get(B, C).shared_emergency);
    assert!(s.is_at_war(B, C));
    assert_eq!(s.diplomacy().opinion(B, C, SharedEmergency).value, 4);
    let sim = branch(&sim, D, |w| {
        let mut aid = incident(Kind::DisasterAid, None);
        aid.stage = Stage::Approved;
        aid.start = 31;
        aid.end = 62;
        aid.entrants.truncate(1);
        w.edit_congress(|congress| congress.emergencies.push(aid));
    });
    let sim = step(&sim, 32);
    let s = sim.state();
    assert!(!s.diplomacy().opinion(B, C, SharedEmergency).active);
    assert_eq!(s.players().get(B).unwrap().emergencies_joined, 2);
    assert_eq!(s.players().get(C).unwrap().emergencies_joined, 1);
}

#[test]
fn simultaneous_proposals_rebuild_contacts_and_record_each_membership_once() {
    let k = Kind::Betrayal;
    let n = Kind::Nuclear;
    let mut sim = branch(&betrayal(320), B, |w| {
        let mut nuclear = incident(n, None);
        nuclear.stage = Stage::Proposed;
        nuclear.start = 30;
        nuclear.end = 0;
        w.edit_congress(|congress| congress.emergencies.push(nuclear));
    });
    replay(&mut sim, B, proposal(k));
    assert!(sim.execute(B, proposal(n)).is_err());
    let mut sim = branch(&sim, C, |_| {});
    replay(&mut sim, C, proposal(n));
    let sim = branch(&sim, D, |w| w.set_met(A, D));
    let mut sim = step(&sim, 31);
    assert_eq!(
        sim.state().congress().agenda,
        [Issue::Emergency(key(k)), Issue::Emergency(key(n))]
    );
    for actor in [A, B, C, D] {
        replay(&mut sim, actor, ballot(k, actor != A));
        replay(&mut sim, actor, ballot(n, actor != A && actor != D));
    }
    assert_eq!(
        sim.state().congress().emergency(key(n)).unwrap().stage,
        Stage::Rejected
    );
    let sim = step(&sim, 32);
    let s = sim.state();
    assert!(s.congress().emergency(key(n)).is_none());
    assert_eq!(s.congress().emergency(key(k)).unwrap().score(D), Some(0));
    for actor in [B, C, D] {
        assert_eq!(s.players().get(actor).unwrap().emergencies_joined, 1);
    }
}

#[test]
fn defeated_sender_leaves_the_vote_to_remaining_invitees() {
    let kind = Kind::Betrayal;
    let mut sim = branch(&betrayal(320), B, |_| {});
    replay(&mut sim, B, proposal(kind));
    let sim = branch(&sim, D, |w| {
        let city = w.state().players().get(B).unwrap().capital;
        w.remove_city(city);
        assert_eq!(lifecycle::reconcile_defeats(w), [B]);
        w.set_met(A, D);
    });
    let mut sim = step(&sim, 31);
    assert_eq!(sim.state().congress().agenda, [Issue::Emergency(key(kind))]);
    assert!(sim.state().congress().pending(B).next().is_none());
    for actor in [A, C, D] {
        replay(&mut sim, actor, ballot(kind, actor != A));
    }
    let sim = step(&sim, 32);
    let s = sim.state();
    assert_eq!(s.players().get(B).unwrap().emergencies_joined, 0);
    assert_eq!(s.congress().emergency(key(kind)).unwrap().score(B), None);
    assert!(s.diplomacy().get(C, D).shared_emergency);
    assert!(!s.diplomacy().get(B, C).shared_emergency);
}

#[test]
fn special_vote_uses_the_current_city_state_on_the_objective_plot() {
    let other = PlayerId::new(4);
    let (mut sim, ()) = scenario(
        &[
            MAJOR,
            MAJOR,
            MAJOR,
            PlayerKind::CityState,
            PlayerKind::CityState,
        ],
        |w| {
            for (actor, x) in [(A, 2), (B, 13), (C, 20), (D, 23)] {
                found(w, actor, x);
            }
            let city = found(w, other, 8);
            setup(w);
            w.transfer_city(city, A);
            w.edit_city(city, |c| c.owner_before_occupation = Some(other));
            w.mark_defeated(other);
            w.set_active_player(B);
            w.add_envoys(B, D, 1);
            w.add_envoys(C, D, 1);
            w.add_envoys(C, other, 1);
            let mut e = incident(Kind::CityState, Some(plot(8)));
            e.victim = Some(D);
            e.stage = Stage::Proposed;
            e.start = 30;
            e.end = 0;
            w.edit_congress(|congress| congress.emergencies.push(e));
        },
    );
    replay(&mut sim, B, proposal(Kind::CityState));
    let mut sim = branch(&sim, D, |_| {});
    replay(&mut sim, D, Command::EndTurn);
    let g = sim.state().congress();
    assert_eq!(g.agenda, [Issue::Emergency(key(Kind::CityState))]);
    assert_eq!(
        g.emergency(key(Kind::CityState)).unwrap().entrants,
        [Entrant {
            player: C,
            score: 0
        }]
    );
}
