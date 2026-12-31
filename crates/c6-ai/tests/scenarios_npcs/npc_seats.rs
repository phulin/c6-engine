use super::*;
use c6_ai::{NpcDriver, npc::MinorSeat};

use c6_core::{TechKind, UnitKind};
use c6_rules::CityStateCategory;

const D: PlayerId = PlayerId::new(3);

fn choose(driver: &mut NpcDriver, sim: &Simulator, actor: PlayerId) -> Command {
    assert_eq!(sim.state().active_player(), actor);
    driver.decide(sim).command().clone()
}

fn checkpoint(ai: &NpcDriver) -> NpcDriver {
    let bytes = serde_json::to_vec(ai.state()).unwrap();
    NpcDriver::from_state(serde_json::from_slice(&bytes).unwrap())
}

fn for_seat(sim: &Simulator, actor: PlayerId, elapsed: u32) -> Simulator {
    let mut state = sim.snapshot();
    let mut changes = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut changes);
    w.set_active_player(actor);
    w.set_turn(sim.state().turn() + elapsed);
    Simulator::from_snapshot(state)
}

#[test]
fn independent_plans_survive_interleaved_seats_and_midturn_restore() {
    use PlayerKind::*;
    let (mut sim, ()) = scenario(&[Major, Major, CityState, CityState], |w| {
        found(w, A, 1);
        found(w, B, 22);
        for (actor, x, treasury) in [(C, 7, 900), (D, 16, 600)] {
            let city = found(w, actor, x);
            w.clear_city_queue(city);
            spawn(w, actor, UnitKind::Builder, x);
            spawn(w, A, UnitKind::Warrior, x + 1);
            w.set_city_state_identity(
                actor,
                c6_rules::CityState::ALL
                    .into_iter()
                    .filter(|s| s.category() == CityStateCategory::Scientific)
                    .nth(usize::from(actor == D)),
            );
            w.grant_tech(actor, TechKind::Pottery);
            w.set_current_tech(actor, Some(TechKind::Writing));
            w.set_tech_progress(actor, TechKind::Writing.index(), 4900);
            w.set_current_civic(actor, Some(c6_core::CivicKind::ForeignTrade));
            w.set_gold(actor, treasury);
        }
        w.set_active_player(C);
    });
    let mut ai = NpcDriver::new();
    let decision = ai.decide_from_view(&PlayerView::from_simulator(&sim, C).unwrap());
    sim.execute_decision(C, decision).unwrap();
    let mut expected = checkpoint(&ai);
    let first = &expected.state().seats[C.index()];
    assert_eq!(
        first.observations.iter().filter(|s| s.owner() != C).count(),
        1
    );
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(first.development.worker_goals(&v).len(), 1);
    assert_eq!(first.development.district_goals(&v).len(), 1);
    let other = for_seat(&sim, D, 0);
    let mut isolated = NpcDriver::new();
    assert_eq!(choose(&mut ai, &other, D), choose(&mut isolated, &other, D));
    assert_eq!(ai.state().seats.len(), D.index() + 1);
    assert_eq!(ai.state().seats[A.index()], MinorSeat::default());
    assert_eq!(&ai.state().seats[C.index()], first);
    assert_eq!(
        ai.state().seats[D.index()],
        isolated.state().seats[D.index()]
    );
    assert_ne!(first.savings, ai.state().seats[D.index()].savings);
    assert_ne!(first.observations, ai.state().seats[D.index()].observations);
    let mut restored = checkpoint(&ai);
    let next = choose(&mut expected, &sim, C);
    assert_eq!(choose(&mut ai, &sim, C), next);
    assert_eq!(choose(&mut restored, &sim, C), next);
    assert_eq!(ai.state(), restored.state());
    assert_eq!(
        ai.state().seats[C.index()],
        expected.state().seats[C.index()]
    );
    let next_turn = for_seat(&sim, C, 1);
    assert_eq!(
        choose(&mut ai, &next_turn, C),
        choose(&mut restored, &next_turn, C)
    );
    assert_eq!(ai.state(), restored.state());
    assert_eq!(
        ai.state().seats[D.index()],
        isolated.state().seats[D.index()]
    );
}

#[test]
fn completed_turn_does_not_carry_over_spent_units() {
    use PlayerKind::*;
    let (sim, guard) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Warrior, 11)
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&mut ai, &sim, C);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::SkipUnit { unit: guard })
    );
    let mut restored = checkpoint(&ai);
    // Research::DoTurnDeactivate retries missing research even for a
    // city-state with no city. The empty ballot uses one random choice.
    // Keep the board fixed to isolate the controller's spent-unit set.
    let research = restored.decide(&sim);
    assert_eq!(research, ai.decide(&sim));
    assert_eq!(research.draw_count(), 1);
    assert_eq!(
        research.command(),
        &Command::Progression(ProgressionOrder::ChooseTech {
            tech: TechKind::Pottery
        })
    );
    assert_eq!(choose(&mut restored, &sim, C), Command::EndTurn);
    let later = for_seat(&sim, C, 1);
    assert_eq!(choose(&mut restored, &later, C), cmd);
}
