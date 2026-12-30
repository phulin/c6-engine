//! Stage encounters away from all four starts on seed one's actual Duel.
use super::*;
use crate::state::PlayerKind;
use c6_core::{CivicKind, GovernmentKind, TechKind, UnitKind};
use c6_core::{EntityId, PlotId};
use c6_rules::{Difficulty, Feature, Terrain};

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
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for p in clear {
        w.set_terrain(p, Terrain::Grassland, false);
        w.set_feature(p, Feature::None);
    }
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    visibility::refresh_all(&mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime));
    sim.runtime.output.clear();
    (sim, center)
}

fn shift(p: PlotId, n: i32) -> PlotId {
    PlotId::from_index((p.index() as i32 + n) as usize)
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
                .contains(TechKind::Writing.index())
        );
    }
}

#[test]
fn continuous_sight_of_a_border_change_waits_for_a_fresh_view() {
    let (mut sim, at) = field();
    let observer = spawn_unit(
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        ROME,
        UnitKind::Warrior,
        shift(at, 2),
        None,
    );
    assert!(
        sim.state
            .players()
            .get(ROME)
            .unwrap()
            .visible
            .contains(at.index())
    );
    let c = capital(&sim.state, CHINA);
    sim.world_mut().claim_plot_for_city(c, at);
    assert!(!sim.state.diplomacy().has_met(ROME, CHINA));
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        game.world_mut().move_unit(observer, shift(at, 3));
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
        game.world_mut().move_unit(observer, shift(at, 2));
        assert!(game.state.diplomacy().has_met(ROME, CHINA));
        writing(&game.state);
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn hidden_source_needs_a_new_transition_even_after_the_human_surveys_it() {
    let (mut sim, at) = field();
    let source = shift(at, 3);
    let mut w = sim.world_mut();
    human(&mut w, ROME);
    spawn_unit(&mut w, ROME, UnitKind::Warrior, at, None);
    let observer = spawn_unit(
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        CHINA,
        UnitKind::Settler,
        source,
        None,
    );
    assert!(
        sim.state
            .players()
            .get(CHINA)
            .unwrap()
            .visible
            .contains(at.index())
    );
    assert!(!sim.state.diplomacy().has_met(ROME, CHINA));
    visibility::reveal_capital(
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        ROME,
        source,
    );
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        visibility::refresh_all(&mut game.state.world_with_rules(&game.rules, &mut game.runtime));
        assert!(!game.state.diplomacy().has_met(ROME, CHINA));
        for to in [shift(at, 4), source] {
            game.world_mut().move_unit(observer, to);
        }
        assert!(game.state.diplomacy().has_met(ROME, CHINA));
        writing(&game.state);
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn human_arrival_requires_human_stationary_viewer_until_sight_crosses() {
    for human_viewer in [false, true] {
        let (mut sim, at) = field();
        let mut w = sim.world_mut();
        human(&mut w, ROME);
        if human_viewer {
            human(&mut w, CHINA);
        }
        spawn_unit(&mut w, CHINA, UnitKind::Settler, at, None);
        let mover = spawn_unit(&mut w, ROME, UnitKind::Warrior, shift(at, 4), None);
        let mut cold = replay(&sim);
        for game in [&mut sim, &mut cold] {
            for (distance, met) in [(3, human_viewer), (2, true)] {
                game.world_mut().move_unit(mover, shift(at, distance));
                assert_eq!(game.state.diplomacy().has_met(ROME, CHINA), met);
            }
            writing(&game.state);
        }
        assert_eq!(sim.state, cold.state);
    }
}

#[test]
fn clockwise_sight_issues_quests_before_the_reciprocal_arrival_check() {
    let (mut sim, at) = field();
    let ring = sim.state.board().geometry().neighbors_raw(at);
    let mut w = sim.world_mut();
    spawn_unit(&mut w, MOHENJO, UnitKind::Warrior, ring[4], None);
    spawn_unit(&mut w, BOLOGNA, UnitKind::Warrior, ring[0], None);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        spawn_unit(
            &mut game.state.world_with_rules(&game.rules, &mut game.runtime),
            ROME,
            UnitKind::Warrior,
            at,
            None,
        );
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
                .contains(CivicKind::PoliticalPhilosophy.index())
        );
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn two_arrivals_award_first_envoy_in_placement_order_across_reload() {
    let (mut sim, at) = field();
    spawn_unit(
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        BOLOGNA,
        UnitKind::Warrior,
        at,
        None,
    );
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        let mut w = game.world_mut();
        spawn_unit(&mut w, CHINA, UnitKind::Warrior, shift(at, 2), None);
        spawn_unit(&mut w, ROME, UnitKind::Warrior, shift(at, -2), None);
        assert_eq!(game.state.effective_envoys(CHINA, BOLOGNA), 1);
        assert_eq!(game.state.effective_envoys(ROME, BOLOGNA), 0);
        assert!(game.state.quest(ROME, BOLOGNA).is_some());
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn concealed_arrival_introduces_without_becoming_a_target() {
    let r = stock_rules();
    let (mut sim, at) = field();
    let raider = r.units.iter().find(|d| d.flags.concealed).unwrap().kind;
    let to = shift(at, 2);
    let mut w = sim.world_mut();
    w.set_terrain(to, Terrain::Coast, false);
    spawn_unit(&mut w, ROME, UnitKind::Warrior, at, None);
    let unit = spawn_unit(
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        CHINA,
        raider,
        to,
        None,
    );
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
    let (mut sim, at) = field();
    let mut w = sim.world_mut();
    human(&mut w, ROME);
    spawn_unit(&mut w, ROME, UnitKind::Warrior, at, None);
    let source = shift(at, 3);
    spawn_unit(
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        BOLOGNA,
        UnitKind::Settler,
        source,
        None,
    );
    assert!(!sim.state.diplomacy().has_met(ROME, BOLOGNA));
    let mut w = sim.world_mut();
    visibility::grant_map(&mut w, BOLOGNA, CHINA);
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
    use crate::state::diplomacy::{Deal, Terms};
    let (mut sim, at) = field();
    let mut w = sim.world_mut();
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
    spawn_unit(&mut w, BOLOGNA, UnitKind::Warrior, shift(at, 2), None);
    let mut cold = replay(&sim);
    for game in [&mut sim, &mut cold] {
        game.runtime.output.clear();
        spawn_unit(
            &mut game.state.world_with_rules(&game.rules, &mut game.runtime),
            CHINA,
            UnitKind::Warrior,
            at,
            None,
        );
        for player in [ROME, CHINA] {
            assert!(game.state.quest(player, BOLOGNA).is_some());
        }
    }
    assert_eq!(sim.state, cold.state);
}

#[test]
fn peaceful_introduction_does_not_cancel_the_second_step() {
    use crate::{Command, MovementOrder};
    let (mut sim, at) = field();
    let mut w = sim.world_mut();
    let unit = spawn_unit(&mut w, ROME, UnitKind::Scout, shift(at, -2), None);
    spawn_unit(&mut w, CHINA, UnitKind::Warrior, shift(at, 1), None);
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
    state
        .world_mut(&mut crate::SimRuntime::setup())
        .set_met(ROME, CHINA);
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

    let mut sim = Simulator::from_snapshot(duel());
    sim.external_ai = true;
    let choose = |tech| Command::Progression(ProgressionOrder::ChooseTech { tech });
    let next = choose(TechKind::AnimalHusbandry);
    let mut w = sim.world_mut();
    w.player_mut(CHINA)
        .unwrap()
        .set_current_tech(Some(TechKind::BronzeWorking));
    progression::grant_technology(&mut w, CHINA, TechKind::BronzeWorking);
    let mut events = Vec::new();
    crate::engine::report_progress(&mut w, &mut events);
    assert_eq!(
        sim.validate(CHINA, &next),
        Err(CommandError::NotActivePlayer)
    );
    sim.record_progression_responses(&events);
    assert!(matches!(
        sim.validate(CHINA, &choose(TechKind::BronzeWorking)),
        Err(CommandError::Rule(_))
    ));
    sim.execute(CHINA, next).unwrap();
    assert_eq!(sim.state().active_player(), ROME);
    assert_eq!(
        sim.state().players().get(CHINA).unwrap().current_tech,
        Some(TechKind::AnimalHusbandry)
    );
    assert_eq!(
        sim.validate(CHINA, &choose(TechKind::Pottery)),
        Err(CommandError::NotActivePlayer)
    );
}

#[cfg(feature = "native-replay")]
#[test]
fn recorded_civic_vote_requires_the_matching_off_turn_discovery() {
    use crate::{
        Command, CommandError, ProgressionOrder, ResearchMode, ResearchSelection, progression,
    };
    let mut sim = Simulator::from_snapshot(duel());
    let minor = c6_core::PlayerId::new(2);
    sim.external_ai = true;
    let mut w = sim.world_mut();
    w.set_turn(2);
    progression::grant_civic(&mut w, minor, CivicKind::CodeOfLaws);
    w.player_mut(minor)
        .unwrap()
        .set_current_civic(Some(CivicKind::ForeignTrade));
    crate::engine::report_progress(&mut w, &mut Vec::new());
    progression::grant_civic(&mut w, minor, CivicKind::PoliticalPhilosophy);
    let mut events = Vec::new();
    crate::engine::report_progress(&mut w, &mut events);
    let vote = |report| {
        Command::Progression(ProgressionOrder::QueueCivic {
            selection: ResearchSelection::Single(CivicKind::ForeignTrade),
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
        [CivicKind::ForeignTrade; 2]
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

    let r = stock_rules();
    let mut sim = Simulator::from_snapshot(duel());
    sim.world_mut().set_turn(2);
    progression::grant_civic(
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        CHINA,
        CivicKind::PoliticalPhilosophy,
    );
    let adopt = |government| Command::Progression(ProgressionOrder::SetGovernment { government });
    assert_eq!(
        sim.validate(CHINA, &adopt(GovernmentKind::Autocracy)),
        Err(CommandError::NotActivePlayer)
    );
    sim.external_ai = true;
    assert_eq!(
        sim.validate(CHINA, &adopt(GovernmentKind::Autocracy)),
        Err(CommandError::NotActivePlayer)
    );
    let mut events = Vec::new();
    crate::engine::report_progress(
        &mut sim.state.world_with_rules(&sim.rules, &mut sim.runtime),
        &mut events,
    );
    sim.record_progression_responses(&events);
    assert_eq!(
        sim.validate(CHINA, &Command::EndTurn),
        Err(CommandError::NotActivePlayer)
    );
    assert!(matches!(
        sim.validate(CHINA, &adopt(GovernmentKind::Monarchy)),
        Err(CommandError::Rule(_))
    ));
    sim.execute(CHINA, adopt(GovernmentKind::Autocracy))
        .unwrap();
    assert_eq!(sim.state().active_player(), ROME);
    assert_eq!(
        sim.validate(CHINA, &adopt(GovernmentKind::Oligarchy)),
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
        add: vec![crate::state::PolicyPlacement {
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
