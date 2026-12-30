use c6_core::PlayerId;
use c6_rules::{Difficulty, Leader, modifier::opinion::Opinion};
use c6_sim::state::{
    GameState,
    diplomacy::{DiplomaticMission, FirstMeeting, FirstMeetingStage, Representation},
};
use c6_sim::{Command, DiplomacyOrder, Simulator};
use c6_view::{OpinionModifier, PlayerView};

const A: PlayerId = PlayerId::new(0);
const B: PlayerId = PlayerId::new(1);

fn duel() -> GameState {
    Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot()
}
fn view(sim: &Simulator, actor: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, actor).unwrap()
}

#[test]
fn access_reveals_reasons_but_only_the_host_values_a_mission() {
    let mut s = duel();
    let sim = Simulator::from_snapshot(s.clone());
    assert_eq!(view(&sim, A).opinion_of_me(B), None);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, B);
    w.set_met(A, PlayerId::new(2));
    w.set_open_borders(A, B, true);
    w.set_representation(
        A,
        B,
        Representation::Proposed(DiplomaticMission::Delegation),
    );
    let sim = Simulator::from_snapshot(s.clone());
    assert_eq!(view(&sim, A).opinion_of_me(A), None);
    assert_eq!(view(&sim, A).opinion_of_me(PlayerId::new(2)), None);
    assert_eq!(
        view(&sim, A).opinion_of_me(B),
        Some(vec![OpinionModifier {
            reason: None,
            value: 3
        }])
    );
    for (mission, reason, value) in [
        (DiplomaticMission::Delegation, Opinion::Delegation, 3),
        (DiplomaticMission::Embassy, Opinion::Embassy, 5),
    ] {
        s.world_mut(&mut context)
            .set_representation(A, B, Representation::Present(mission));
        let sim = Simulator::from_snapshot(s.clone()).with_runtime_verification(true);
        assert_eq!(
            view(&sim, A).opinion_of_me(B),
            Some(vec![
                OpinionModifier {
                    reason: Some(Opinion::OpenBorders),
                    value: 3
                },
                OpinionModifier {
                    reason: Some(reason),
                    value
                },
            ])
        );
        assert_eq!(view(&sim, B).opinion_of_me(A), Some(vec![]));
    }
    s.world_mut(&mut context).set_war(A, B, true);
    let sim = Simulator::from_snapshot(s);
    assert_eq!(view(&sim, A).opinion_of_me(B), Some(vec![]));
}

#[test]
fn first_meeting_owns_the_pair_until_closed() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, B);
    for id in [A, B] {
        w.player_mut(id).unwrap().gold = 5000;
    }
    w.player_mut(A)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Prince));
    w.set_first_meeting(FirstMeeting {
        human: A,
        computer: B,
        stage: FirstMeetingStage::NeutralGround,
        hospitality: None,
    });
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    for (actor, other) in [(A, B), (B, A)] {
        let v = view(&sim, actor);
        assert!(!v.can_offer_friendship(other));
        assert!(!v.can_demand(other));
        assert!(!v.can_denounce(other));
        assert_eq!(v.available_mission(other), None);
    }
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::AnswerFirstMeeting {
            sender: B,
            stage: FirstMeetingStage::NeutralGround,
            positive: false,
        }),
    )
    .unwrap();
    let v = view(&sim, A);
    assert!(v.can_offer_friendship(B));
    assert!(v.can_demand(B));
    assert!(v.can_denounce(B));
    assert_eq!(v.available_mission(B), Some(DiplomaticMission::Delegation));
}

#[test]
fn border_breach_is_private_until_reported_and_reasons_follow_access() {
    use c6_sim::state::diplomacy::{OpinionScore, Promise, PromiseKind::Troops, PromiseStatus};
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    for reported in [false, true] {
        let mut w = s.world_mut(&mut context);
        w.set_met(A, B);
        w.set_promise(
            B,
            A,
            Troops,
            PromiseStatus {
                promise: Some(Promise {
                    turn: 0,
                    accepted: true,
                    broken: true,
                    reported,
                    repeat_pending: false,
                    expired: false,
                }),
                ..Default::default()
            },
        );
        w.set_opinion(
            B,
            A,
            Opinion::NearBorder,
            OpinionScore {
                value: -2,
                active: true,
                recovery_turns: 0,
            },
        );
        if reported {
            w.set_representation(A, B, Representation::Present(DiplomaticMission::Delegation));
        }
        let sim = Simulator::from_snapshot(s.clone());
        let recipient = view(&sim, A);
        let issuer = view(&sim, B);
        assert_eq!(
            recipient.promise_made_to(B, Troops).unwrap().broken,
            reported
        );
        assert_eq!(
            issuer
                .promise_status(A, Troops)
                .unwrap()
                .promise
                .unwrap()
                .broken,
            reported
        );
        assert_eq!(issuer.promise_made_to(A, Troops), None);
        assert!(
            recipient
                .opinion_of_me(B)
                .unwrap()
                .contains(&OpinionModifier {
                    value: -2,
                    reason: reported.then_some(Opinion::NearBorder)
                })
        );
    }
}

#[test]
fn historical_district_reasons_are_public_while_turtler_stays_hidden() {
    use Opinion::*;
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, B);
    w.player_mut(B).unwrap().civic_agenda = Some(c6_rules::RandomAgenda::Turtler);
    for (kind, value) in [(DistrictSpread, 15), (TurtlerPeaceful, 4)] {
        w.set_opinion(
            B,
            A,
            kind,
            c6_sim::state::diplomacy::OpinionScore {
                active: true,
                value,
                recovery_turns: 0,
            },
        );
    }
    let sim = Simulator::from_snapshot(s);
    assert_eq!(
        view(&sim, A).opinion_of_me(B),
        Some(vec![
            OpinionModifier {
                reason: Some(DistrictSpread),
                value: 15
            },
            OpinionModifier {
                reason: None,
                value: 4
            },
        ])
    );
}

#[test]
fn maat_is_public_even_without_access_to_random_agendas() {
    use Opinion::*;
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(A, B);
    w.player_mut(B).unwrap().leader = Some(c6_rules::Leader::Ramses);
    w.player_mut(B).unwrap().opening_agenda = Some(c6_rules::RandomAgenda::StandingArmy);
    for (kind, value) in [(Maat, 10), (LowStandingArmy, -6)] {
        w.set_opinion(
            B,
            A,
            kind,
            c6_sim::state::diplomacy::OpinionScore {
                active: true,
                value,
                recovery_turns: 0,
            },
        );
    }
    let sim = Simulator::from_snapshot(s);
    let scores = view(&sim, A).opinion_of_me(B).unwrap();
    assert!(scores.contains(&OpinionModifier {
        reason: Some(Maat),
        value: 10
    }));
    assert!(scores.contains(&OpinionModifier {
        reason: None,
        value: -6
    }));
}
