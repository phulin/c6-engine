use super::*;
use c6_ai::NpcDriver;
use c6_core::Rng;

fn town(x: u32, setup: impl FnOnce(&mut WorldMut<'_>, CityId)) -> (Simulator, UnitId) {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 10);
            w.set_active_player(C);
            setup(w, city);
            spawn(w, C, stock_rules().1.builder, x)
        },
    )
}

fn step(sim: &mut Simulator, ai: &mut NpcDriver) -> Command {
    for _ in 0..12 {
        let v = PlayerView::from_simulator(sim, C).unwrap();
        let cmd = ai.choose_command(&v, &mut Rng::from_seed(19));
        if cmd == Command::EndTurn {
            return cmd;
        }
        sim.execute(C, cmd.clone()).unwrap();
        if matches!(cmd, Command::Movement(_) | Command::Unit(_)) {
            return cmd;
        }
    }
    panic!("worker did not complete its activation")
}

#[test]
fn city_state_worker_values_luxury_over_an_empty_farm_and_resumes_on_arrival() {
    let ids = stock_rules().1;
    let (mut sim, builder) = town(10, |w, _| {
        w.set_resource(plot(11), ids.silk);
        w.player_mut(C).unwrap().insert_tech(ids.irrigation);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(v.worker_improvements_at(plot(11)), [ids.plantation]);
    assert!(v.worker_improvements_at(plot(2)).is_empty());
    let mut ai = NpcDriver::new();
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Movement(MovementOrder::MoveUnit {
            unit: builder,
            to: plot(11)
        })
    );
    let mut resumed = NpcDriver::from_state(ai.state().clone());
    let mut restored = Simulator::from_snapshot(sim.state().clone());
    let action = step(&mut sim, &mut ai);
    assert_eq!(
        action,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ids.plantation
        })
    );
    assert_eq!(action, step(&mut restored, &mut resumed));
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 2);
}

#[test]
fn city_state_worker_repairs_instead_of_buying_an_equal_yield_with_a_charge() {
    let ids = stock_rules().1;
    let (mut sim, builder) = town(9, |w, _| {
        w.set_improvement(plot(9), ids.farm);
        w.set_improvement_pillaged(plot(9), true);
    });
    assert_eq!(
        step(&mut sim, &mut NpcDriver::new()),
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::RepairImprovement
        })
    );
    assert!(!sim.state().board().is_improvement_pillaged(plot(9)));
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
}

#[test]
fn city_state_worker_flees_to_defended_city_before_work() {
    let ids = stock_rules().1;
    let (mut sim, builder) = town(9, |w, city| {
        w.set_war(A, C, true);
        // All reachable stops are owned. A farther neutral stop can
        // otherwise displace the city in the final distance comparison.
        for p in w
            .state()
            .board()
            .geometry()
            .neighborhood(plot(9), 2)
            .collect::<Vec<_>>()
        {
            w.claim_plot_for_city(city, p);
        }
        spawn(w, A, ids.warrior, 8);
        w.set_improvement(plot(9), ids.farm);
        w.set_improvement_pillaged(plot(9), true);
    });
    let mut ai = NpcDriver::new();
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Movement(MovementOrder::MoveUnit {
            unit: builder,
            to: plot(10)
        })
    );
    assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    assert!(sim.state().board().is_improvement_pillaged(plot(9)));
}

#[test]
fn city_state_worker_outside_ring_grab_requires_owned_rare_resource_and_marks_complete() {
    let ids = stock_rules().1;
    for (resource, expected) in [(ids.silk, true), (ids.cattle, false)] {
        let (mut sim, builder) = town(13, |w, city| {
            for p in w
                .state()
                .board()
                .geometry()
                .city_plots(plot(10))
                .collect::<Vec<_>>()
            {
                if w.state().board().city_owner(p) == Some(city) && p != plot(10) {
                    w.set_improvement(p, ids.farm)
                }
            }
            w.claim_plot_for_city(city, plot(14));
            w.set_resource(plot(14), resource);
            w.player_mut(C).unwrap().insert_tech(ids.irrigation);
            w.player_mut(C).unwrap().insert_tech(ids.animal_husbandry);
        });
        let mut ai = NpcDriver::new();
        if expected {
            assert_eq!(
                step(&mut sim, &mut ai),
                Command::Movement(MovementOrder::MoveUnit {
                    unit: builder,
                    to: plot(14)
                })
            );
            assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
        }
        assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    }
}
