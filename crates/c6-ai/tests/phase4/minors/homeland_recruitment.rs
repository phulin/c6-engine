use super::{field::tactical, npc_order};
use crate::*;
use PlayerKind::*;
use c6_ai::{NpcDriver, npc::NpcOperation, npc::TacticalOrder};
use c6_core::{ImprovementKind, ResourceKind, TechKind, UnitKind};
use c6_rules::{CityState as Identity, Leader};
use c6_sim::{BuilderAction, DiplomacyOrder};

pub(super) fn replay(sim: &mut Simulator, ai: &mut NpcDriver, actor: PlayerId) -> Vec<Command> {
    let policy = sim.state().rng().policy;
    let snapshot = bincode::serialize(&(sim.state(), ai.state())).unwrap();
    let (state, seat) = bincode::deserialize(&snapshot).unwrap();
    let mut copy = Simulator::from_snapshot(state);
    let mut restored = NpcDriver::from_state(seat);
    let mut issued = Vec::new();
    for _ in 0..32 {
        let decision = ai.decide(sim);
        let other = restored.decide(&copy);
        assert_eq!(decision, other);
        assert_eq!(ai.state(), restored.state());
        if decision.command() == &Command::EndTurn {
            return issued;
        }
        issued.push(decision.command().clone());
        copy.execute_decision(actor, other).unwrap();
        sim.execute_decision(actor, decision).unwrap();
        assert_eq!(sim.state(), copy.state());
        assert_eq!(sim.state().rng().policy, policy);
    }
    panic!("unfinished activation {issued:?}");
}

#[test]
fn duel_opening_replays_both_city_states_after_founding() {
    let sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut ai = NpcDriver::new();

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
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_active_player(actor);
        let mut active = Simulator::from_snapshot(state);
        let decision = ai.decide(&active);
        assert!(matches!(
            decision.command(),
            Command::Unit(UnitOrder::FoundCity { .. })
        ));
        active.execute_decision(actor, decision).unwrap();
        let commands = replay(&mut active, &mut ai, actor);
        assert!(commands.len() >= 3, "{commands:?}");
        assert!(
            commands
                .iter()
                .any(|o| matches!(o, Command::Movement(MovementOrder::SkipUnit { .. })))
        );
    }
    assert_eq!(seen, [Identity::Ayutthaya, Identity::Zanzibar]);
}

#[test]
fn contract_recruits_builder_before_garrison_fortifies_and_rechecks_repair() {
    let (mut sim, (guard, builder)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.grant_tech(C, TechKind::Irrigation);
        w.set_resource(plot(11), ResourceKind::Silk);
        let guard = spawn(w, C, UnitKind::Warrior, 10);
        w.set_unit_hp(guard, 90);
        let builder = spawn(w, C, UnitKind::Builder, 10);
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
    let issued = replay(&mut copy, &mut ai.clone(), C);
    assert_eq!(
        issued,
        [
            Command::Movement(MovementOrder::MoveUnit {
                unit: builder,
                to: plot(11)
            }),
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: ImprovementKind::Plantation
            }),
            Command::Movement(MovementOrder::FortifyUnit { unit: guard })
        ]
    );
    let order = npc_order(&sim, &mut ai);
    sim.execute(C, order).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_improvement(plot(11), ImprovementKind::Plantation);
    w.set_improvement_pillaged(plot(11), true);
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(
        replay(&mut sim, &mut ai, C),
        [
            Command::Unit(UnitOrder::BuilderAction {
                builder,
                action: BuilderAction::RepairImprovement
            }),
            Command::Movement(MovementOrder::FortifyUnit { unit: guard })
        ]
    );
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
    assert_eq!(sim.state().units().get(guard).unwrap().plot, plot(10));
}

#[test]
fn new_patron_returns_exhausted_troops_before_fresh_recruitment() {
    let (mut sim, old) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_met(A, C);
        w.set_met(B, C);
        w.add_envoys(A, C, 3);
        w.set_gold(A, 20000);
        spawn(w, C, UnitKind::Archer, 11)
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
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
    replay(&mut sim, &mut ai, C);
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_turn(sim.state().turn() + 1);
    w.set_unit_movement(returned, w.unit(returned).movement_start);
    w.set_unit_acted(returned, false);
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
    let r = stock_rules();
    let skirmisher = r.units.iter().find(|u| u.key == "skirmisher").unwrap().kind;
    for kind in [skirmisher, UnitKind::Scout] {
        let (sim, ()) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 1);
            found(w, B, 21);
            found(w, C, 10);
            w.set_active_player(C);
            w.set_war(A, C, true);
            spawn(w, C, UnitKind::Warrior, 10);
            spawn(w, C, UnitKind::Warrior, 14);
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
fn lost_builder_is_not_recruited_again_between_formation_exit_and_move() {
    let (mut sim, (guard, builder)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.grant_tech(C, TechKind::Irrigation);
        w.set_resource(plot(11), ResourceKind::Silk);
        let guard = spawn(w, C, UnitKind::Warrior, 10);
        w.set_unit_hp(guard, 90);
        let builder = spawn(w, C, UnitKind::Builder, 10);
        w.link_escort(guard, builder);
        (guard, builder)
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
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.remove_unit(builder);
    let replacement = spawn(&mut w, C, UnitKind::Builder, 10);
    assert_ne!(replacement, builder);
    let mut sim = Simulator::from_snapshot(state);
    // The guard has its own orders after the worker tree.
    let issued = replay(&mut sim, &mut ai, C);
    assert_eq!(
        issued,
        [
            Command::Movement(MovementOrder::FortifyUnit { unit: guard }),
            Command::Movement(MovementOrder::SkipUnit { unit: replacement })
        ]
    );
    assert_eq!(sim.state().units().get(replacement).unwrap().plot, plot(10));
    assert!(sim.state().board().improvement(plot(11)).is_none());
    let mut state = sim.snapshot();
    let mut w = state.world_mut(&mut context);
    w.set_turn(sim.state().turn() + 1);
    w.reset_unit_movement(replacement);
    w.set_unit_acted(replacement, false);
    w.set_unit_orders(replacement, c6_sim::state::UnitOrders::IDLE);
    let mut sim = Simulator::from_snapshot(state);
    let issued = replay(&mut sim, &mut ai, C);
    assert!(
        issued.contains(&Command::Unit(UnitOrder::ImproveTile {
            builder: replacement,
            improvement: ImprovementKind::Plantation
        })),
        "{issued:?}"
    );
}

#[test]
fn new_builder_repairs_before_safety_then_takes_the_next_construction_job() {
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
        w.set_improvement(plot(9), ImprovementKind::Farm);
        w.set_improvement_pillaged(plot(9), true);
        spawn(w, A, UnitKind::Warrior, 8);
    });
    let mut ai = NpcDriver::new();
    let command = npc_order(&sim, &mut ai);
    assert!(matches!(command, Command::Progression(_)));
    sim.execute(C, command).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let unit = spawn(&mut w, C, UnitKind::Builder, 9);
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    let issued = replay(&mut sim, &mut ai, C);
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
    let mut w = state.world_mut(&mut context);
    w.set_turn(sim.state().turn() + 1);
    w.set_unit_movement(unit, w.unit(unit).movement_start);
    w.set_unit_acted(unit, false);
    w.set_unit_orders(unit, c6_sim::state::UnitOrders::IDLE);
    let mut sim = Simulator::from_snapshot(state);
    let issued = replay(&mut sim, &mut ai, C);
    // Priority two dispatches a new Farm job before the safety pass.
    // The builder passes through the city instead of sheltering there.
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let goals = ai.state().seats[C.index()].development.worker_goals(&view);
    let [(ImprovementKind::Farm, site, _)] = goals.as_slice() else {
        panic!("{goals:?}")
    };
    assert_ne!(*site, plot(10));
    assert_eq!(
        issued,
        [Command::Movement(MovementOrder::MoveVia {
            unit,
            via: vec![plot(10)],
            destination: *site
        })]
    );
}

#[test]
fn patrol_uses_opening_reach_after_displacement_until_a_declaration_refreshes_it() {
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
        let guard = spawn(w, C, UnitKind::Warrior, 10);
        w.set_unit_movement(guard, MovementPoints::ZERO);
        spawn(w, C, UnitKind::Warrior, 11)
    });
    let mut ai = NpcDriver::new();
    let command = npc_order(&sim, &mut ai);
    assert!(matches!(command, Command::Progression(_)));
    sim.execute(C, command).unwrap();
    for war in [false, true] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.move_unit(unit, plot(16));
        if war {
            w.set_war(A, C, true);
        }
        c6_sim::visibility::refresh_all(&mut w);
        let mut sim = Simulator::from_snapshot(state);
        let issued = replay(&mut sim, &mut ai.clone(), C);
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
    let (mut sim, (first, later)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 1);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        (
            spawn(w, C, UnitKind::Warrior, 9),
            spawn(w, C, UnitKind::Archer, 13),
        )
    });
    let mut ai = NpcDriver::new();
    let decision = super::field::tactical_decision(&mut sim, &mut ai);
    let cmd = decision.command().clone();
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit {unit,..}| MovementOrder::MoveVia{unit,..}) if unit==first),
        "{cmd:?}"
    );
    sim.execute_decision(C, decision).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.remove_unit(later);
    let replacement = spawn(&mut w, C, UnitKind::Archer, 13);
    let mut sim = Simulator::from_snapshot(state);
    let issued = replay(&mut sim, &mut ai, C);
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
