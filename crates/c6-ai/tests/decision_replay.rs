//! Exercise the public recording and manual controller paths on the README duel.
use c6_ai::{
    HeuristicPolicy, MatchRunner, MatchSnapshot, NpcDriver, Policy, stock_heuristic_runner,
};
use c6_core::{PlayerId, StockRng};
use c6_rules::{CityState, Leader};
use c6_sim::state::PlayerKind;
use c6_sim::{Command, Decision, MatchConfig, Simulator};
use c6_view::PlayerView;

const THROUGH: u32 = 12;
type Entry = (PlayerId, PlayerKind, Decision, bool);

fn start() -> MatchRunner {
    stock_heuristic_runner(
        Simulator::new_stock_with_setup(
            MatchConfig::default(),
            c6_sim::StockSetup {
                leaders: &[Leader::Trajan, Leader::QinShiHuang],
                ..Default::default()
            },
        )
        .unwrap(),
    )
}

fn resume(checkpoint: MatchSnapshot) -> MatchRunner {
    MatchRunner::from_snapshot(
        checkpoint,
        vec![
            Box::new(HeuristicPolicy::new()),
            Box::new(HeuristicPolicy::new()),
        ],
        false,
    )
}

#[test]
fn both_callbacks_and_serialized_decisions_reproduce_the_duel() {
    // The opening heuristics can go several rounds without rolling. Make
    // the controller stream distinguishable from the simulator's seed.
    let mut initial = start().snapshot();
    initial.policy_rng.next_u64();
    let mut runner = resume(initial.clone());
    assert_eq!(initial.policy_rng, runner.snapshot().policy_rng);
    assert!(
        initial
            .state
            .players()
            .iter()
            .filter_map(|(_, p)| p.city_state)
            .eq([CityState::Ayutthaya, CityState::Zanzibar])
    );
    let mut log = Vec::new();
    let stats = runner
        .run_until_decisions(THROUGH, |actor, kind, decision, forced| {
            log.push((actor, kind, decision.clone(), forced));
        })
        .unwrap();
    assert_eq!(stats.commands_executed, log.len() as u64);
    let mut commands = resume(initial.clone());
    let mut expected = log.iter();
    commands
        .run_until_observed(THROUGH, |actor, kind, cmd, forced| {
            let (a, k, d, f) = expected.next().unwrap();
            assert_eq!((actor, kind, cmd, forced), (*a, *k, d.command(), *f));
        })
        .unwrap();
    assert!(expected.next().is_none());
    assert!(commands.snapshot() == runner.snapshot());

    let bytes = bincode::serialize(&log).unwrap();
    let records: Vec<Entry> = bincode::deserialize(&bytes).unwrap();
    assert_eq!(records, log);
    let mut replay = Simulator::from_snapshot(initial.state).with_runtime_verification(true);
    let mut activations = Vec::new();
    for (actor, kind, decision, forced) in records {
        assert!(!forced);
        if !decision.draws().is_empty() {
            assert_ne!(kind, PlayerKind::Major);
            let key = (replay.state().turn(), actor);
            if activations.last() != Some(&key) {
                activations.push(key);
            }
        }
        replay.validate_decision(actor, &decision).unwrap();
        replay.execute_decision(actor, decision).unwrap();
    }
    assert!(activations.len() >= 2, "{activations:?}");
    assert!(replay.state() == runner.sim.state());
}

fn rejected(sim: &mut Simulator, actor: PlayerId, decision: Decision) {
    let original = sim.snapshot();
    assert!(sim.validate_decision(actor, &decision).is_err());
    assert!(sim.execute_decision(actor, decision).is_err());
    assert!(sim.state() == &original);
}

fn check_receipt(sim: &mut Simulator, actor: PlayerId, decision: &Decision) {
    rejected(sim, PlayerId::new(0), decision.clone());
    let invalid = Decision::preview(sim.state(), actor, |rng| {
        for &(bound, _) in decision.draws() {
            rng.below(bound.into());
        }
        Command::OneMoreTurn
    });
    assert_eq!(invalid.draws(), decision.draws());
    rejected(sim, actor, invalid);

    // Choose a branch at the exact same call count with a different roll.
    let mut branch = sim.snapshot();
    let position = branch.rng().gameplay.call_count();
    let cursor = (0..128)
        .find_map(|seed| {
            let mut cursor = StockRng::from_seed(seed);
            for _ in 0..position {
                cursor.advance();
            }
            let mut probe = cursor;
            decision
                .draws()
                .iter()
                .any(|&(bound, result)| probe.below(bound.into()) != u32::from(result))
                .then_some(cursor)
        })
        .unwrap();
    *branch
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .gameplay_rng() = cursor;
    let mut other = Simulator::from_snapshot(branch);
    other.validate(actor, decision.command()).unwrap();
    rejected(&mut other, actor, decision.clone());
}

#[test]
fn manual_controller_resumes_on_both_sides_of_a_draw() {
    let mut reference = start();
    let mut log = Vec::new();
    reference
        .run_until_decisions(THROUGH, |actor, _, decision, forced| {
            assert!(!forced);
            log.push((actor, decision.clone()));
        })
        .unwrap();
    let mut sim = start().sim;
    let mut npc = NpcDriver::new();
    let mut majors = [HeuristicPolicy::new(), HeuristicPolicy::new()];
    let mut policy_rng = sim.state().rng().policy;
    for (index, (actor, expected)) in log.iter().enumerate() {
        let actor = *actor;
        assert_eq!(actor, sim.state().active_player());
        let view = PlayerView::from_simulator(&sim, actor).unwrap();
        if view.player().kind == PlayerKind::Major {
            npc.observe_major(&view);
            let command = majors[actor.index()].choose_command(&view, &mut policy_rng);
            if command == Command::EndTurn {
                npc.finish_major(&view);
            }
            assert_eq!(expected, &Decision::from(command.clone()));
            sim.execute(actor, command).unwrap();
            continue;
        }
        let checkpoint = |sim: &Simulator, npc: &NpcDriver| MatchSnapshot {
            state: sim.snapshot(),
            npc_ai: npc.state().clone(),
            policy_rng,
        };
        let selected = expected.draws().iter().any(|&(bound, _)| bound > 1);
        let before = selected.then(|| checkpoint(&sim, &npc));
        let decision = npc.decide(&sim);
        assert_eq!(&decision, expected);
        if selected {
            check_receipt(&mut sim, actor, &decision);
        }
        sim.execute_decision(actor, decision).unwrap();
        if let Some(before) = before {
            let after = checkpoint(&sim, &npc);
            for (offset, saved) in [(index, before), (index + 1, after)] {
                let bytes = serde_json::to_vec(&saved).unwrap();
                let mut resumed = resume(serde_json::from_slice(&bytes).unwrap());
                assert!(resumed.snapshot() == saved);
                let mut suffix = log[offset..].iter();
                resumed
                    .run_until_decisions(THROUGH, |a, _, d, forced| {
                        assert!(!forced);
                        assert_eq!(suffix.next(), Some(&(a, d.clone())));
                    })
                    .unwrap();
                assert!(suffix.next().is_none());
                assert!(resumed.snapshot() == reference.snapshot());
            }
            return;
        }
    }
    panic!("no synchronized NPC choice");
}
