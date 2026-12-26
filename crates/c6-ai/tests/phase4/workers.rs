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

fn fill_town(w: &mut WorldMut<'_>, city: CityId, except: PlotId) {
    for p in w
        .state()
        .board()
        .geometry()
        .city_plots(plot(10))
        .collect::<Vec<_>>()
    {
        if p != plot(10) && p != except && w.state().board().city_owner(p) == Some(city) {
            w.set_improvement(p, stock_rules().1.farm)
        }
    }
}

fn resume(
    sim: &Simulator,
    actor: PlayerId,
    units: &[UnitId],
    edit: impl FnOnce(&mut WorldMut<'_>),
) -> Simulator {
    let mut state = sim.state().clone();
    let mut changes = DeltaLog::new();
    let mut w = state.world_mut(&mut changes);
    w.set_active_player(actor);
    w.set_turn(sim.state().turn() + 1);
    for &id in units {
        w.edit_unit(id, |unit| {
            unit.movement = unit.movement_start;
            unit.acted_this_turn = false;
            unit.has_moved = false;
        });
    }
    edit(&mut w);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

#[test]
fn city_state_worker_clears_one_blocker_then_builds_after_snapshot_and_turn_change() {
    use c6_sim::BuilderAction::*;
    let ids = stock_rules().1;
    for (action, final_kind, charges) in [
        (RemoveFeature, ids.farm, 2),
        (HarvestResource, ids.farm, 2),
        (RemoveImprovement, ids.plantation, 3),
    ] {
        let (mut sim, builder) = town(11, |w, c| {
            fill_town(w, c, plot(11));
            match action {
                RemoveFeature => {
                    w.set_feature(plot(11), c6_rules::Feature::Woods);
                    w.player_mut(C).unwrap().insert_tech(ids.mining);
                }
                HarvestResource => {
                    w.set_resource(plot(11), ids.stone);
                    w.player_mut(C).unwrap().insert_tech(ids.masonry);
                }
                RemoveImprovement => {
                    w.set_improvement(plot(11), ids.farm);
                    w.set_resource(plot(11), ids.silk);
                    w.player_mut(C).unwrap().insert_tech(ids.irrigation);
                }
                _ => unreachable!(),
            }
        });
        let mut ai = NpcDriver::new();
        assert_eq!(
            step(&mut sim, &mut ai),
            Command::Unit(UnitOrder::BuilderAction { builder, action })
        );
        assert_eq!(sim.state().units().get(builder).unwrap().charges, charges);
        let mut next = resume(&sim, C, &[builder], |w| {
            // A more valuable site appearing next turn must not discard a valid reservation.
            w.set_improvement(plot(9), c6_core::ImprovementKind::NONE);
            w.set_resource(plot(9), ids.silk);
            w.player_mut(C).unwrap().insert_tech(ids.irrigation);
        });
        let mut restored = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
        assert_eq!(
            step(&mut next, &mut restored),
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: final_kind
            })
        );
        assert_eq!(next.state().board().improvement(plot(11)), Some(final_kind));
    }
}

#[test]
fn city_state_worker_nearest_builder_reserves_one_city_goal_and_rechecks_changed_sites() {
    let ids = stock_rules().1;
    let mut far = UnitId::NONE;
    let (mut sim, near) = town(10, |w, _| {
        far = spawn(w, C, ids.builder, 9);
        w.set_resource(plot(11), ids.silk);
        w.player_mut(C).unwrap().insert_tech(ids.irrigation);
    });
    let mut ai = NpcDriver::new();
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Movement(MovementOrder::MoveUnit {
            unit: near,
            to: plot(11)
        })
    );
    let mut invalidated = resume(&sim, C, &[near, far], |w| {
        w.set_improvement(plot(11), ids.plantation);
        w.set_resource(plot(9), ids.silk);
    });
    let mut changed = ai.clone();
    assert_eq!(
        step(&mut invalidated, &mut changed),
        Command::Unit(UnitOrder::ImproveTile {
            builder: far,
            improvement: ids.plantation
        })
    );
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Unit(UnitOrder::ImproveTile {
            builder: near,
            improvement: ids.plantation
        })
    );
    assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    assert_eq!(sim.state().units().get(far).unwrap().plot, plot(9));
}

#[test]
fn city_state_worker_flood_and_eruption_recurrence_limit_improvement_lifetime() {
    let (sim, _) = town(10, |w, _| {
        w.set_feature(plot(9), c6_rules::Feature::Floodplains);
        w.set_floodplain(plot(9), 7, 0);
        w.set_feature(plot(12), c6_rules::Feature::Volcano);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    // Standard intensity, 200 expected turns. Flooding combines 1.5
    // major and 1 severe event. Volcanoes include minor eruptions too.
    assert_eq!(v.improvement_horizon(plot(9), 100), Some(80));
    assert_eq!(v.improvement_horizon(plot(11), 100), Some(25));
    assert_eq!(v.improvement_horizon(plot(11), 10), Some(10));
    assert_eq!(v.improvement_horizon(plot(2), 100), None);
}

#[test]
fn city_state_worker_reservations_survive_other_minor_seats() {
    let ids = stock_rules().1;
    let (mut sim, (first, second)) = scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::CityState,
        ],
        |w| {
            let d = PlayerId::new(3);
            found(w, A, 2);
            found(w, B, 22);
            let city = found(w, C, 10);
            found(w, d, 16);
            w.set_active_player(C);
            fill_town(w, city, plot(11));
            w.set_feature(plot(11), c6_rules::Feature::Woods);
            w.player_mut(C).unwrap().insert_tech(ids.mining);
            w.set_improvement(plot(17), ids.farm);
            w.set_improvement_pillaged(plot(17), true);
            (spawn(w, C, ids.builder, 11), spawn(w, d, ids.builder, 17))
        },
    );
    let mut ai = NpcDriver::new();
    assert!(matches!(
        step(&mut sim, &mut ai),
        Command::Unit(UnitOrder::BuilderAction {
            action: c6_sim::BuilderAction::RemoveFeature,
            ..
        })
    ));
    let d = PlayerId::new(3);
    let mut other = resume(&sim, d, &[second], |_| {});
    for _ in 0..12 {
        let cmd = ai.choose_command(
            &PlayerView::from_simulator(&other, d).unwrap(),
            &mut Rng::from_seed(19),
        );
        if cmd == Command::EndTurn {
            break;
        }
        other.execute(d, cmd).unwrap();
    }
    assert!(!other.state().board().is_improvement_pillaged(plot(17)));
    let mut again = resume(&other, C, &[first], |w| {
        w.set_improvement_pillaged(plot(9), true);
    });
    assert_eq!(
        step(&mut again, &mut ai),
        Command::Unit(UnitOrder::ImproveTile {
            builder: first,
            improvement: ids.farm
        })
    );
}
