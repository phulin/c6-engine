//! Stage encounters away from all four starts on seed one's actual Duel.
use super::*;
use c6_core::{EntityId, PlotId};
use c6_rules::{Difficulty, Feature, Terrain};
use c6_state::PlayerKind;

const MOHENJO: PlayerId = PlayerId::new(2);
const BOLOGNA: PlayerId = PlayerId::new(3);

fn field() -> (Simulator, PlotId) {
    let mut s = duel();
    let b = s.board();
    let g = b.geometry();
    let center = (0..b.plot_count())
        .map(PlotId::from_index)
        .find(|&at| {
            let c = g.coord(at);
            (5..27).contains(&c.y)
                && (5..39).contains(&c.x)
                && g.neighborhood(at, 4).all(|p| {
                    b.landmark(p).is_none()
                        && !b.has_camp(p)
                        && s.players().iter().all(|(_, pl)| {
                            matches!(pl.kind, PlayerKind::Barbarian | PlayerKind::FreeCities)
                                || !pl.discovered.contains(p.index())
                        })
                })
        })
        .unwrap();
    let clear = g.neighborhood(center, 4).collect::<Vec<_>>();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    for p in clear {
        w.set_terrain(p, Terrain::Grassland, false);
        w.set_feature(p, Feature::None);
    }
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    visibility::refresh_all(
        stock_rules().0,
        &mut sim.state.world_mut(&mut sim.deltas),
        &mut sim.runtime,
    );
    sim.deltas.clear();
    (sim, center)
}

fn shift(p: PlotId, n: i32) -> PlotId {
    PlotId::from_index((p.index() as i32 + n) as usize)
}

fn publish(sim: &mut Simulator) {
    sim.runtime
        .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
    sim.publish_sight();
    sim.runtime
        .sync_spatial(&sim.rules, &sim.state, &mut sim.deltas);
}

fn replay(sim: &Simulator) -> Simulator {
    let encoded = serde_json::to_vec(sim.state()).unwrap();
    Simulator::from_snapshot(serde_json::from_slice(&encoded).unwrap())
        .with_runtime_verification(true)
}

fn human(w: &mut WorldMut<'_>, id: PlayerId) {
    w.player_mut(id)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Prince));
}

fn writing(s: &GameState) {
    for p in [ROME, CHINA] {
        assert!(
            s.players()
                .get(p)
                .unwrap()
                .tech_boosts
                .contains(stock_rules().1.writing.index())
        );
    }
}

#[test]
fn continuous_sight_of_a_border_change_waits_for_a_fresh_view() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let observer = spawn_unit(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        ROME,
        ids.warrior,
        shift(at, 2),
        None,
    );
    publish(&mut sim);
    assert!(
        sim.state
            .players()
            .get(ROME)
            .unwrap()
            .visible
            .contains(at.index())
    );
    let c = capital(&sim.state, CHINA);
    sim.state
        .world_mut(&mut sim.deltas)
        .claim_plot_for_city(c, at);
    publish(&mut sim);
    assert!(!sim.state.diplomacy().has_met(ROME, CHINA));
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        game.state
            .world_mut(&mut game.deltas)
            .move_unit(observer, shift(at, 3));
        publish(game);
        assert!(!game.state.diplomacy().has_met(ROME, CHINA));
        assert!(
            !game
                .state
                .players()
                .get(ROME)
                .unwrap()
                .visible
                .contains(at.index())
        );
        game.state
            .world_mut(&mut game.deltas)
            .move_unit(observer, shift(at, 2));
        publish(game);
        assert!(game.state.diplomacy().has_met(ROME, CHINA));
        writing(&game.state);
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn hidden_source_needs_a_new_transition_even_after_the_human_surveys_it() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let source = shift(at, 3);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    human(&mut w, ROME);
    spawn_unit(r, &mut w, ROME, ids.warrior, at, None);
    publish(&mut sim);
    let observer = spawn_unit(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        CHINA,
        ids.settler,
        source,
        None,
    );
    publish(&mut sim);
    assert!(
        sim.state
            .players()
            .get(CHINA)
            .unwrap()
            .visible
            .contains(at.index())
    );
    assert!(!sim.state.diplomacy().has_met(ROME, CHINA));
    visibility::reveal_capital(r, &mut sim.state.world_mut(&mut sim.deltas), ROME, source);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        visibility::refresh_all(
            r,
            &mut game.state.world_mut(&mut game.deltas),
            &mut game.runtime,
        );
        assert!(!game.state.diplomacy().has_met(ROME, CHINA));
        for to in [shift(at, 4), source] {
            game.state
                .world_mut(&mut game.deltas)
                .move_unit(observer, to);
            publish(game);
        }
        assert!(game.state.diplomacy().has_met(ROME, CHINA));
        writing(&game.state);
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn human_arrival_requires_human_stationary_viewer_until_sight_crosses() {
    let (r, ids) = stock_rules();
    for human_viewer in [false, true] {
        let (mut sim, at) = field();
        let mut w = sim.state.world_mut(&mut sim.deltas);
        human(&mut w, ROME);
        if human_viewer {
            human(&mut w, CHINA);
        }
        spawn_unit(r, &mut w, CHINA, ids.settler, at, None);
        let mover = spawn_unit(r, &mut w, ROME, ids.warrior, shift(at, 4), None);
        publish(&mut sim);
        let mut cold = replay(&sim);
        for game in [&mut sim, &mut cold] {
            for (distance, met) in [(3, human_viewer), (2, true)] {
                game.state
                    .world_mut(&mut game.deltas)
                    .move_unit(mover, shift(at, distance));
                publish(game);
                assert_eq!(game.state.diplomacy().has_met(ROME, CHINA), met);
            }
            writing(&game.state);
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn clockwise_sight_issues_quests_before_the_reciprocal_arrival_check() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let ring = sim.state.board().geometry().neighbors_raw(at);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    spawn_unit(r, &mut w, MOHENJO, ids.warrior, ring[4], None);
    spawn_unit(r, &mut w, BOLOGNA, ids.warrior, ring[0], None);
    publish(&mut sim);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        spawn_unit(
            r,
            &mut game.state.world_mut(&mut game.deltas),
            ROME,
            ids.warrior,
            at,
            None,
        );
        publish(game);
        let quests = game
            .state
            .quests()
            .active()
            .iter()
            .filter(|q| q.actor == ROME)
            .map(|q| q.minor)
            .collect::<Vec<_>>();
        assert_eq!(quests, [BOLOGNA, MOHENJO]);
        for minor in quests {
            assert_eq!(game.state.effective_envoys(ROME, minor), 1);
        }
        assert!(
            !game
                .state
                .players()
                .get(ROME)
                .unwrap()
                .civic_boosts
                .contains(ids.c_political_philosophy.index())
        );
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn two_arrivals_award_first_envoy_in_placement_order_across_reload() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    spawn_unit(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        BOLOGNA,
        ids.warrior,
        at,
        None,
    );
    publish(&mut sim);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.state.world_mut(&mut game.deltas);
        spawn_unit(r, &mut w, CHINA, ids.warrior, shift(at, 2), None);
        spawn_unit(r, &mut w, ROME, ids.warrior, shift(at, -2), None);
        publish(game);
        assert_eq!(game.state.effective_envoys(CHINA, BOLOGNA), 1);
        assert_eq!(game.state.effective_envoys(ROME, BOLOGNA), 0);
        assert!(game.state.quest(ROME, BOLOGNA).is_some());
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn concealed_arrival_introduces_without_becoming_a_target() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let raider = r.units.iter().find(|d| d.flags.concealed).unwrap().kind;
    let to = shift(at, 2);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_terrain(to, Terrain::Coast, false);
    spawn_unit(r, &mut w, ROME, ids.warrior, at, None);
    publish(&mut sim);
    let unit = spawn_unit(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        CHINA,
        raider,
        to,
        None,
    );
    publish(&mut sim);
    writing(&sim.state);
    assert!(!visibility::sees_unit(
        r,
        &sim.state,
        sim.state.players().get(ROME).unwrap(),
        sim.state.units().get(unit).unwrap()
    ));
}

#[test]
fn source_free_grant_sees_a_human_whose_observer_is_unknown() {
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    human(&mut w, ROME);
    spawn_unit(r, &mut w, ROME, ids.warrior, at, None);
    publish(&mut sim);
    let source = shift(at, 3);
    spawn_unit(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        BOLOGNA,
        ids.settler,
        source,
        None,
    );
    publish(&mut sim);
    assert!(!sim.state.diplomacy().has_met(ROME, BOLOGNA));
    let mut w = sim.state.world_mut(&mut sim.deltas);
    visibility::grant_map(r, &mut w, BOLOGNA, CHINA);
    assert!(w.state().diplomacy().has_met(ROME, CHINA));
    assert!(
        !w.state()
            .players()
            .get(ROME)
            .unwrap()
            .discovered
            .contains(source.index())
    );
    writing(w.state());
}

#[test]
fn direct_donor_precedes_the_lower_numbered_ally() {
    use c6_state::diplomacy::{Deal, Terms};
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_met(ROME, CHINA);
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        active: true,
        expires: 30,
        terms: Terms {
            alliance: Some(c6_rules::Alliance::Military),
            ..Default::default()
        },
    });
    w.set_alliance_points(ROME, CHINA, 320);
    spawn_unit(r, &mut w, BOLOGNA, ids.warrior, shift(at, 2), None);
    publish(&mut sim);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        game.deltas.clear();
        spawn_unit(
            r,
            &mut game.state.world_mut(&mut game.deltas),
            CHINA,
            ids.warrior,
            at,
            None,
        );
        publish(game);
        let first = game.deltas.entries().iter().find_map(|d| match d {
            c6_state::Delta::DiplomacyChanged { a, b } if *b == BOLOGNA => Some(*a),
            _ => None,
        });
        assert_eq!(first, Some(CHINA));
        for player in [ROME, CHINA] {
            assert!(game.state.quest(player, BOLOGNA).is_some());
        }
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn peaceful_introduction_does_not_cancel_the_second_step() {
    use crate::{Command, MovementOrder};
    let (r, ids) = stock_rules();
    let (mut sim, at) = field();
    let mut w = sim.state.world_mut(&mut sim.deltas);
    let unit = spawn_unit(r, &mut w, ROME, ids.scout, shift(at, -2), None);
    spawn_unit(r, &mut w, CHINA, ids.warrior, shift(at, 1), None);
    publish(&mut sim);
    assert!(!sim.state.diplomacy().has_met(ROME, CHINA));
    let mut cold = replay(&sim);
    let order = Command::Movement(MovementOrder::MoveTo {
        unit,
        destination: at,
    });
    let report = sim.execute(ROME, order.clone()).unwrap();
    assert_eq!(report, cold.execute(ROME, order).unwrap());
    assert_eq!(sim.state, cold.state);
    assert_eq!(sim.state.units().get(unit).unwrap().plot, at);
    writing(&sim.state);
}

mod detection;
mod meetings;
mod ordered;
mod transitions;

#[cfg(feature = "native-replay")]
#[test]
fn recorded_deactivation_updates_intelligence_before_the_next_seat() {
    let mut state = duel();
    state.world_mut(&mut DeltaLog::new()).set_met(ROME, CHINA);
    let mut uninterrupted = Simulator::from_snapshot(state.clone());
    uninterrupted.external_ai = true;
    let mut recorded = Simulator::from_snapshot(state);
    recorded.external_ai = true;

    let calls = recorded.state().rng().gameplay.call_count();
    assert!(
        recorded
            .state()
            .intelligence()
            .contact(ROME, CHINA)
            .is_none()
    );
    recorded.finish_recorded_orders();
    assert_eq!(recorded.state().active_player(), ROME);
    assert!(
        recorded
            .state()
            .intelligence()
            .contact(ROME, CHINA)
            .is_some()
    );
    assert_eq!(recorded.state().rng().gameplay.call_count(), calls + 1);

    uninterrupted.finish_activation(ROME, &mut Vec::new());
    recorded.finish_activation(ROME, &mut Vec::new());
    assert_eq!(recorded.state(), uninterrupted.state());
}

#[cfg(feature = "native-replay")]
#[test]
fn recorded_research_choice_requires_an_immediate_technology_completion() {
    use crate::{Command, CommandError, ProgressionOrder, progression};

    let (r, ids) = stock_rules();
    let mut sim = Simulator::from_snapshot(duel());
    sim.external_ai = true;
    let choose = |tech| Command::Progression(ProgressionOrder::ChooseTech { tech });
    let next = choose(ids.animal_husbandry);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.player_mut(CHINA)
        .unwrap()
        .set_current_tech(Some(ids.bronze_working));
    progression::grant_technology(r, &mut w, CHINA, ids.bronze_working);
    let mut events = Vec::new();
    crate::engine::report_progress(&mut w, &mut events);
    assert_eq!(
        sim.validate(CHINA, &next),
        Err(CommandError::NotActivePlayer)
    );
    sim.record_progression_responses(&events);
    assert!(matches!(
        sim.validate(CHINA, &choose(ids.bronze_working)),
        Err(CommandError::Rule(_))
    ));
    sim.execute(CHINA, next).unwrap();
    assert_eq!(sim.state().active_player(), ROME);
    assert_eq!(
        sim.state().players().get(CHINA).unwrap().current_tech,
        Some(ids.animal_husbandry)
    );
    assert_eq!(
        sim.validate(CHINA, &choose(ids.pottery)),
        Err(CommandError::NotActivePlayer)
    );
}

#[cfg(feature = "native-replay")]
#[test]
fn recorded_civic_vote_requires_the_matching_off_turn_discovery() {
    use crate::{
        Command, CommandError, ProgressionOrder, ResearchMode, ResearchSelection, progression,
    };
    let (r, ids) = stock_rules();
    let mut sim = Simulator::from_snapshot(duel());
    let minor = c6_core::PlayerId::new(2);
    sim.external_ai = true;
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_turn(2);
    progression::grant_civic(r, &mut w, minor, ids.c_code_of_laws);
    w.player_mut(minor)
        .unwrap()
        .set_current_civic(Some(ids.c_foreign_trade));
    crate::engine::report_progress(&mut w, &mut Vec::new());
    progression::grant_civic(r, &mut w, minor, ids.c_political_philosophy);
    let mut events = Vec::new();
    crate::engine::report_progress(&mut w, &mut events);
    let vote = |report| {
        Command::Progression(ProgressionOrder::QueueCivic {
            selection: ResearchSelection::Single(ids.c_foreign_trade),
            mode: ResearchMode::CivicCompletion { report },
        })
    };
    assert_eq!(
        sim.validate(minor, &vote(1)),
        Err(CommandError::NotActivePlayer)
    );
    sim.record_progression_responses(&events);
    assert_eq!(
        sim.validate(minor, &vote(0)),
        Err(CommandError::NotActivePlayer)
    );
    sim.execute(minor, vote(1)).unwrap();
    assert_eq!(sim.state().active_player(), ROME);
    assert_eq!(
        sim.state()
            .players()
            .get(minor)
            .unwrap()
            .civic_queue()
            .collect::<Vec<_>>(),
        [ids.c_foreign_trade; 2]
    );
    assert_eq!(
        sim.validate(minor, &vote(1)),
        Err(CommandError::NotActivePlayer)
    );
}

#[cfg(feature = "native-replay")]
#[test]
fn recorded_government_review_requires_an_immediate_civic_completion() {
    use crate::{Command, CommandError, ProgressionOrder, progression};

    let (r, ids) = stock_rules();
    let mut sim = Simulator::from_snapshot(duel());
    sim.state.world_mut(&mut sim.deltas).set_turn(2);
    progression::grant_civic(
        r,
        &mut sim.state.world_mut(&mut sim.deltas),
        CHINA,
        ids.c_political_philosophy,
    );
    let adopt = |government| Command::Progression(ProgressionOrder::SetGovernment { government });
    assert_eq!(
        sim.validate(CHINA, &adopt(ids.autocracy)),
        Err(CommandError::NotActivePlayer)
    );
    sim.external_ai = true;
    assert_eq!(
        sim.validate(CHINA, &adopt(ids.autocracy)),
        Err(CommandError::NotActivePlayer)
    );
    let mut events = Vec::new();
    crate::engine::report_progress(&mut sim.state.world_mut(&mut sim.deltas), &mut events);
    sim.record_progression_responses(&events);
    assert_eq!(
        sim.validate(CHINA, &Command::EndTurn),
        Err(CommandError::NotActivePlayer)
    );
    assert!(matches!(
        sim.validate(CHINA, &adopt(ids.monarchy)),
        Err(CommandError::Rule(_))
    ));
    sim.execute(CHINA, adopt(ids.autocracy)).unwrap();
    assert_eq!(sim.state().active_player(), ROME);
    assert_eq!(
        sim.validate(CHINA, &adopt(ids.oligarchy)),
        Err(CommandError::NotActivePlayer)
    );

    // The new government can accept a slot edit immediately. The edit
    // does not give the player permission for another interrupt.
    let slots = progression::government::policy_positions(
        r,
        sim.state(),
        sim.state().players().get(CHINA).unwrap(),
    );
    let edit = Command::Progression(ProgressionOrder::EditPolicySlots {
        clear: vec![],
        add: vec![c6_state::PolicyPlacement {
            position: slots[2],
            policy: r
                .policies
                .iter()
                .find(|p| p.key == "diplomatic_league")
                .unwrap()
                .kind,
        }],
    });
    sim.execute(CHINA, edit.clone()).unwrap();
    assert_eq!(sim.state().active_player(), ROME);
    assert_eq!(
        sim.validate(CHINA, &edit),
        Err(CommandError::NotActivePlayer)
    );
}
