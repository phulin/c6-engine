//! Drive the two seats directly. A response must leave the turn with the
//! interrupted player, including when it changes the terms or ends a war.
use super::*;
use c6_rules::Difficulty;
use c6_sim::state::diplomacy::{
    Payment,
    PromiseKind::{Conversion, Settlement, Troops},
    PromiseStatus,
    WarCause::Surprise,
};

fn setup(sender: PlayerId, humans: &[PlayerId]) -> Simulator {
    let mut s = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_active_player(sender);
    w.set_met(A, B);
    w.set_turn(11);
    for (a, b) in [(A, B), (B, A)] {
        let p = w.player_mut(a).unwrap();
        p.set_human_difficulty(humans.contains(&a).then_some(Difficulty::Prince));
        p.set_gold(10000);
        p.diplomatic_favor = 60;
        for kind in [Settlement, Conversion] {
            w.set_promise(
                a,
                b,
                kind,
                PromiseStatus {
                    incursion: Some(10),
                    ..Default::default()
                },
            );
        }
    }
    Simulator::from_snapshot(s)
}

fn execute(sim: &mut Simulator, actor: PlayerId, cmd: Command) {
    let mut replay = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    );
    let active = sim.state().active_player();
    assert_eq!(
        sim.execute(actor, cmd.clone()).unwrap(),
        replay.execute(actor, cmd).unwrap()
    );
    assert!(sim.state() == replay.state());
    assert_eq!(active, sim.state().active_player());
}

fn gift(gold: u32) -> Terms {
    Terms {
        give: Payment {
            gold,
            ..Default::default()
        },
        ..Default::default()
    }
}
fn offers(target: PlayerId) -> [Command; 3] {
    [
        Command::Diplomacy(OfferMission {
            target,
            mission: Delegation,
        }),
        Command::Diplomacy(RequestPromise {
            target,
            kind: Settlement,
        }),
        Command::Deal(Offer {
            to: target,
            terms: gift(5),
        }),
    ]
}

fn blocked(s: &Simulator, responder: PlayerId) {
    let obligation = Obligation::DiplomaticSession { responder };
    for (a, b) in [(A, B), (B, A)] {
        let v = view(s, a);
        assert_eq!(v.iter_obligations().next(), Some(obligation));
        assert!(!c6_sim::diplomacy::statements::can_denounce(
            s.state(),
            a,
            b
        ));
        assert!(!c6_sim::diplomacy::deals::can_offer_treaty(
            s.rules(),
            s.state(),
            a,
            b,
            None,
        ));
        assert!(!c6_sim::diplomacy::deals::can_demand(s.state(), a, b));
        assert_eq!(
            c6_sim::diplomacy::missions::available(s.state(), a, b),
            None
        );
        assert!(!c6_sim::diplomacy::statements::can_request(
            s.state(),
            a,
            b,
            c6_sim::state::diplomacy::PromiseKind::Conversion
        ));
        for cmd in offers(b) {
            assert!(s.validate(a, &cmd).is_err());
        }
    }
    assert_eq!(
        s.validate(s.state().active_player(), &Command::EndTurn),
        Err(CommandError::PendingObligation(obligation))
    );
}

#[test]
fn either_seat_can_reply_to_the_same_session_without_starting_a_second_one() {
    for (a, b) in [(A, B), (B, A)] {
        for humans in [&[a][..], &[b], &[a, b]] {
            let mut sim = setup(a, humans);
            let [mission, request, deal] = offers(b);
            execute(&mut sim, a, mission);
            blocked(&sim, b);
            assert!(
                sim.validate(
                    b,
                    &Command::Diplomacy(DeclareWarWithCause {
                        target: a,
                        cause: Surprise
                    })
                )
                .is_err()
            );
            execute(
                &mut sim,
                b,
                Command::Diplomacy(AnswerMission {
                    sender: a,
                    accept: true,
                }),
            );
            assert_eq!(view(&sim, b).player().gold, 12500);
            execute(&mut sim, a, request);
            blocked(&sim, b);
            assert_eq!(view(&sim, a).player().diplomatic_favor, 30);
            execute(
                &mut sim,
                b,
                Command::Diplomacy(AnswerPromise {
                    requester: a,
                    kind: Settlement,
                    accept: true,
                }),
            );
            assert_eq!(view(&sim, b).player().diplomatic_favor, 90);
            execute(&mut sim, a, deal);
            blocked(&sim, b);
            let proposal = Box::new(
                sim.state()
                    .diplomacy()
                    .deals()
                    .iter()
                    .filter(|d| {
                        d.partner(b).is_some() && !(d.active && sim.state().is_at_war(d.from, d.to))
                    })
                    .next()
                    .unwrap()
                    .clone(),
            );
            let counter = Counter {
                proposal: proposal.clone(),
                terms: gift(4),
            };
            assert!(c6_sim::diplomacy::deals::can_order(
                sim.rules(),
                sim.state(),
                b,
                counter.clone()
            ));
            execute(&mut sim, b, Command::Deal(counter));
            blocked(&sim, a);
            assert!(!c6_sim::diplomacy::deals::can_order(
                sim.rules(),
                sim.state(),
                b,
                AcceptOffer { proposal }
            ));
            execute(&mut sim, a, Command::Deal(Accept { from: b }));
            assert_eq!(view(&sim, a).player().gold, 7900);
            assert!(c6_sim::diplomacy::deals::can_offer_treaty(
                sim.rules(),
                sim.state(),
                b,
                a,
                None,
            ));
            assert!(sim.validate(a, &Command::EndTurn).is_ok());
        }
    }
}

#[test]
fn external_decisions_without_a_human_do_not_open_a_session() {
    for (a, b) in [(A, B), (B, A)] {
        let mut sim = setup(a, &[]);
        for cmd in offers(b) {
            execute(&mut sim, a, cmd);
        }
        assert!(sim.validate(a, &Command::EndTurn).is_ok());
        execute(&mut sim, b, Command::Deal(Decline { from: a }));
        execute(
            &mut sim,
            b,
            Command::Diplomacy(AnswerMission {
                sender: a,
                accept: false,
            }),
        );
        execute(
            &mut sim,
            b,
            Command::Diplomacy(AnswerPromise {
                requester: a,
                kind: Settlement,
                accept: false,
            }),
        );
        assert_eq!(view(&sim, a).player().diplomatic_favor, 60);
    }
}

#[test]
fn declaration_defeat_and_forced_round_close_unanswered_offers_without_settlement() {
    for (a, b) in [(A, B), (B, A)] {
        for offer in offers(b) {
            let mut sim = setup(a, &[b]);
            execute(&mut sim, a, offer);
            for defeated in [a, b] {
                let mut s = sim.snapshot();
                let mut context = c6_sim::SimRuntime::setup();
                let mut w = s.world_mut(&mut context);
                w.mark_defeated(defeated);
                w.revive(defeated);
                let restored = Simulator::from_snapshot(s);
                assert!(c6_sim::diplomacy::deals::can_offer_treaty(
                    restored.rules(),
                    restored.state(),
                    a,
                    b,
                    None,
                ));
                assert_eq!(
                    c6_sim::diplomacy::missions::pending(restored.state(), b, a),
                    None
                );
                assert!(!c6_sim::diplomacy::statements::can_answer(
                    restored.state(),
                    b,
                    a,
                    Settlement
                ));
                assert_eq!(
                    restored
                        .state()
                        .diplomacy()
                        .deals()
                        .iter()
                        .filter(|d| d.partner(b).is_some()
                            && !(d.active && restored.state().is_at_war(d.from, d.to)))
                        .count(),
                    0
                );
            }
            let mut war = Simulator::from_snapshot(sim.snapshot());
            execute(&mut war, a, Command::Diplomacy(DeclareWar { target: b }));
            let mut s = war.snapshot();
            s.world_mut(&mut c6_sim::SimRuntime::setup())
                .set_war(a, b, false);
            let peace = Simulator::from_snapshot(s);
            assert_eq!(
                c6_sim::diplomacy::missions::pending(peace.state(), b, a),
                None
            );
            assert!(!c6_sim::diplomacy::statements::can_answer(
                peace.state(),
                b,
                a,
                Settlement
            ));
            assert_eq!(
                peace
                    .state()
                    .diplomacy()
                    .deals()
                    .iter()
                    .filter(|d| d.partner(b).is_some()
                        && !(d.active && peace.state().is_at_war(d.from, d.to)))
                    .count(),
                0
            );
            let favor = view(&sim, a).player().diplomatic_favor;
            while sim.state().turn() == 11 {
                sim.execute(sim.state().active_player(), Command::ForceEndTurn)
                    .unwrap();
            }
            assert_eq!(
                c6_sim::diplomacy::missions::pending(sim.state(), b, a),
                None
            );
            assert!(!c6_sim::diplomacy::statements::can_answer(
                sim.state(),
                b,
                a,
                Settlement
            ));
            assert_eq!(
                sim.state()
                    .diplomacy()
                    .deals()
                    .iter()
                    .filter(|d| d.partner(b).is_some()
                        && !(d.active && sim.state().is_at_war(d.from, d.to)))
                    .count(),
                0
            );
            assert_eq!(view(&sim, a).player().diplomatic_favor, favor);
            assert_eq!(
                view(&sim, a)
                    .relation(b)
                    .map(|rel| sim.state().diplomacy().get(b, a).grievances - rel.grievances),
                Some(0)
            );
        }
    }
}

#[test]
fn peace_closes_before_the_border_requirement_reapplies_and_replies_obey_capture_priority() {
    for (a, b) in [(A, B), (B, A)] {
        let mut s = setup(a, &[b]).snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_war(a, b, true);
        w.set_turn(21);
        let mut req = w.state().diplomacy().requirements(a, b);
        req.near_border = true;
        w.set_requirements(a, b, req);
        let mut sim = Simulator::from_snapshot(s);
        execute(&mut sim, a, Command::Diplomacy(MakePeace { target: b }));
        blocked(&sim, b);
        let accept = Accept { from: a };
        assert!(c6_sim::diplomacy::deals::can_order(
            sim.rules(),
            sim.state(),
            b,
            accept.clone()
        ));
        execute(&mut sim, b, Command::Deal(accept));
        assert!(!sim.state().is_at_war(a, b));
        assert!(c6_sim::diplomacy::statements::can_answer(
            sim.state(),
            b,
            a,
            Troops
        ));
        blocked(&sim, b);
        let answer = Command::Diplomacy(AnswerPromise {
            requester: a,
            kind: Troops,
            accept: true,
        });
        let mut s = sim.snapshot();
        s.world_mut(&mut context)
            .set_pending_capture(Some(c6_sim::state::PendingCapture {
                city: CityId::new(0),
                previous_owner: b,
            }));
        let paused = Simulator::from_snapshot(s);
        assert!(paused.validate(b, &answer).is_err());
        execute(&mut sim, b, answer);
    }
}

#[test]
fn unfunded_acceptance_leaves_the_offer_open_for_decline_or_withdrawal() {
    for (a, b) in [(A, B), (B, A)] {
        let mut sim = setup(a, &[a]);
        execute(
            &mut sim,
            a,
            Command::Deal(Offer {
                to: b,
                terms: gift(5),
            }),
        );
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .player_mut(a)
            .unwrap()
            .set_gold(499);
        let mut sim = Simulator::from_snapshot(s);
        let accept = Accept { from: a };
        assert!(!c6_sim::diplomacy::deals::can_order(
            sim.rules(),
            sim.state(),
            b,
            accept.clone()
        ));
        let before = sim.snapshot();
        assert!(sim.execute(b, Command::Deal(accept)).is_err());
        assert!(sim.state() == &before);
        blocked(&sim, b);
        for (actor, order) in [(a, Withdraw { to: b }), (b, Decline { from: a })] {
            let mut closed = Simulator::from_snapshot(before.clone());
            execute(&mut closed, actor, Command::Deal(order));
            assert!(c6_sim::diplomacy::deals::can_offer_treaty(
                closed.rules(),
                closed.state(),
                a,
                b,
                None,
            ));
            assert_eq!(view(&closed, a).player().gold, 499);
        }
    }
}

#[test]
fn off_turn_surprise_war_is_a_response_only_to_the_live_troop_warning() {
    for (a, b) in [(A, B), (B, A)] {
        let mut sim = setup(a, &[b]);
        let declare = Command::Diplomacy(DeclareWarWithCause {
            target: a,
            cause: Surprise,
        });
        assert_eq!(
            sim.validate(b, &declare),
            Err(CommandError::NotActivePlayer)
        );
        execute(
            &mut sim,
            a,
            Command::Diplomacy(RequestPromise {
                kind: c6_sim::state::diplomacy::PromiseKind::Conversion,
                target: b,
            }),
        );
        assert!(c6_sim::diplomacy::statements::can_answer(
            sim.state(),
            b,
            a,
            c6_sim::state::diplomacy::PromiseKind::Conversion
        ));
        assert_eq!(
            sim.validate(b, &declare),
            Err(CommandError::NotActivePlayer)
        );
        execute(
            &mut sim,
            b,
            Command::Diplomacy(AnswerPromise {
                kind: c6_sim::state::diplomacy::PromiseKind::Conversion,
                requester: a,
                accept: true,
            }),
        );
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup()).set_promise(
            a,
            b,
            Troops,
            PromiseStatus {
                requested: true,
                ..Default::default()
            },
        );
        let mut sim = Simulator::from_snapshot(s);
        execute(&mut sim, b, declare);
        assert_eq!(
            view(&sim, b)
                .relation(a)
                .and_then(|_| sim.state().diplomacy().war_cause(b, a)),
            Some(Surprise)
        );
    }
}
