use super::*;
use c6_core::UnitKind;
use c6_rules::{Age, Dedication, Era};
use c6_sim::ProgressionOrder;
use c6_sim::progression::ages;

#[test]
fn era_thresholds_pressure_and_heroic_dedications() {
    let (sim, city) = scenario(&[PlayerKind::Major; 3], |w| {
        let city = found(w, A, 2);
        let rival = found(w, B, 7);
        w.set_met(A, B);
        w.edit_city(rival, |c| c.population = 2);
        found(w, C, 20);
        city
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let pressure = |s: &GameState| {
        c6_sim::diplomacy::loyalty::loyalty_per_turn(
            c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
            city,
        )
    };
    assert_eq!(pressure(w.state()), 0);
    let (normal, golden) = ages::thresholds(w.state().players().get(A).unwrap());
    w.edit_age(B, |p| p.era_score = golden);
    w.edit_age(C, |p| p.era_score = normal);
    assert_eq!(
        ages::advance(&mut w, Era::Classical),
        [(A, Age::Dark), (B, Age::Golden), (C, Age::Normal)]
    );
    assert_eq!(pressure(w.state()), -7);
    assert!(ages::advance(&mut w, Era::Classical).is_empty());
    let threshold = ages::thresholds(w.state().players().get(A).unwrap()).1;
    w.edit_age(A, |p| p.era_score = threshold);
    ages::advance(&mut w, Era::Medieval);
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(sim.state().players().get(A).unwrap().ages.age, Age::Heroic);
    for dedication in [
        Dedication::FreeInquiry,
        Dedication::Monumentality,
        Dedication::PenBrushAndVoice,
    ] {
        let cmd = Command::Progression(ProgressionOrder::ChooseDedication { dedication });
        sim.execute(A, cmd.clone()).unwrap();
        assert!(sim.validate(A, &cmd).is_err());
    }
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .available_dedications()
            .count(),
        0
    );
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    let tech = c6_core::TechKind::Archery;
    assert!(c6_sim::progression::boost_tech(&mut w, A, tech));
    assert_eq!(
        w.state().players().get(A).unwrap().tech_progress[tech.index()],
        1900
    );
}

#[test]
fn thresholds_freeze_city_count_and_keep_age_history_with_cumulative_scores() {
    scenario(&[PlayerKind::Major; 2], |w| {
        let thresholds = |w: &WorldMut<'_>| ages::thresholds(w.state().players().get(A).unwrap());
        assert_eq!(thresholds(w), (11, 25));
        found(w, A, 2);
        found(w, A, 9);
        assert_eq!(thresholds(w), (11, 25));
        w.edit_age(A, |p| p.era_score = 10);
        ages::advance(w, Era::Classical);
        // Baseline 10, one noncapital city and one Dark Age.
        assert_eq!(thresholds(w), (20, 34));
        found(w, A, 16);
        assert_eq!(thresholds(w), (20, 34));
        w.edit_age(A, |p| p.era_score = 34);
        assert_eq!(ages::advance(w, Era::Medieval)[0], (A, Age::Heroic));
        assert_eq!(thresholds(w), (50, 64));
        w.edit_age(A, |p| p.era_score = 65);
        assert_eq!(ages::advance(w, Era::Renaissance)[0], (A, Age::Golden));
        assert_eq!(thresholds(w), (86, 100));
        // B has no cities or score and three Dark Ages. Clamp each threshold independently.
        assert_eq!(
            ages::thresholds(w.state().players().get(B).unwrap()),
            (0, 13)
        );
    });
}

fn settlers(w: &mut WorldMut<'_>) {
    for (id, x) in [(A, 2), (B, 18)] {
        spawn(w, id, UnitKind::Settler, x);
    }
}

fn round(sim: &mut Simulator) -> Vec<GameEvent> {
    let turn = sim.state().turn();
    loop {
        let report = sim
            .execute(sim.state().active_player(), Command::EndTurn)
            .unwrap();
        assert_ne!(sim.state().phase(), c6_sim::state::Phase::Finished);
        if sim.state().turn() != turn {
            return report.events;
        }
    }
}

#[test]
fn countdown_locks_on_tie_ignores_minors_and_dead_majors_and_survives_reload() {
    use PlayerKind::*;
    let (mut sim, ()) = scenario(&[Major, Major, Major, CityState], |w| {
        settlers(w);
        w.player_mut(A).unwrap().set_era(Era::Future);
        w.player_mut(C).unwrap().set_alive(false);
        found(w, PlayerId::new(3), 10);
        w.set_turn(29);
    });
    assert_eq!(sim.state().era_start_turn(), 1);
    round(&mut sim);
    assert_eq!(sim.state().era_transition_turn(), None);
    round(&mut sim);
    assert_eq!(sim.state().era_transition_turn(), Some(41));
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .set_era(Era::Ancient);
    let mut restored = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    while sim.state().turn() < 40 {
        round(&mut sim);
        round(&mut restored);
    }
    for host in [&mut sim, &mut restored] {
        assert_eq!(host.state().world_era(), Era::Ancient);
        let events = round(host);
        assert_eq!(host.state().world_era(), Era::Classical);
        assert_eq!(host.state().era_start_turn(), 41);
        assert_eq!(host.state().era_transition_turn(), None);
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, GameEvent::AgeStarted { .. }))
                .count(),
            2
        );
        assert!(host.state().congress().agenda.is_empty());
    }
}

#[test]
fn minority_waits_for_maximum_and_congress_follows_medieval_policy_expiry() {
    let card = stock_rules()
        .policies
        .iter()
        .find(|p| p.key == "monasticism")
        .unwrap()
        .kind;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 3], |w| {
        settlers(w);
        spawn(w, C, UnitKind::Settler, 10);
        w.set_turn(41);
        ages::advance(w, Era::Classical);
        for id in [A, B, C] {
            w.edit_age(id, |p| p.dedication_choices = 0);
        }
        w.edit_age(A, |p| p.era_score = 9);
        w.player_mut(A).unwrap().active_policies_mut().push(card);
        w.player_mut(A).unwrap().set_era(Era::Future);
        w.set_turn(89);
    });
    round(&mut sim);
    assert_eq!(sim.state().era_transition_turn(), None);
    round(&mut sim);
    assert_eq!(sim.state().era_transition_turn(), Some(101));
    while sim.state().turn() < 100 {
        round(&mut sim);
    }
    assert!(sim.state().congress().agenda.is_empty());
    assert_eq!(
        sim.state().players().get(A).unwrap().active_policies,
        [card]
    );
    let mut events = round(&mut sim);
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, GameEvent::TurnStarted { .. }))
    );
    events.extend(super::congress::finish(&mut sim));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.ages.age, Age::Normal);
    assert!(p.active_policies.is_empty());
    assert!(p.policy_unlocked_this_turn);
    let age = events
        .iter()
        .rposition(|e| {
            matches!(
                e,
                GameEvent::AgeStarted {
                    era: Era::Medieval,
                    ..
                }
            )
        })
        .unwrap();
    let congress = events
        .iter()
        .position(|e| matches!(e, GameEvent::CongressOpened))
        .unwrap();
    let activation = events
        .iter()
        .position(|e| matches!(e, GameEvent::TurnStarted { .. }))
        .unwrap();
    assert!(age < congress && congress < activation);
}

#[test]
fn future_era_never_schedules_another_transition() {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        settlers(w);
        w.set_world_era(Era::Future);
        w.set_turn(60);
    });
    round(&mut sim);
    assert_eq!(sim.state().era_transition_turn(), None);
}

#[path = "world_eras/duel.rs"]
mod duel;
