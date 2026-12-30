use super::*;
use crate::state::diplomacy::FirstMeetingStage::*;
use crate::{
    Command, CommandError, DiplomacyOrder, MovementOrder, Obligation,
    diplomacy::meetings::{contact, pending},
};
use c6_rules::modifier::opinion::Opinion::FriendlyMeeting;

fn center(s: &GameState, player: PlayerId) -> PlotId {
    s.cities().get(capital(s, player)).unwrap().plot
}
fn outpost(w: &mut WorldMut<'_>, owner: PlayerId, plot: PlotId) -> CityId {
    let (rules, ids) = stock_rules();
    let settler = spawn_unit(rules, w, owner, ids.settler, plot, None);
    lifecycle::apply_found_city(rules, ids, w, owner, settler, plot, String::new())
}
fn respond(
    sender: PlayerId,
    stage: crate::state::diplomacy::FirstMeetingStage,
    positive: bool,
) -> Command {
    Command::Diplomacy(DiplomacyOrder::AnswerFirstMeeting {
        sender,
        stage,
        positive,
    })
}
fn execute(sim: &mut Simulator, actor: PlayerId, command: Command) {
    let mut saved = replay(sim);
    let copy = serde_json::from_slice(&serde_json::to_vec(&command).unwrap()).unwrap();
    assert_eq!(
        sim.execute(actor, command).unwrap(),
        saved.execute(actor, copy).unwrap()
    );
    assert_eq!(sim.state, saved.state);
    sim.runtime.verify_matches_rebuild(&sim.state).unwrap();
}
fn discovered(s: &GameState, player: PlayerId, at: PlotId) -> bool {
    s.players()
        .get(player)
        .unwrap()
        .discovered
        .contains(at.index())
}
fn survey(s: &GameState, player: PlayerId, at: PlotId) {
    let p = s.players().get(player).unwrap();
    for plot in s.board().geometry().neighborhood(at, 1) {
        assert!(discovered(s, player, plot));
        assert!(!p.visible.contains(plot.index()));
    }
}

#[test]
fn moving_into_contact_prompts_only_one_human_and_does_not_stop_movement() {
    let (r, i) = stock_rules();
    for humans in [&[][..], &[ROME], &[CHINA], &[ROME, CHINA]] {
        let (mut sim, at) = field();
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        for &id in humans {
            human(&mut w, id);
        }
        let unit = spawn_unit(r, &mut w, ROME, i.scout, shift(at, -2), None);
        spawn_unit(r, &mut w, CHINA, i.warrior, shift(at, 1), None);
        assert!(!sim.state.diplomacy().has_met(ROME, CHINA));
        execute(
            &mut sim,
            ROME,
            Command::Movement(MovementOrder::MoveTo {
                unit,
                destination: at,
            }),
        );
        assert_eq!(sim.state.units().get(unit).unwrap().plot, at);
        writing(&sim.state);
        if humans.len() != 1 {
            assert!(sim.state.diplomacy().first_meetings().is_empty());
        } else {
            let actor = humans[0];
            let other = if actor == ROME { CHINA } else { ROME };
            let (sender, stage) = pending(&sim.state, actor).unwrap();
            assert_eq!(sender, other);
            assert_eq!(pending(&sim.state, other), None);
            assert_eq!(
                sim.obligations(actor)[0],
                Obligation::AnswerFirstMeeting(sender)
            );
            let before = sim.snapshot();
            for (seat, cmd) in [
                (other, respond(actor, stage, true)),
                (actor, respond(MOHENJO, stage, true)),
                (actor, respond(sender, ExchangeCapitals, true)),
            ] {
                assert!(sim.execute(seat, cmd).is_err());
                assert_eq!(sim.state, before);
            }
            if actor == ROME {
                assert_eq!(
                    sim.validate(actor, &Command::EndTurn),
                    Err(CommandError::PendingObligation(
                        Obligation::AnswerFirstMeeting(sender)
                    ))
                );
            }
            execute(&mut sim, actor, respond(sender, stage, false));
            assert!(sim.validate(actor, &respond(sender, stage, true)).is_err());
            assert_eq!(sim.state.active_player(), ROME);
            assert_eq!(pending(&sim.state, actor), None);
            contact(
                r,
                &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
                actor,
                sender,
                at,
            );
            assert!(sim.state.diplomacy().first_meetings().is_empty());
        }
    }
}

#[test]
fn territory_survey_opens_visit_before_sharing_the_hidden_city() {
    let (mut sim, at) = field();
    let beijing = center(&sim.state, CHINA);
    let far = sim
        .state
        .board()
        .geometry()
        .neighborhood(beijing, 6)
        .find(|&p| {
            sim.state.board().geometry().distance(p, beijing) == 6
                && !discovered(&sim.state, ROME, p)
        })
        .unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    human(&mut w, ROME);
    let city = capital(w.state(), CHINA);
    w.claim_plot_for_city(city, far);
    visibility::reveal_capital(stock_rules().0, &mut w, ROME, far);
    assert_eq!(pending(w.state(), ROME), Some((CHINA, NearRecipient)));
    let mut sim = replay(&sim);
    execute(&mut sim, ROME, respond(CHINA, NearRecipient, true));
    assert_eq!(pending(&sim.state, ROME), Some((CHINA, VisitRecipient)));
    assert!(!discovered(&sim.state, ROME, beijing));
    assert!(
        sim.validate(ROME, &respond(CHINA, NearRecipient, true))
            .is_err()
    );
    let mut declined = replay(&sim);
    execute(&mut declined, ROME, respond(CHINA, VisitRecipient, false));
    assert!(!discovered(&declined.state, ROME, beijing));
    assert_eq!(pending(&declined.state, ROME), None);
    execute(&mut sim, ROME, respond(CHINA, VisitRecipient, true));
    survey(&sim.state, ROME, beijing);
    assert_eq!(
        sim.state
            .diplomacy()
            .opinion(ROME, CHINA, FriendlyMeeting)
            .value,
        0
    );
    assert_eq!(
        sim.state
            .diplomacy()
            .opinion(CHINA, ROME, FriendlyMeeting)
            .value,
        0
    );
    assert!(!discovered(&sim.state, ROME, at));
}

#[test]
fn hosting_is_immediate_and_only_exit_closes_thanks() {
    let (mut sim, _) = field();
    let at = center(&sim.state, CHINA);
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    human(&mut w, CHINA);
    contact(stock_rules().0, &mut w, CHINA, ROME, at);
    execute(&mut sim, CHINA, respond(ROME, NearInitiator, true));
    survey(&sim.state, ROME, at);
    assert_eq!(pending(&sim.state, CHINA), Some((ROME, HospitalityThanks)));
    assert!(
        sim.validate(CHINA, &respond(ROME, HospitalityThanks, true))
            .is_err()
    );
    execute(&mut sim, CHINA, respond(ROME, HospitalityThanks, false));
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    let opinion = |w: &WorldMut<'_>| {
        w.state()
            .diplomacy()
            .opinion(ROME, CHINA, FriendlyMeeting)
            .value
    };
    assert_eq!(opinion(&w), 0);
    w.sample_friendly_meetings(ROME);
    assert_eq!(opinion(&w), 2);
    w.set_war(ROME, CHINA, true);
    for _ in 0..6 {
        w.recover_opinions(ROME);
    }
    // Peace at the initial value leaves recovery running. A later
    // contact cannot apply the same already-met requirement again.
    w.set_war(ROME, CHINA, false);
    for _ in 0..4 {
        w.recover_opinions(CHINA);
        w.recover_opinions(ROME);
    }
    w.sample_friendly_meetings(ROME);
    assert_eq!(opinion(&w), 1);
    w.set_war(ROME, CHINA, true);
    w.set_war(ROME, CHINA, false);
    assert_eq!(opinion(&w), 2);
    w.set_war(ROME, CHINA, true);
    for n in 1..=20 {
        w.recover_opinions(ROME);
        assert_eq!(opinion(&w), 2 - n / 10);
    }
    w.set_war(ROME, CHINA, false);
    assert_eq!(opinion(&w), 2);
}

#[test]
fn neutral_exchange_is_mutual_and_uses_each_remaining_capital() {
    let (mut sim, _) = field();
    let rome = center(&sim.state, ROME);
    let beijing = center(&sim.state, CHINA);
    let g = sim.state.board().geometry();
    let far = (0..sim.state.board().plot_count())
        .map(PlotId::from_index)
        .find(|&p| g.distance(p, rome) == 7 && g.distance(p, beijing) > 6)
        .unwrap();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    human(&mut w, ROME);
    contact(stock_rules().0, &mut w, ROME, CHINA, far);
    execute(&mut sim, ROME, respond(CHINA, NeutralGround, true));
    assert!(!discovered(&sim.state, ROME, beijing));
    assert!(!discovered(&sim.state, CHINA, rome));
    let mut lost = sim.snapshot();
    execute(&mut sim, ROME, respond(CHINA, ExchangeCapitals, true));
    for (visitor, host, plot) in [(ROME, CHINA, beijing), (CHINA, ROME, rome)] {
        survey(&sim.state, visitor, plot);
        assert!(
            sim.state
                .diplomacy()
                .get(visitor, host)
                .history
                .had_friendly_meeting
        );
    }
    let mut context = crate::SimRuntime::setup();
    let mut w = lost.world_mut(&mut context);
    w.remove_city(capital(w.state(), CHINA));
    let m = w.state().diplomacy().first_meetings()[0];
    diplomacy::meetings::answer(stock_rules().0, &mut w, m, true);
    assert!(!discovered(w.state(), ROME, beijing));
    survey(w.state(), CHINA, rome);
    assert!(
        w.state()
            .diplomacy()
            .get(ROME, CHINA)
            .history
            .had_friendly_meeting
    );
}

#[test]
fn tied_nearest_cities_favor_second_player_and_the_saved_location_survives_loss() {
    let (mut sim, at) = field();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    human(&mut w, ROME);
    outpost(&mut w, ROME, shift(at, -3));
    let foreign = outpost(&mut w, CHINA, shift(at, 3));
    let r = stock_rules().0;
    contact(r, &mut w, ROME, CHINA, at);
    assert_eq!(pending(w.state(), ROME), Some((CHINA, NearRecipient)));
    let m = w.state().diplomacy().first_meetings()[0];
    diplomacy::meetings::answer(r, &mut w, m, true);
    w.remove_city(foreign);
    let m = w.state().diplomacy().first_meetings()[0];
    diplomacy::meetings::answer(r, &mut w, m, true);
    survey(w.state(), ROME, shift(at, 3));
    assert!(!discovered(w.state(), ROME, center(w.state(), CHINA)));
}

#[test]
fn first_meeting_uses_territory_before_units_and_the_source_for_a_human_unit() {
    let (r, i) = stock_rules();
    for territory in [false, true] {
        let (mut sim, at) = field();
        // Place one outpost on each side. The stationary unit stands
        // closer to Rome, the revealing unit closer to China.
        let source = shift(at, 2);
        let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
        human(&mut w, ROME);
        for (owner, location) in [(ROME, shift(at, -4)), (CHINA, shift(at, 6))] {
            let id = outpost(&mut w, owner, location);
            if territory && owner == ROME {
                w.claim_plot_for_city(id, at);
            }
        }
        spawn_unit(r, &mut w, ROME, i.warrior, at, None);
        spawn_unit(
            r,
            &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
            CHINA,
            i.warrior,
            source,
            None,
        );
        assert_eq!(
            pending(&sim.state, ROME),
            Some((
                CHINA,
                if territory {
                    NearInitiator
                } else {
                    NearRecipient
                }
            ))
        );
    }
}

#[test]
fn first_meeting_closes_on_war_elimination_or_forced_round_wrap() {
    let (mut sim, at) = field();
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
    human(&mut w, ROME);
    contact(stock_rules().0, &mut w, ROME, CHINA, at);
    let mut war = replay(&sim);
    war.state
        .world_with_rules(&war.rules, &mut war.runtime)
        .set_war(CHINA, ROME, true);
    assert!(war.state.diplomacy().first_meetings().is_empty());
    let mut defeat = replay(&sim);
    defeat
        .state
        .world_with_rules(&defeat.rules, &mut defeat.runtime)
        .mark_defeated(CHINA);
    assert!(defeat.state.diplomacy().first_meetings().is_empty());
    let turn = sim.state.turn();
    for _ in 0..sim.state.players().slot_count() {
        if sim.state.turn() != turn {
            break;
        }
        let actor = sim.state.active_player();
        execute(&mut sim, actor, Command::ForceEndTurn);
    }
    assert_ne!(sim.state.turn(), turn);
    assert!(sim.state.diplomacy().first_meetings().is_empty());
    writing(&sim.state);
}
