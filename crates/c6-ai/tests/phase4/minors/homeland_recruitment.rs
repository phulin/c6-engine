use super::{field::tactical, npc_order};
use crate::*;
use PlayerKind::*;
use c6_ai::{NpcDriver, npc::NpcOperation, npc::TacticalOrder};
use c6_core::Rng;
use c6_rules::{CityState as Identity, Leader};
use c6_sim::{BuilderAction, DiplomacyOrder};

pub(super) fn replay(
    sim: &mut Simulator,
    ai: &mut NpcDriver,
    actor: PlayerId,
    mut rng: Rng,
) -> Vec<Command> {
    let snapshot = bincode::serialize(&(sim.state(), ai.state(), rng)).unwrap();
    let (state, seat, mut other_rng) = bincode::deserialize(&snapshot).unwrap();
    let mut copy = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut restored = NpcDriver::from_state(seat);
    let mut issued = Vec::new();
    for _ in 0..32 {
        let command = ai.choose_command(&PlayerView::from_simulator(sim, actor).unwrap(), &mut rng);
        assert_eq!(
            command,
            restored.choose_command(
                &PlayerView::from_simulator(&copy, actor).unwrap(),
                &mut other_rng
            )
        );
        assert_eq!(rng, other_rng);
        assert_eq!(ai.state(), restored.state());
        if command == Command::EndTurn {
            return issued;
        }
        copy.execute(actor, command.clone()).unwrap();
        sim.execute(actor, command.clone()).unwrap();
        assert_eq!(sim.state(), copy.state());
        issued.push(command);
    }
    panic!("unfinished activation {issued:?}");
}

#[test]
fn duel_opening_replays_both_city_states_after_founding() {
    let sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let mut ai = NpcDriver::new();
    let mut rng = sim.state().rng().policy;
    let mut seen = vec![];
    for (actor, p) in sim
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.kind == CityState)
    {
        seen.push(p.city_state.unwrap());
        let mut state = sim.snapshot();
        state
            .world_mut(&mut DeltaLog::new())
            .set_active_player(actor);
        let mut active = Simulator::from_snapshot(state);
        let cmd = ai.choose_command(
            &PlayerView::from_simulator(&active, actor).unwrap(),
            &mut rng,
        );
        assert!(matches!(cmd, Command::Unit(UnitOrder::FoundCity { .. })));
        active.execute(actor, cmd).unwrap();
        let commands = replay(&mut active, &mut ai, actor, rng);
        assert!(commands.len() >= 3, "{commands:?}");
        assert!(
            commands
                .iter()
                .any(|o| matches!(o, Command::Movement(MovementOrder::SkipUnit { .. })))
        );
    }
    assert_eq!(seen, [Identity::MohenjoDaro, Identity::Bologna]);
}

#[test]
fn homeland_recruits_builder_out_of_garrison_then_rechecks_repair_on_arrival() {
    let i = stock_rules().1;
    let (mut sim, (guard, builder)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.player_mut(C).unwrap().insert_tech(i.irrigation);
        w.set_resource(plot(11), i.silk);
        let guard = spawn(w, C, i.warrior, 10);
        w.edit_unit(guard, |u| u.hp = 90);
        let builder = spawn(w, C, i.builder, 10);
        w.link_escort(guard, builder);
        (guard, builder)
    });
    let mut ai = NpcDriver::new();
    let mut detached = false;
    for _ in 0..12 {
        let order = tactical(&mut sim, &mut ai);
        assert_ne!(order, Command::EndTurn);
        sim.execute(C, order.clone()).unwrap();
        if order == (Command::Movement(MovementOrder::BreakEscort { unit: builder })) {
            detached = true;
            break;
        }
    }
    assert!(detached);
    let mut copy = Simulator::from_snapshot(sim.snapshot());
    let issued = replay(&mut copy, &mut ai.clone(), C, Rng::from_seed(12));
    assert_eq!(
        issued,
        [
            Command::Movement(MovementOrder::MoveUnit {
                unit: builder,
                to: plot(11)
            }),
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: i.plantation
            })
        ]
    );
    let order = npc_order(&sim, &mut ai);
    sim.execute(C, order).unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_improvement(plot(11), i.plantation);
    w.set_improvement_pillaged(plot(11), true);
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(
        replay(&mut sim, &mut ai, C, Rng::from_seed(12)),
        [Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: BuilderAction::RepairImprovement
        })]
    );
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
    assert_eq!(sim.state().units().get(guard).unwrap().plot, plot(10));
}

#[test]
fn new_patron_returns_exhausted_troops_before_fresh_recruitment() {
    let i = stock_rules().1;
    let (mut sim, old) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_met(A, C);
        w.set_met(B, C);
        w.add_envoys(A, C, 3);
        w.player_mut(A).unwrap().set_gold(20000);
        spawn(w, C, i.archer, 11)
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.add_envoys(B, C, 4);
    c6_sim::diplomacy::levy::settle(&mut w);
    let returned = w.state().players().get(C).unwrap().units[0];
    assert_ne!(old, returned);
    w.set_active_player(C);
    let mut sim = Simulator::from_snapshot(state);
    let mut ai = NpcDriver::new();
    let first = npc_order(&sim, &mut ai);
    sim.execute(C, first).unwrap();
    assert!(ai.state().seats[C.index()].operations.is_empty());
    replay(&mut sim, &mut ai, C, Rng::from_seed(12));
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    w.set_turn(sim.state().turn() + 1);
    w.edit_unit(returned, |u| {
        u.movement = u.movement_start;
        u.acted_this_turn = false;
    });
    let sim = Simulator::from_snapshot(state);
    npc_order(&sim, &mut ai);
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let ops = &ai.state().seats[C.index()].operations;
    assert!(TacticalOrder::for_unit(&view, ops, old).is_none());
    assert!(matches!(
        TacticalOrder::for_unit(&view, ops, returned),
        Some(TacticalOrder::DefendHome { .. })
    ));
}

#[test]
fn skirmisher_threatens_city_but_explorer_does_not() {
    let (r, i) = stock_rules();
    let skirmisher = r.units.iter().find(|u| u.key == "skirmisher").unwrap().kind;
    for kind in [skirmisher, i.scout] {
        let (sim, ()) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 21);
            found(w, C, 10);
            w.set_active_player(C);
            w.set_war(A, C, true);
            spawn(w, C, i.warrior, 10);
            spawn(w, C, i.warrior, 14);
            spawn(w, A, kind, 9);
            spawn(w, A, kind, 11);
        });
        let mut ai = NpcDriver::new();
        npc_order(&sim, &mut ai);
        assert_eq!(
            ai.state().seats[C.index()]
                .operations
                .iter()
                .any(|o| matches!(o, NpcOperation::Relief { .. })),
            kind == skirmisher
        );
    }
}

#[test]
fn homeland_freezes_worker_recruits_before_detaching_the_first_escort() {
    let i = stock_rules().1;
    let (mut sim, builder) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.player_mut(C).unwrap().insert_tech(i.irrigation);
        w.set_resource(plot(11), i.silk);
        let guard = spawn(w, C, i.warrior, 10);
        w.edit_unit(guard, |u| u.hp = 90);
        let builder = spawn(w, C, i.builder, 10);
        w.link_escort(guard, builder);
        builder
    });
    let mut ai = NpcDriver::new();
    loop {
        let cmd = tactical(&mut sim, &mut ai);
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd.clone()).unwrap();
        if cmd == (Command::Movement(MovementOrder::BreakEscort { unit: builder })) {
            break;
        }
    }
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.remove_unit(builder);
    let replacement = spawn(&mut w, C, i.builder, 10);
    assert_ne!(replacement, builder);
    let mut sim = Simulator::from_snapshot(state);
    assert!(replay(&mut sim, &mut ai, C, Rng::from_seed(12)).is_empty());
    let mut state = sim.snapshot();
    state.world_mut(&mut log).set_turn(sim.state().turn() + 1);
    let mut sim = Simulator::from_snapshot(state);
    let issued = replay(&mut sim, &mut ai, C, Rng::from_seed(12));
    assert!(
        issued.contains(&Command::Unit(UnitOrder::ImproveTile {
            builder: replacement,
            improvement: i.plantation
        })),
        "{issued:?}"
    );
}

#[test]
fn new_builder_can_join_homeland_but_has_no_refuge_plan_until_next_activation() {
    let i = stock_rules().1;
    let (mut sim, ()) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        let city = found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        for p in w
            .state()
            .board()
            .geometry()
            .neighborhood(plot(9), 2)
            .collect::<Vec<_>>()
        {
            w.claim_plot_for_city(city, p);
        }
        w.set_improvement(plot(9), i.farm);
        w.set_improvement_pillaged(plot(9), true);
        spawn(w, A, i.warrior, 8);
    });
    let mut ai = NpcDriver::new();
    let command = npc_order(&sim, &mut ai);
    assert!(matches!(command, Command::Progression(_)));
    sim.execute(C, command).unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let unit = spawn(&mut w, C, i.builder, 9);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
    let mut sim = Simulator::from_snapshot(state);
    let issued = replay(&mut sim, &mut ai, C, Rng::from_seed(12));
    assert_eq!(
        sim.state().units().get(unit).unwrap().plot,
        plot(9),
        "{issued:?}"
    );
    assert!(
        issued.contains(&Command::Unit(UnitOrder::BuilderAction {
            builder: unit,
            action: BuilderAction::RepairImprovement
        })),
        "{issued:?}"
    );
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut log);
    w.set_turn(sim.state().turn() + 1);
    w.edit_unit(unit, |u| {
        u.movement = u.movement_start;
        u.acted_this_turn = false;
        u.standing_order = c6_state::StandingOrder::None;
    });
    let mut sim = Simulator::from_snapshot(state);
    let issued = replay(&mut sim, &mut ai, C, Rng::from_seed(12));
    assert!(
        issued.contains(&Command::Movement(MovementOrder::MoveUnit {
            unit,
            to: plot(10)
        })),
        "{issued:?}"
    );
}

#[test]
fn patrol_uses_opening_reach_after_displacement_until_a_declaration_refreshes_it() {
    let i = stock_rules().1;
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        for x in 8..=16 {
            for y in [2, 4] {
                w.set_terrain(PlotId::new(y * 24 + x), Terrain::Mountain, false);
            }
        }
        w.set_terrain(plot(9), Terrain::Mountain, false);
        found(w, C, 10);
        w.set_active_player(C);
        let guard = spawn(w, C, i.warrior, 10);
        w.edit_unit(guard, |u| u.movement = MovementPoints::ZERO);
        spawn(w, C, i.warrior, 11)
    });
    let mut ai = NpcDriver::new();
    let command = npc_order(&sim, &mut ai);
    assert!(matches!(command, Command::Progression(_)));
    sim.execute(C, command).unwrap();
    for war in [false, true] {
        let mut state = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.move_unit(unit, plot(16));
        if war {
            w.set_war(A, C, true);
        }
        let mut rt = SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
        let mut sim = Simulator::from_snapshot(state);
        let issued = replay(&mut sim, &mut ai.clone(), C, Rng::from_seed(12));
        let to = issued
            .iter()
            .find_map(|cmd| match cmd {
                Command::Movement(
                    MovementOrder::MoveUnit { unit: id, to }
                    | MovementOrder::MoveVia {
                        unit: id,
                        destination: to,
                        ..
                    }
                    | MovementOrder::MoveTo {
                        unit: id,
                        destination: to,
                    },
                ) if *id == unit => Some(*to),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{issued:?}"));
        let expected = if war { 14..=15 } else { 11..=13 };
        assert!(expected.map(plot).any(|p| p == to), "war {war}, {issued:?}");
    }
}

#[test]
fn patrol_does_not_admit_a_replacement_mid_draw() {
    let i = stock_rules().1;
    let (mut sim, (first, later)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        (spawn(w, C, i.warrior, 9), spawn(w, C, i.archer, 13))
    });
    let mut ai = NpcDriver::new();
    let cmd = tactical(&mut sim, &mut ai);
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit {unit,..}| MovementOrder::MoveVia{unit,..}) if unit==first),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.remove_unit(later);
    let replacement = spawn(&mut w, C, i.archer, 13);
    let mut sim = Simulator::from_snapshot(state);
    let issued = replay(&mut sim, &mut ai, C, Rng::from_seed(12));
    assert_eq!(
        sim.state().units().get(replacement).unwrap().plot,
        plot(13),
        "{issued:?}"
    );
    assert!(
        !issued.contains(&Command::Movement(MovementOrder::FinishMoves {
            unit: replacement
        }))
    );
}
