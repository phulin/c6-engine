use super::*;
use c6_sim::movement::{NavView, prepare_step, reachable_plots, route};

#[test]
fn embarkation_charges_excess_on_exit_including_after_restore() {
    let (r, ids) = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        w.player_mut(A)
            .unwrap()
            .techs
            .insert(r.embark_tech.unwrap().index());
        for x in 4..=8 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let id = spawn(w, A, ids.horseman, 3);
        w.edit_unit(id, |u| {
            u.movement = MovementPoints::from_q8(4 * 256 + 1);
            u.movement_start = u.movement;
        });
        id
    });
    let mut rt = SimRuntime::rebuild(sim.state());
    let reach = reachable_plots(r, sim.state(), &mut rt, unit);
    assert!(reach.contains(&(plot(5), MovementPoints::ZERO)));
    sim.execute(A, Command::MoveUnit { unit, to: plot(4) })
        .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.movement.q8(), 769);
    assert_eq!(u.exit_cost.q8(), 513);
    let state = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    assert_eq!(
        prepare_step(r, sim.state(), sim.runtime(), A, unit, plot(5))
            .unwrap()
            .cost
            .q8(),
        769
    );
    sim.execute(A, Command::MoveUnit { unit, to: plot(5) })
        .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert!(u.movement.is_zero() && u.exit_cost.is_zero());
    assert_eq!(
        serde_json::from_str::<MovementPoints>("4").unwrap(),
        MovementPoints::ONE
    );
}

#[test]
fn escorts_validate_both_stacks_move_together_and_unlink_on_loss() {
    let ids = stock_rules().1;
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        let guard = spawn(w, A, ids.horseman, 5);
        let charge = spawn(w, A, ids.builder, 5);
        spawn(w, A, ids.settler, 6);
        (guard, charge)
    });
    sim.execute(A, Command::Escort { guard, charge }).unwrap();
    let before = sim.snapshot();
    assert!(
        sim.execute(
            A,
            Command::MoveUnit {
                unit: guard,
                to: plot(6)
            }
        )
        .is_err()
    );
    assert_eq!(sim.state(), &before);
    sim.execute(
        A,
        Command::MoveUnit {
            unit: charge,
            to: plot(4),
        },
    )
    .unwrap();
    for id in [guard, charge] {
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(u.plot, plot(4));
        assert_eq!(u.movement, MovementPoints::ONE);
    }
    let mut restored = sim.snapshot();
    restored.world_mut(&mut DeltaLog::new()).remove_unit(guard);
    assert!(restored.units().get(charge).unwrap().escort.is_none());
    sim.execute(A, Command::BreakEscort { unit: guard })
        .unwrap();
    assert!(sim.state().units().get(charge).unwrap().escort.is_none());
}

#[test]
fn mountain_passages_require_connected_entrances_and_a_clear_exit() {
    let (r, ids) = stock_rules();
    let (mut sim, (engineer, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 17);
        for x in 3..=6 {
            w.set_terrain(plot(x), Terrain::Mountain, false);
            w.claim_plot_for_city(home, plot(x));
        }
        w.set_improvement(plot(6), ids.mountain_tunnel);
        let mut p = w.player_mut(A).unwrap();
        p.techs.insert(
            r.improvement(ids.mountain_tunnel)
                .prereq_tech
                .unwrap()
                .index(),
        );

        drop(p);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(7).index());
        });
        (
            spawn(w, A, ids.military_engineer, 2),
            spawn(w, A, ids.warrior, 2),
        )
    });
    let order = Command::CrossTunnel { unit, to: plot(7) };
    assert!(sim.execute(A, order.clone()).is_err());
    sim.execute(
        A,
        Command::BuildTunnel {
            engineer,
            mountain: plot(3),
        },
    )
    .unwrap();
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_cross_tunnel(unit, plot(7))
    );
    sim.execute(A, order).unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.plot, plot(7));
    assert!(u.movement.is_zero());
}

#[test]
fn canals_bridges_and_pillaged_forts_change_directed_steps() {
    let (r, ids) = stock_rules();
    let (sim, (ship, unit, canal)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        let foreign = found(w, B, 16);
        w.set_war(A, B, true);
        for x in [4, 6, 10] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.claim_plot_for_city(city, plot(5));
        let kind = r
            .districts
            .iter()
            .find(|d| d.role == c6_rules::DistrictRole::Canal)
            .unwrap()
            .kind;
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            c6_state::ProductionItem::District {
                kind,
                plot: plot(5),
            },
        );
        let bridge = r.wonders.iter().find(|d| d.bridge).unwrap().kind;
        w.claim_plot_for_city(city, plot(10));
        w.complete_wonder(bridge, city, plot(10));
        w.claim_plot_for_city(foreign, plot(11));
        w.set_improvement(plot(11), ids.fort);
        (
            spawn(w, A, ids.galley, 4),
            spawn(w, A, ids.warrior, 9),
            w.state().board().district(plot(5)).unwrap(),
        )
    });
    assert!(prepare_step(r, sim.state(), sim.runtime(), A, ship, plot(5)).is_ok());
    let mut navigation = SimRuntime::rebuild(sim.state());
    let path = route(
        r,
        sim.state(),
        &mut navigation,
        ship,
        plot(6),
        NavView::Actual,
        50,
    )
    .unwrap();
    assert_eq!(path.len(), 2);
    assert_eq!(path[0].plot, plot(5));
    let bridge = route(
        r,
        sim.state(),
        &mut navigation,
        unit,
        plot(10),
        NavView::Actual,
        50,
    )
    .unwrap();
    assert!(!bridge[0].embarked && bridge[0].remaining.is_zero());
    navigation.verify_navigation(r, sim.state()).unwrap();
    let step = prepare_step(r, sim.state(), sim.runtime(), A, unit, plot(10)).unwrap();
    assert_eq!(step.cost, MovementPoints::HALF);
    assert!(step.triggers_zoc && !step.next_embarked);
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.edit_district(canal, |d| d.pillaged = true);
    w.set_improvement_pillaged(plot(11), true);
    navigation.sync_spatial(&state, &mut log);
    assert!(
        route(
            r,
            &state,
            &mut navigation,
            ship,
            plot(6),
            NavView::Actual,
            50
        )
        .is_none()
    );
    let bridge = route(
        r,
        &state,
        &mut navigation,
        unit,
        plot(10),
        NavView::Actual,
        50,
    )
    .unwrap();
    assert_eq!(bridge[0].remaining.q8(), 384);
    navigation.verify_navigation(r, &state).unwrap();
    assert!(prepare_step(r, &state, sim.runtime(), A, ship, plot(5)).is_err());
    assert!(
        !prepare_step(r, &state, sim.runtime(), A, unit, plot(10))
            .unwrap()
            .triggers_zoc
    );
}
