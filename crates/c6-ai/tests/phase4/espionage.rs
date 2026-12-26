use super::*;
use c6_sim::espionage::{self, Order, Outcome};
use c6_state::{ProductionItem, espionage::Mission};

fn training() -> (Simulator, CityId) {
    let (rules, ids) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let target = found(w, B, 16);
        w.set_met(A, B);
        let mut p = w.player_mut(A).unwrap();
        p.civics
            .insert(rules.unit(ids.spy).prereq_civic.unwrap().index());
        drop(p);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(16).index());
        });
        let spy = ProductionItem::Unit(ids.spy);
        let rt = SimRuntime::rebuild(w.state());
        assert!(economy::can_produce(rules, w.state(), home, spy).is_ok());
        economy::complete_item(rules, w, &rt, home, spy);
        assert!(economy::can_produce(rules, w.state(), home, spy).is_err());
        economy::complete_item(
            rules,
            w,
            &rt,
            target,
            ProductionItem::District {
                kind: ids.industrial_zone,
                plot: plot(15),
            },
        );
        target
    })
}

fn advance(mut s: GameState, turn: u32) -> (Simulator, Vec<GameEvent>) {
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let (rules, ids) = stock_rules();
    let mut events = vec![];
    w.set_turn(turn);
    espionage::settle(rules, ids, &mut w, A, &mut events);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(rules, &mut w, &mut rt);
    (
        Simulator::from_snapshot(s).with_runtime_verification(true),
        events,
    )
}

fn operate(mission: Mission) -> Command {
    Command::Espionage(Order::Operate { spy: 0, mission })
}

#[test]
fn private_roster_travel_sources_and_recall() {
    let (mut sim, city) = training();
    assert_eq!(sim.state().units().len(), 0);
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    assert!(sim.execute(A, operate(Mission::GainSources)).is_err());
    let (sim, events) = advance(sim.snapshot(), 3);
    assert!(events.is_empty());
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(16))
    );
    let (mut sim, _) = advance(sim.snapshot(), 4);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(16))
    );
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .iter_visible_foreign_units()
            .count(),
        0
    );
    assert!(sim.execute(A, operate(Mission::Counterspy)).is_err());
    sim.execute(A, operate(Mission::GainSources)).unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 12);
    assert_eq!(
        sim.state().players().get(A).unwrap().spies[0]
            .unwrap()
            .station
            .unwrap()
            .sources_until,
        36
    );
    sim.execute(A, Command::Espionage(Order::Recall { spy: 0 }))
        .unwrap();
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(16))
    );
}

#[test]
fn sabotage_revalidates_target_and_resumes_deterministically() {
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (mut sim, _) = advance(sim.snapshot(), 4);
    sim.execute(A, operate(Mission::SabotageProduction))
        .unwrap();
    let d = sim.state().board().district(plot(15)).unwrap();
    let mut interrupted = sim.snapshot();
    interrupted
        .world_mut(&mut DeltaLog::new())
        .edit_district(d, |d| d.pillaged = true);
    let (after, events) = advance(interrupted, 12);
    assert!(matches!(
        &events[..],
        [GameEvent::SpyMissionResolved {
            outcome: Outcome::Aborted,
            ..
        }]
    ));
    assert_eq!(after.state().rng(), sim.state().rng());
    let mut found_success = false;
    for seed in 0..32 {
        let mut state = sim.snapshot();
        *state.world_mut(&mut DeltaLog::new()).gameplay_rng() = c6_core::Rng::from_seed(seed);
        let save = serde_json::to_vec(&state).unwrap();
        let (a, events) = advance(state, 12);
        let (b, restored) = advance(serde_json::from_slice(&save).unwrap(), 12);
        assert_eq!(events, restored);
        assert_eq!(a.state(), b.state());
        if a.state().districts().get(d).unwrap().pillaged {
            found_success = true;
            break;
        }
    }
    assert!(found_success);
}

#[test]
fn dominance_halves_operations_in_the_target_civilization() {
    let (mut sim, city) = training();
    sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
        .unwrap();
    let (sim, _) = advance(sim.snapshot(), 4);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.player_mut(B).unwrap().lifetime_culture = 10_000;
    w.player_mut(A).unwrap().cumulative_tourism[B.index()] = 400;
    c6_sim::progression::culture::settle_tourism(sim.rules(), &mut w, A);
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, operate(Mission::GainSources)).unwrap();
    let station = sim.state().players().get(A).unwrap().spies[0]
        .unwrap()
        .station
        .unwrap();
    assert_eq!(station.assignment.unwrap().completes, 8);
}

#[test]
fn spy_promotion_proposals_are_drawn_at_success_and_survive_reload() {
    let (r, _) = stock_rules();
    for unlimited in [false, true] {
        let (mut sim, city) = training();
        sim.execute(A, Command::Espionage(Order::Dispatch { spy: 0, city }))
            .unwrap();
        let (mut sim, _) = advance(sim.snapshot(), 4);
        sim.execute(A, operate(Mission::SabotageProduction))
            .unwrap();
        let mut state = sim.snapshot();
        if unlimited {
            state
                .world_mut(&mut DeltaLog::new())
                .player_mut(A)
                .unwrap()
                .active_policies
                .push(
                    r.policies
                        .iter()
                        .find(|p| p.key == "future_counter_science")
                        .unwrap()
                        .kind,
                );
        }
        let sim = (0..128)
            .find_map(|seed| {
                let mut s = state.clone();
                *s.world_mut(&mut DeltaLog::new()).gameplay_rng() = c6_core::Rng::from_seed(seed);
                let (result, events) = advance(s, 12);
                matches!(
                    events.first(),
                    Some(GameEvent::SpyMissionResolved {
                        outcome: Outcome::Success,
                        ..
                    })
                )
                .then_some(result)
            })
            .unwrap();
        let offers = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .spy_promotions(0)
            .collect::<Vec<_>>();
        assert_eq!(offers.len(), if unlimited { 17 } else { 3 });
        let mut restored = Simulator::from_snapshot(
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap(),
        );
        assert!(
            PlayerView::from_simulator(&restored, A)
                .unwrap()
                .spy_promotions(0)
                .eq(offers.iter().copied())
        );
        let command = Command::Espionage(Order::Promote {
            spy: 0,
            promotion: offers[0],
        });
        restored.execute(A, command.clone()).unwrap();
        assert!(restored.validate(A, &command).is_err());
        let spy = restored.state().players().get(A).unwrap().spies[0].unwrap();
        assert_eq!(spy.rank, 1);
        assert!(spy.promotions.contains(offers[0].index()));
    }
}
