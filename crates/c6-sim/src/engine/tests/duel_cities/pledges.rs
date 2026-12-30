use super::*;
use crate::state::diplomacy::{FirstMeeting, FirstMeetingStage, PromiseKind::Troops, WarCause};
use crate::{Command, DiplomacyOrder, GameEvent, progression};
use c6_core::{GovernmentKind, UnitKind};
use c6_rules::{
    Difficulty,
    modifier::opinion::Opinion::{self, *},
};
use diplomacy::{borders, opinion, statements};

fn reload(w: &WorldMut<'_>) -> GameState {
    let copy: GameState = serde_json::from_slice(&serde_json::to_vec(w.state()).unwrap()).unwrap();
    assert_eq!(w.state(), &copy);
    copy
}
fn reported(w: &mut WorldMut<'_>, n: usize) -> Vec<c6_core::UnitId> {
    let center = w
        .state()
        .cities()
        .get(capital(w.state(), CHINA))
        .unwrap()
        .plot;
    let board = w.state().board();
    let plots: Vec<_> = board
        .geometry()
        .neighborhood(center, 3)
        .filter(|&plot| board.geometry().distance(center, plot) == 3 && board.owner(plot).is_none())
        .take(n)
        .collect();
    assert_eq!(n, plots.len());
    let ids: Vec<_> = plots
        .into_iter()
        .enumerate()
        .map(|(k, p)| {
            spawn_unit(
                w,
                ROME,
                if k == 0 {
                    UnitKind::BatteringRam
                } else {
                    UnitKind::Warrior
                },
                p,
                None,
            )
        })
        .collect();
    w.observe_armies(CHINA, &ids, true);
    ids
}
fn setup() -> GameState {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_met(ROME, CHINA);
    w.set_turn(10);
    w.player_mut(ROME)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Prince));
    state
}
fn start(w: &mut WorldMut<'_>, turn: u32) -> Vec<GameEvent> {
    w.set_turn(turn);
    let mut events = vec![];
    borders::start(w, ROME);
    events.extend(w.runtime_mut().take_events());
    events
}
fn tick(w: &mut WorldMut<'_>) -> Vec<GameEvent> {
    let mut events = vec![];
    statements::settle(w, CHINA);
    events.extend(w.runtime_mut().take_events());
    events
}
fn score(w: &WorldMut<'_>, kind: Opinion) -> i32 {
    w.state().diplomacy().opinion(CHINA, ROME, kind).value
}
fn request(w: &mut WorldMut<'_>) {
    reported(w, 3);
    assert_eq!(
        start(w, 10),
        [GameEvent::PromiseRequested {
            requester: CHINA,
            target: ROME,
            kind: Troops
        }]
    );
    assert!(!statements::can_request_kind(
        w.state(),
        CHINA,
        ROME,
        Troops
    ));
    assert!(statements::can_answer_kind(w.state(), ROME, CHINA, Troops));
    assert!(!statements::can_denounce(w.state(), ROME, CHINA));
    assert_eq!(score(w, NearBorder), -2);
}
fn answer(w: &mut WorldMut<'_>, accept: bool) {
    statements::answer(Troops, w, ROME, CHINA, accept);
    for (a, b) in [(ROME, CHINA), (CHINA, ROME)] {
        assert_eq!(w.state().players().get(a).unwrap().diplomatic_favor, 0);
        assert_eq!(w.state().diplomacy().get(a, b).grievances, 0);
    }
}

#[test]
fn observed_support_counts_civilians_do_not_and_hidden_movement_uses_last_plot() {
    let mut state = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let ids = reported(&mut w, 6);
    let plot = w.state().units().get(ids[0]).unwrap().plot;
    let civilian = spawn_unit(&mut w, ROME, UnitKind::Builder, plot, None);
    w.observe_armies(CHINA, &[civilian], false);
    let city = capital(w.state(), ROME);
    for &id in &ids[..4] {
        let plot = w.state().units().get(id).unwrap().plot;
        w.claim_plot_for_city(city, plot);
    }
    w.remove_unit(ids[0]);
    for _ in 0..2 {
        w.observe_armies(CHINA, &[], true);
    }
    let mut copy = reload(&w);
    let mut w = copy.world_mut(&mut context);
    assert_eq!(start(&mut w, 12).len(), 1);
    w.observe_armies(CHINA, &[], true);
    w.observe_armies(CHINA, &[ids[4], ids[5], civilian], false);
    assert!(start(&mut w, 13).is_empty());
    assert!(
        !w.state()
            .diplomacy()
            .opinion(CHINA, ROME, NearBorder)
            .active
    );
    for _ in 0..10 {
        tick(&mut w);
    }
    assert_eq!(score(&w, NearBorder), -1);
}

#[test]
fn five_turn_allowance_delayed_breach_no_grievances_or_retribution() {
    let mut state = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    request(&mut w);
    let mut sim = Simulator::from_snapshot(reload(&w)).with_runtime_verification(true);
    let cmd = Command::Diplomacy(DiplomacyOrder::AnswerPromise {
        requester: CHINA,
        kind: Troops,
        accept: true,
    });
    sim.execute(ROME, cmd.clone()).unwrap();
    assert!(sim.execute(ROME, cmd).is_err());
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    start(&mut w, 15);
    assert!(tick(&mut w).is_empty());
    start(&mut w, 16);
    let mut state = reload(&w);
    let mut w = state.world_mut(&mut context);
    assert_eq!(
        tick(&mut w),
        [GameEvent::PromiseBroken {
            requester: CHINA,
            target: ROME,
            kind: Troops
        }]
    );
    assert_eq!(score(&w, BrokenPledge), -6);
    assert_eq!(
        w.state()
            .diplomacy()
            .get(CHINA, ROME)
            .history
            .broken_promise_on,
        None
    );
    for t in 17..=30 {
        assert!(start(&mut w, t).is_empty());
        assert!(tick(&mut w).is_empty());
    }
    assert_eq!(score(&w, BrokenPledge), -5);
    assert_eq!(w.state().diplomacy().get(ROME, CHINA).grievances, 0);
}

#[test]
fn withdrawal_and_ignore_use_distinct_opinions_and_expire_on_owner_turn() {
    for accepted in [false, true] {
        let mut state = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        request(&mut w);
        answer(&mut w, accepted);
        assert_eq!(score(&w, NoPledge), 0);
        for _ in 0..3 {
            w.observe_armies(CHINA, &[], true);
        }
        start(&mut w, 11);
        tick(&mut w);
        assert_eq!(score(&w, NoPledge), if accepted { 0 } else { -3 });
        w.set_turn(39);
        assert!(tick(&mut w).is_empty());
        w.set_turn(40);
        assert_eq!(
            tick(&mut w).contains(&GameEvent::PromiseKept {
                requester: CHINA,
                target: ROME,
                kind: Troops
            }),
            accepted
        );
        assert_eq!(score(&w, KeptPledge), if accepted { 4 } else { 0 });
        assert!(
            w.state()
                .diplomacy()
                .promise(CHINA, ROME, Troops)
                .promise
                .unwrap()
                .expired
        );
        w.begin_war(ROME, CHINA, WarCause::Surprise);
        assert!(tick(&mut w).is_empty());
    }
}

#[test]
fn war_breaks_only_the_declarers_pledge_even_on_the_day_it_was_made() {
    for (a, b) in [(ROME, CHINA), (CHINA, ROME)] {
        let mut state = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        request(&mut w);
        answer(&mut w, true);
        w.begin_war(a, b, WarCause::Surprise);
        assert_eq!(tick(&mut w).len(), usize::from(a == ROME));
        assert!(
            !w.state()
                .diplomacy()
                .opinion(CHINA, ROME, NearBorder)
                .active
        );
    }
}

#[test]
fn busy_pair_drops_message_and_still_throttles_for_twenty_turns() {
    for t in [30, 31] {
        let mut state = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let ids = reported(&mut w, 3);
        w.set_first_meeting(FirstMeeting {
            human: ROME,
            computer: CHINA,
            stage: FirstMeetingStage::NeutralGround,
            hospitality: None,
        });
        assert!(start(&mut w, 10).is_empty());
        w.close_first_meetings(|_| true);
        assert!(start(&mut w, 11).is_empty());
        for _ in 0..3 {
            w.observe_armies(CHINA, &[], true);
        }
        start(&mut w, 12);
        for _ in 0..10 {
            tick(&mut w);
        }
        w.observe_armies(CHINA, &ids, true);
        assert_eq!(start(&mut w, t).len(), usize::from(t == 31));
        w.close_diplomatic_sessions(ROME);
        assert!(!statements::can_answer_kind(w.state(), ROME, CHINA, Troops));
    }
}

#[test]
fn human_observer_and_recent_liberator_do_not_send_warnings() {
    for human in [true, false] {
        let mut state = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        reported(&mut w, 3);
        if human {
            w.player_mut(CHINA)
                .unwrap()
                .set_human_difficulty(Some(Difficulty::Prince));
        } else {
            opinion::incident(&mut w, CHINA, ROME, LiberatedCity);
        }
        assert!(start(&mut w, 11).is_empty());
        assert!(start(&mut w, 21).is_empty());
        assert_eq!(score(&w, NearBorder), if human { -2 } else { 0 });
    }
}

#[test]
fn government_requirement_changes_on_contact_and_enactment_for_both_sides() {
    let r = stock_rules();
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(CHINA)
        .unwrap()
        .set_government(GovernmentKind::Communism);
    w.player_mut(ROME)
        .unwrap()
        .set_government(GovernmentKind::Oligarchy);
    progression::boosts::met(&mut w, ROME, CHINA);
    assert_eq!(score(&w, DifferentGovernment), -20);
    progression::government::adopt(&mut w, ROME, GovernmentKind::Communism);
    assert_eq!(score(&w, SameGovernment), 20);
    assert_eq!(score(&w, DifferentGovernment), 0);
    let future = r.governments.iter().find(|g| g.tier == 4).unwrap().kind;
    w.set_turn(50);
    progression::government::adopt(&mut w, CHINA, future);
    let copy = reload(&w);
    for (a, b) in [(ROME, CHINA), (CHINA, ROME)] {
        assert_eq!(
            copy.diplomacy().opinion(a, b, DifferentGovernment).value,
            -40
        );
        assert_eq!(copy.diplomacy().opinion(a, b, SameGovernment).value, 0);
    }
}

#[test]
fn ally_check_tracks_the_subject_activation_while_war_ends_the_modifier_immediately() {
    use crate::state::diplomacy::{Deal, Terms};
    let mut s = setup();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    reported(&mut w, 3);
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        active: true,
        expires: 12,
        terms: Terms {
            alliance: Some(c6_rules::Alliance::Economic),
            ..Default::default()
        },
    });
    assert!(start(&mut w, 10).is_empty());
    assert_eq!(score(&w, NearBorder), 0);
    w.remove_deal(0);
    let mut events = Vec::new();
    borders::treaties(&mut w);
    events.extend(w.runtime_mut().take_events());
    assert!(events.is_empty());
    assert_eq!(start(&mut w, 13).len(), 1);
    w.begin_war(ROME, CHINA, WarCause::Surprise);
    assert!(
        !w.state()
            .diplomacy()
            .opinion(CHINA, ROME, NearBorder)
            .active
    );
    assert!(!statements::can_answer_kind(w.state(), ROME, CHINA, Troops));
}

#[test]
fn different_governments_do_not_reapply_until_the_equality_requirement_changes() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.player_mut(CHINA)
        .unwrap()
        .set_government(GovernmentKind::Autocracy);
    w.player_mut(ROME)
        .unwrap()
        .set_government(GovernmentKind::Oligarchy);
    progression::boosts::met(&mut w, CHINA, ROME);
    progression::government::adopt(&mut w, ROME, GovernmentKind::Communism);
    assert_eq!(score(&w, DifferentGovernment), 0);
    progression::government::adopt(&mut w, CHINA, GovernmentKind::Communism);
    assert_eq!(score(&w, SameGovernment), 20);
    w.set_turn(64);
    progression::government::adopt(&mut w, CHINA, GovernmentKind::Autocracy);
    let ends = w
        .state()
        .players()
        .get(CHINA)
        .unwrap()
        .anarchy
        .as_ref()
        .unwrap()
        .ends;
    assert_eq!(score(&w, SameGovernment), 20);
    w.set_turn(ends);
    assert!(progression::government::restore(&mut w, CHINA));
    assert_eq!(score(&w, SameGovernment), 0);
    assert_eq!(score(&w, DifferentGovernment), -20);
}

#[test]
fn border_signal_follows_first_contact_and_respects_an_open_offer() {
    use crate::state::diplomacy::{DiplomaticMission::Delegation, Representation};
    for meeting in [true, false] {
        let mut state = duel();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.player_mut(ROME)
            .unwrap()
            .set_human_difficulty(Some(Difficulty::Prince));
        reported(&mut w, 3);
        if meeting {
            assert!(start(&mut w, 10).is_empty());
            let at = w
                .state()
                .cities()
                .get(capital(w.state(), CHINA))
                .unwrap()
                .plot;
            diplomacy::meetings::contact(&mut w, ROME, CHINA, at);
            assert!(diplomacy::meetings::pending(w.state(), ROME).is_some());
        } else {
            w.set_met(ROME, CHINA);
            w.set_representation(ROME, CHINA, Representation::Proposed(Delegation));
            assert!(start(&mut w, 10).is_empty());
        }
        let mut events = vec![];
        borders::treaties(&mut w);
        events.extend(w.runtime_mut().take_events());
        assert_eq!(
            w.state().diplomacy().requirements(CHINA, ROME).warned_on,
            10
        );
        assert!(events.is_empty());
        assert!(diplomacy::sessions::busy(w.state(), CHINA, ROME));
        w.close_diplomatic_sessions(ROME);
        borders::treaties(&mut w);
        events.extend(w.runtime_mut().take_events());
        assert!(events.is_empty());
        assert!(!diplomacy::sessions::busy(w.state(), CHINA, ROME));
    }
}

#[test]
fn forced_war_does_not_break_an_accepted_border_pledge() {
    for cause in [WarCause::Emergency, WarCause::DefensivePact] {
        let mut state = setup();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        request(&mut w);
        answer(&mut w, true);
        w.begin_war(ROME, CHINA, cause);
        let mut state = reload(&w);
        let mut w = state.world_mut(&mut context);
        assert!(tick(&mut w).is_empty());
        assert_eq!(score(&w, BrokenPledge), 0);
        w.set_turn(40);
        assert!(tick(&mut w).contains(&GameEvent::PromiseKept {
            requester: CHINA,
            target: ROME,
            kind: Troops
        }));
        assert_eq!(score(&w, KeptPledge), 4);
    }
}
