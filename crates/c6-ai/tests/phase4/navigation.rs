use super::*;
use MovementPoints as Mp;
use c6_core::{Direction, EntityId, RouteTier};
use c6_core::{ImprovementKind, UnitKind};
use c6_rules::Feature;
use c6_sim::MovementOrder;
use c6_sim::movement::{self, NavView, route, tactical_reach};

fn corridor(w: &mut WorldMut<'_>) {
    for x in 0..24 {
        for y in [2, 4] {
            w.set_terrain(PlotId::new(y * 24 + x), Terrain::Mountain, false);
        }
    }
}

#[test]
fn turn_boundaries_minimum_move_friendly_transit_and_zoc() {
    let r = stock_rules();
    let (sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        w.set_terrain(plot(5), Terrain::Grassland, true);
        w.set_feature(plot(5), Feature::Woods);
        spawn(w, A, UnitKind::Warrior, 6);
        spawn(w, A, UnitKind::Warrior, 3)
    });
    let mut rt = SimRuntime::rebuild(sim.state());
    let path = route(r, sim.state(), &mut rt, u, plot(7), NavView::Actual, 100).unwrap();
    assert_eq!(
        path.iter()
            .map(|a| (a.turn, a.remaining.q8(), a.can_stop))
            .collect::<Vec<_>>(),
        [(0, 256, true), (1, 0, true), (2, 256, false), (2, 0, true)]
    );
    assert!(route(r, sim.state(), &mut rt, u, plot(6), NavView::Actual, 100).is_none());
    let mut s = sim.snapshot();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    w.set_war(A, B, true);
    let enemy = spawn(&mut w, B, UnitKind::Warrior, 8);
    w.edit_unit(u, |u| {
        u.movement = Mp::ONE;
        u.has_moved = true;
    });
    w.set_terrain(plot(5), Terrain::Grassland, false);
    w.set_feature(plot(5), Feature::None);
    rt = c6_sim::SimRuntime::rebuild(&s);
    let path = route(r, &s, &mut rt, u, plot(7), NavView::Actual, 100).unwrap();
    assert_eq!(
        path.iter().map(|a| a.turn).collect::<Vec<_>>(),
        [0, 1, 2, 2]
    );
    let mut w = s.world_mut(&mut log);
    w.move_unit(enemy, plot(4));
    rt = c6_sim::SimRuntime::rebuild(&s);
    assert!(route(r, &s, &mut rt, u, plot(7), NavView::Actual, 100).is_none());
    rt.verify_matches_rebuild(&s).unwrap();
}

#[test]
fn observed_search_uses_live_terrain_but_does_not_see_hidden_units() {
    let r = stock_rules();
    let (sim, u) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        w.set_war(A, B, true);
        w.set_river(plot(4), Direction::East);
        spawn(w, A, UnitKind::Warrior, 3)
    });
    let mut s = sim.snapshot();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    for i in 3..8 {
        let m = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, plot(i));
        w.remember_plot(A, plot(i), m);
    }
    w.update_player_sight(A, |p, _, _| {
        p.visible.clear();
        p.visible.insert(plot(3).index());
    });
    w.set_terrain(plot(6), Terrain::Mountain, false);
    spawn(&mut w, B, UnitKind::Warrior, 5);
    let s: GameState = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    let mut rt = SimRuntime::rebuild(&s);
    for _ in 0..2 {
        let path = route(r, &s, &mut rt, u, plot(7), NavView::Observed(A), 100).unwrap();
        assert_eq!(
            path.iter().map(|a| a.turn).collect::<Vec<_>>(),
            [0, 1, 2, 2]
        );
        assert!(route(r, &s, &mut rt, u, plot(8), NavView::Observed(A), 100).is_none());
        assert!(route(r, &s, &mut rt, u, plot(7), NavView::Actual, 100).is_none());
    }
}

#[test]
fn zoc_reprojects_across_diplomacy_rivers_and_nonspatial_unit_edits() {
    let r = stock_rules();
    let (sim, (u, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        (
            spawn(w, A, UnitKind::Warrior, 3),
            spawn(w, B, UnitKind::Warrior, 5),
        )
    });
    let mut s = sim.snapshot();
    let mut log = SimRuntime::live(&s, r);
    let check = |s: &GameState, rt: &mut c6_sim::SimRuntime, expected: Mp| {
        rt.verify_matches_rebuild(s).unwrap();
        let p =
            movement::prepare_step(c6_sim::World::from_parts(r, s, &rt), A, u, plot(4)).unwrap();
        let reached = tactical_reach(r, s, rt, u, NavView::Actual, 1)
            .iter()
            .find(|a| a.plot == plot(4))
            .unwrap();
        assert_eq!(reached.remaining, expected);
        assert_eq!(p.triggers_zoc, expected.is_zero());
    };
    check(&s, &mut log, Mp::ONE);
    s.world_mut(&mut log).set_war(A, B, true);
    check(&s, &mut log, Mp::ZERO);
    s.world_mut(&mut log)
        .edit_unit(enemy, |e| e.embarked = true);
    check(&s, &mut log, Mp::ONE);
    s.world_mut(&mut log)
        .edit_unit(enemy, |e| e.embarked = false);
    check(&s, &mut log, Mp::ZERO);
    s.world_mut(&mut log).set_river(plot(4), Direction::East);
    check(&s, &mut log, Mp::ONE);
}

// Independent enumeration of every legal (tile, turn, quarter MP) on land.
// Explicit waiting, no heuristic, no dominance pruning, no cached edges.
fn enumerate(sim: &Simulator, id: UnitId, turns: usize) -> Vec<Option<(u32, Mp)>> {
    let s = sim.state();
    let u = s.units().get(id).unwrap();
    let mp = u.movement.quarters() as usize;
    let n = s.board().plot_count();
    let mut seen = vec![false; turns * n * (mp + 1)];
    let mut best = vec![None; n];
    let mut stack = vec![(u.plot, 0, u.movement)];
    while let Some((p, t, rem)) = stack.pop() {
        let i = (t * n + p.index()) * (mp + 1) + rem.quarters() as usize;
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let conflict = sim.runtime().units_at(p).any(|other| other != id);
        if !conflict {
            let slot = &mut best[p.index()];
            if slot.is_none_or(|(turn, left)| {
                (t as u32, std::cmp::Reverse(rem)) < (turn, std::cmp::Reverse(left))
            }) {
                *slot = Some((t as u32, rem));
            }
            if t + 1 < turns {
                stack.push((p, t + 1, u.movement));
            }
        }
        if rem.is_zero() {
            continue;
        }
        for to in s.board().geometry().neighbors_raw(p) {
            if to.is_none() {
                continue;
            }
            let Ok(step) = movement::evaluate_step(
                c6_sim::World::from_parts(sim.rules(), s, sim.runtime()),
                id,
                p,
                to,
                false,
                true,
            ) else {
                continue;
            };
            if rem.can_enter(step.cost, u.movement) {
                stack.push((
                    to,
                    t,
                    if step.triggers_zoc {
                        Mp::ZERO
                    } else {
                        rem - step.cost
                    },
                ));
            }
        }
    }
    best[u.plot.index()] = None;
    best
}

#[test]
fn dial_and_astar_match_exhaustive_turn_states_on_mixed_maps() {
    let r = stock_rules();
    for seed in 0..6 {
        let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_war(A, B, true);
            let mut rng = seed + 13u32;
            for i in 0..192 {
                let p = PlotId::new(i);
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                if i % 24 > 14 || rng % 17 == 0 && ![plot(4), plot(6), plot(10)].contains(&p) {
                    w.set_terrain(p, Terrain::Mountain, false);
                } else {
                    if rng % 5 == 0 {
                        w.set_feature(p, Feature::Woods);
                    }
                    if rng % 7 == 0 {
                        w.set_terrain(p, Terrain::Grassland, true);
                    }
                    if seed > 0 && rng % 3 != 0 {
                        w.set_route(
                            p,
                            [
                                RouteTier::Industrial,
                                RouteTier::Modern,
                                RouteTier::Railroad,
                            ][seed as usize % 3],
                        );
                    }
                }
            }
            spawn(w, B, UnitKind::Warrior, 10);
            spawn(w, A, UnitKind::Warrior, 6);
            spawn(w, A, UnitKind::Warrior, 4)
        });
        let mut rt = SimRuntime::rebuild(sim.state());
        let best = enumerate(&sim, id, 7);
        for turns in [1, 2] {
            let reach = tactical_reach(r, sim.state(), &mut rt, id, NavView::Actual, turns);
            let mut observed = vec![None; best.len()];
            for a in reach {
                assert!(
                    observed[a.plot.index()]
                        .replace((a.turn, a.remaining))
                        .is_none()
                );
            }
            for (i, &b) in best.iter().enumerate() {
                assert_eq!(
                    observed[i],
                    b.filter(|(t, _)| *t < turns as u32),
                    "seed {seed}, plot {i}"
                );
            }
        }
        for (i, &b) in best.iter().enumerate() {
            if b.is_none() {
                continue;
            }
            let path = route(
                r,
                sim.state(),
                &mut rt,
                id,
                PlotId::from_index(i),
                NavView::Actual,
                2000,
            )
            .unwrap();
            assert_eq!(
                path.last().map(|a| (a.turn, a.remaining)),
                b,
                "seed {seed}, plot {i}"
            );
        }
    }
}

#[test]
fn queued_moves_cross_stacks_and_resume_a_saved_route() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 19);
        spawn(w, A, UnitKind::Warrior, 4);
        spawn(w, A, UnitKind::Warrior, 3)
    });
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveTo {
            unit,
            destination: plot(7),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(5));
    let saved = serde_json::to_value(sim.state()).unwrap();
    assert_eq!(saved["waypoints"][0][1].as_array().unwrap().len(), 2);
    let mut restored = Simulator::from_snapshot(serde_json::from_value(saved.clone()).unwrap())
        .with_runtime_verification(true);
    for host in [&mut sim, &mut restored] {
        host.execute(A, Command::EndTurn).unwrap();
        host.execute(B, Command::EndTurn).unwrap();
        let u = host.state().units().get(unit).unwrap();
        assert_eq!(u.plot, plot(7));
        assert_eq!(u.standing_order, StandingOrder::None);
        assert!(
            serde_json::to_value(host.state())
                .unwrap()
                .get("waypoints")
                .is_some_and(|v| v == &serde_json::json!([]))
        );
    }
    assert_eq!(sim.state(), restored.state());

    // A peaceful foreign primary unit occupies every formation
    // slot for stopping, but permits transit. A defender at war blocks it.
    for hostile in [false, true] {
        let mut s: GameState = serde_json::from_value(saved.clone()).unwrap();
        let mut log = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut log);
        let other = spawn(&mut w, B, UnitKind::Warrior, 6);
        w.set_met(A, B);
        w.set_war(A, B, hostile);
        let mut branch = Simulator::from_snapshot(s).with_runtime_verification(true);
        branch.execute(A, Command::EndTurn).unwrap();
        branch.execute(B, Command::EndTurn).unwrap();
        let u = branch.state().units().get(unit).unwrap();
        assert_eq!(u.plot, plot(if hostile { 5 } else { 7 }));
        assert_eq!(branch.state().units().get(other).unwrap().hp, 100);
    }
}

#[test]
fn tunnel_path_is_executable_and_disappears_after_pillaging() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        found(w, A, 2);
        found(w, B, 19);
        for x in 3..=6 {
            w.set_terrain(plot(x), Terrain::Mountain, false);
        }
        for x in [3, 6] {
            w.set_improvement(plot(x), ImprovementKind::MountainTunnel);
        }
        for x in 2..=7 {
            let m = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, plot(x));
            w.remember_plot(A, plot(x), m);
        }
        spawn(w, A, UnitKind::Warrior, 2)
    });
    let mut rt = SimRuntime::rebuild(sim.state());
    let path = route(r, sim.state(), &mut rt, unit, plot(7), NavView::Actual, 100).unwrap();
    assert_eq!(path.len(), 1);
    assert!(path[0].tunnel);
    bounds::compare(&sim, unit);
    assert!(path[0].remaining.is_zero());
    let mut state = sim.snapshot();
    let mut log = c6_sim::SimRuntime::setup();
    state
        .world_mut(&mut log)
        .set_improvement_pillaged(plot(6), true);
    rt = c6_sim::SimRuntime::rebuild(&state);
    assert!(route(r, &state, &mut rt, unit, plot(7), NavView::Actual, 100).is_none());
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveTo {
            unit,
            destination: plot(7),
        }),
    )
    .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.plot, plot(7));
    assert_eq!(u.standing_order, StandingOrder::None);
}

#[test]
fn observed_queries_intersect_reach_and_count_each_visible_attacker_once() {
    let (sim, (unit, enemy, hidden)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_war(A, B, true);
        (
            spawn(w, A, UnitKind::Archer, 4),
            spawn(w, B, UnitKind::Archer, 6),
            spawn(w, B, UnitKind::Archer, 7),
        )
    });
    let before = sim.snapshot();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.is_visible(plot(6)));
    assert!(!view.is_visible(plot(7)));
    let mut spatial = view.spatial_queries();
    assert!(spatial.reach(enemy, 1).is_empty());
    assert!(spatial.route(hidden, plot(4)).is_none());
    assert!(spatial.route(unit, plot(7)).is_none());
    let frontier = spatial.frontier(unit).unwrap();
    let p = frontier.last().unwrap().plot;
    assert!(view.is_discovered(p));
    assert!(
        view.neighbors(p)
            .into_iter()
            .any(|n| n.is_some() && !view.is_discovered(n))
    );
    let origins = spatial.attack_origins(unit, AttackMode::Ranged, plot(6), 1);
    assert!(origins.contains(&plot(4)));
    assert!(origins.contains(&plot(5)));
    assert!(!origins.contains(&plot(3)));
    assert!(!origins.contains(&plot(6)));
    assert!(
        spatial
            .attack_origins(unit, AttackMode::Ranged, plot(7), 1)
            .is_empty()
    );
    assert_eq!(spatial.danger()[plot(5).index()], 1);
    assert_eq!(spatial.danger()[plot(7).index()], 0);
    assert!(
        spatial
            .attack_origins(unit, AttackMode::Ranged, plot(6), 1)
            .contains(&plot(4))
    );
    assert_eq!(sim.state(), &before);
}

#[test]
fn river_movement_capability_and_zoc_are_independent() {
    let r = stock_rules();
    let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        w.set_river(plot(3), Direction::East);
        w.set_route(plot(3), RouteTier::Ancient);
        w.set_route(plot(4), RouteTier::Ancient);
        spawn(w, A, UnitKind::Warrior, 3)
    });
    let mut custom = (**r).clone();
    custom.rules.units[UnitKind::Warrior.index()]
        .flags
        .ignores_rivers = true;
    let mut rt = SimRuntime::rebuild(sim.state());
    for (rules, cost) in [(r.as_ref(), 3), (&custom, 1)] {
        let step = movement::prepare_step(
            c6_sim::World::from_parts(rules, sim.state(), &rt),
            A,
            id,
            plot(4),
        )
        .unwrap();
        assert_eq!(step.cost, Mp::from_whole(cost));
        let path = route(
            rules,
            sim.state(),
            &mut rt,
            id,
            plot(5),
            NavView::Actual,
            50,
        )
        .unwrap();
        assert_eq!(path[1].turn, if cost == 3 { 1 } else { 0 });
    }
}

#[test]
fn replanning_after_a_surprise_obstacle_cannot_see_a_distant_barrier() {
    let travel = |barrier| {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 20);
            w.set_terrain(plot(6), Terrain::Mountain, false);
            if barrier {
                for y in 0..8 {
                    w.set_terrain(PlotId::new(y * 24 + 12), Terrain::Mountain, false);
                }
            }
            spawn(w, A, UnitKind::Horseman, 3)
        });
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveTo {
                unit,
                destination: plot(15),
            }),
        )
        .unwrap();
        let u = sim.state().units().get(unit).unwrap();
        assert_ne!(u.plot, plot(6));
        assert!(u.movement.is_zero());
        assert!(matches!(u.standing_order, StandingOrder::MoveTo { .. }));
        (
            u.plot,
            serde_json::to_value(sim.state()).unwrap()["waypoints"].clone(),
        )
    };
    assert_eq!(travel(false), travel(true));
}

#[test]
fn move_to_stops_at_new_enemy_and_clears_the_route() {
    for stacked in [false, true] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            corridor(w);
            found(w, A, 1);
            found(w, B, 20);
            w.set_war(A, B, true);
            spawn(w, B, UnitKind::Warrior, if stacked { 8 } else { 6 });
            if stacked {
                spawn(w, A, UnitKind::Warrior, 5);
            }
            spawn(w, A, UnitKind::Horseman, 3)
        });
        // Only the newly revealed enemy interrupts. A unit seen by a
        // stationary ally before this order does not.
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveTo {
                unit,
                destination: plot(10),
            }),
        )
        .unwrap();
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!(u.plot, plot(if stacked { 6 } else { 4 }));
        assert_eq!(u.standing_order, StandingOrder::None);
        assert!(u.movement > Mp::ZERO);
        assert!(
            serde_json::to_value(sim.state())
                .unwrap()
                .get("waypoints")
                .is_some_and(|v| v == &serde_json::json!([]))
        );
    }
}

#[test]
fn moving_into_a_stationary_observers_longer_sight_establishes_contact() {
    let r = stock_rules();
    let spyglass = r
        .promotions
        .iter()
        .find(|p| p.key == "spyglass")
        .unwrap()
        .kind;
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 18);
        let observer = spawn(w, B, UnitKind::Scout, 8);
        w.edit_unit(observer, |u| {
            u.promotions.insert(spyglass.index());
        });
        spawn(w, A, UnitKind::Scout, 3)
    });
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(4) }),
    )
    .unwrap();
    assert!(!sim.state().diplomacy().has_met(A, B));
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(5) }),
    )
    .unwrap();
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(8))
    );
    assert!(sim.state().diplomacy().has_met(A, B));
    assert!(sim.state().diplomacy().has_met(B, A));
}

#[test]
fn distant_tunnel_does_not_destroy_the_astar_bound_on_an_isolated_plain() {
    let r = stock_rules();
    let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        for y in 0..8 {
            w.set_terrain(PlotId::new(y * 24 + 9), Terrain::Mountain, false);
        }
        for x in 3..=6 {
            w.set_terrain(plot(x), Terrain::Mountain, false);
            if x == 3 || x == 6 {
                w.set_improvement(plot(x), ImprovementKind::MountainTunnel);
            }
        }
        spawn(w, A, UnitKind::Warrior, 2);
        spawn(w, A, UnitKind::Warrior, 7);
        spawn(w, A, UnitKind::Warrior, 11)
    });
    let mut rt = SimRuntime::rebuild(sim.state());
    let path = route(r, sim.state(), &mut rt, unit, plot(21), NavView::Actual, 16).unwrap();
    assert_eq!(path.len(), 10);
    rt.verify_navigation(r, sim.state()).unwrap();
    assert!(
        route(
            r,
            sim.state(),
            &mut rt,
            unit,
            plot(1),
            NavView::Actual,
            usize::MAX
        )
        .is_none()
    );
}

#[test]
fn escort_transit_is_atomic_when_only_the_lead_can_pay_the_second_edge() {
    for hill in [false, true] {
        let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
            corridor(w);
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 19);
            w.set_terrain(plot(5), Terrain::Grassland, hill);
            spawn(w, A, UnitKind::Warrior, 4);
            let guard = spawn(w, A, UnitKind::Horseman, 3);
            let charge = spawn(w, A, UnitKind::Builder, 3);
            w.link_escort(guard, charge);
            // Simulate an asymmetric remaining allowance after a restore.
            w.edit_unit(guard, |u| {
                u.movement = Mp::from_whole(4);
                u.movement_start = u.movement;
            });
            (guard, charge)
        });
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveTo {
                unit: guard,
                destination: plot(5),
            }),
        )
        .unwrap();
        for id in [guard, charge] {
            assert_eq!(
                sim.state().units().get(id).unwrap().plot,
                plot(if hill { 3 } else { 5 })
            );
        }
    }
}

#[test]
fn already_visible_enemy_does_not_interrupt_a_new_order() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        corridor(w);
        found(w, A, 1);
        found(w, B, 19);
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Warrior, 8);
        spawn(w, A, UnitKind::Builder, 7);
        spawn(w, A, UnitKind::Horseman, 3)
    });
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveTo {
            unit,
            destination: plot(7),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(7));
}

#[test]
fn move_via_uses_the_supplied_transit_leg_and_replans_a_blocked_one() {
    for blocked in [false, true] {
        let (mut sim, (unit, via)) = scenario(&[PlayerKind::Major; 2], |w| {
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 19);
            let via = w
                .state()
                .board()
                .geometry()
                .neighbor(plot(3), Direction::NorthEast)
                .unwrap();
            if blocked {
                w.set_terrain(via, Terrain::Mountain, false);
            } else {
                let friend = spawn(w, A, UnitKind::Warrior, 8);
                w.move_unit(friend, via);
            }
            (spawn(w, A, UnitKind::Warrior, 3), via)
        });
        let order = |p| {
            Command::Movement(MovementOrder::MoveVia {
                unit,
                via: vec![p],
                destination: plot(4),
            })
        };
        assert!(sim.validate(A, &order(PlotId::NONE)).is_err());
        assert!(sim.validate(B, &order(via)).is_err());
        let report = sim.execute(A, order(via)).unwrap();
        let visited = report
            .events
            .iter()
            .filter_map(|e| match e {
                GameEvent::UnitMoved { to, .. } => Some(*to),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(
            visited,
            if blocked {
                vec![plot(4)]
            } else {
                vec![via, plot(4)]
            }
        );
        assert_eq!(
            sim.state().units().get(unit).unwrap().standing_order,
            StandingOrder::None
        );
    }
}

#[test]
fn recycled_query_buffers_forget_terrain_occupants_and_threats_across_views() {
    let mut scratch = movement::SpatialScratch::default();
    for mountain in [true, false, true] {
        let (sim, units) = scenario(&[PlayerKind::Major; 3], |w| {
            w.set_war(A, B, true);
            w.set_war(A, C, true);
            if mountain {
                w.set_terrain(plot(7), Terrain::Mountain, false);
            }
            let units = [
                spawn(w, A, UnitKind::Archer, 4),
                spawn(w, B, UnitKind::Warrior, 6),
                spawn(w, C, UnitKind::Archer, 2),
            ];
            spawn(w, B, UnitKind::Warrior, 3);
            for i in 0..192 {
                let p = PlotId::new(i);
                if i % 24 < 10 {
                    let m = c6_sim::visibility::snapshot_plot_for_player(
                        stock_rules(),
                        w.state(),
                        A,
                        p,
                    );
                    w.remember_plot(A, p, m);
                }
            }
            units
        });
        for actor in [A, B, C, A] {
            let view = PlayerView::from_simulator(&sim, actor).unwrap();
            let unit = units[actor.index()];
            let mut fresh = view.spatial_queries();
            let mut reuse = view.spatial_queries_with_scratch(scratch);
            assert!(reuse.take_path_to(unit, plot(5)).is_none());
            let local = reuse.take_movement_danger();
            for (id, u) in view.owned_units().filter(|(_, u)| !u.movement.is_zero()) {
                let expected = fresh.next_turn_danger();
                assert_eq!(local[u.plot.index()], expected[u.plot.index()]);
                for a in reuse.reach(id, 1) {
                    assert_eq!(local[a.plot.index()], expected[a.plot.index()]);
                }
            }
            let danger = reuse.take_next_turn_danger();
            assert_eq!(danger, fresh.next_turn_danger());
            assert_eq!(reuse.frontier(unit), fresh.frontier(unit));
            assert_eq!(reuse.route(unit, plot(8)), fresh.route(unit, plot(8)));
            assert_eq!(reuse.reach(unit, 2), fresh.reach(unit, 2));
            assert_eq!(reuse.danger(), fresh.danger());
            scratch = reuse.into_scratch(Some(danger));
        }
    }
}

#[test]
fn single_destination_matches_step_iteration_even_at_a_clipped_edge() {
    let (sim, (a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
        let a = spawn(w, A, UnitKind::Warrior, 1);
        w.move_unit(a, PlotId::new(0));
        let b = spawn(w, B, UnitKind::Warrior, 3);
        w.set_terrain(PlotId::new(1), Terrain::Mountain, false);
        (a, b)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let legal = v.legal_step_moves(a);
    assert!(!legal.is_empty());
    for p in (0..v.plot_count())
        .map(PlotId::from_index)
        .chain([PlotId::NONE])
    {
        assert_eq!(v.can_step(a, p), legal.contains(&p));
        assert!(!v.can_step(b, p));
    }
}

#[test]
fn naval_approach_through_a_city_requires_entry_rights_and_allows_friendly_transit() {
    let r = stock_rules();
    for hostile in [false, true] {
        let (sim, ship) = scenario(&[PlayerKind::Major; 2], |w| {
            for x in [3, 4, 6] {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            w.set_feature(plot(6), Feature::Lake);
            found(w, if hostile { B } else { A }, 5);
            w.set_war(A, B, true);
            if !hostile {
                spawn(w, A, UnitKind::Galley, 5);
            }
            spawn(w, A, UnitKind::Galley, 3)
        });
        let mut rt = SimRuntime::rebuild(sim.state());
        let path = route(r, sim.state(), &mut rt, ship, plot(6), NavView::Actual, 100);
        if hostile {
            assert!(path.is_none());
        } else {
            let path = path.unwrap();
            assert_eq!(path.last().unwrap().plot, plot(6));
            assert!(!path.iter().find(|a| a.plot == plot(5)).unwrap().can_stop);
        }
    }
}

#[test]
fn selected_danger_matches_full_reach_with_remote_and_connected_discounted_routes() {
    let r = stock_rules();
    for tier in [
        RouteTier::Industrial,
        RouteTier::Modern,
        RouteTier::Railroad,
    ] {
        for (first, last) in [(19, 23), (2, 11), (6, 14), (2, 14)] {
            let (sim, scout) = scenario(&[PlayerKind::Major; 2], |w| {
                w.set_war(A, B, true);
                let scout = spawn(w, A, UnitKind::Scout, 2);
                spawn(w, B, UnitKind::Archer, 14);
                // A stationary observer gives current sight of the threat.
                spawn(w, A, UnitKind::Warrior, 15);
                for x in first..=last {
                    w.set_route(plot(x), tier);
                }
                for i in 0..192 {
                    let p = PlotId::new(i);
                    let m = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, p);
                    w.remember_plot(A, p, m);
                }
                scout
            });
            let view = PlayerView::from_simulator(&sim, A).unwrap();
            let mut q = view.spatial_queries();
            let risk = q.take_movement_danger_for(|u| u.id == scout);
            let mut full = view.spatial_queries();
            let oracle = full.next_turn_danger();
            for p in std::iter::once(plot(2)).chain(q.reach(scout, 1).iter().map(|a| a.plot)) {
                assert_eq!(
                    risk[p.index()],
                    oracle[p.index()],
                    "{tier:?} {first}..={last} on {p:?}"
                );
            }
            if first == 19 {
                assert!(oracle[plot(15).index()] > 0);
                assert_eq!(risk[plot(15).index()], 0);
            }
        }
    }
}

#[test]
fn previous_routes_reuse_optimal_ties_and_reject_blocked_or_stale_suffixes() {
    let r = stock_rules();
    for (seen, blocked) in [(12, false), (12, true), (8, false)] {
        let (sim, scout) = scenario(&[PlayerKind::Major; 2], |w| {
            let scout = spawn(w, A, UnitKind::Scout, 2);
            if blocked {
                w.set_terrain(plot(6), Terrain::Mountain, false);
            }
            for y in 0..8 {
                for x in 0..=seen {
                    let p = PlotId::new(y * 24 + x);
                    let memory = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, p);
                    w.remember_plot(A, p, memory);
                }
            }
            scout
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = view.spatial_queries();
        let mut hint: Vec<_> = (3..=12).map(plot).collect();
        let cost = |a: &[movement::Arrival]| a.last().map(|a| (a.turn, a.remaining));
        let optimal = cost(q.frontier(scout).unwrap());
        let path = q.route_with_hint(scout, None, &hint).unwrap();
        assert_eq!(cost(path), optimal);
        assert_eq!(
            path.iter().map(|a| a.plot).eq(hint.iter().copied()),
            !blocked && seen == 12
        );
        if blocked || seen != 12 {
            continue;
        }
        // Both the direct and the diagonal last step reach the boundary
        // at identical cost. Verify the hinted path is actually preserved.
        let other = view
            .neighbors(plot(11))
            .into_iter()
            .find(|p| p.is_some() && *p != plot(12) && p.index() % 24 == 12)
            .unwrap();
        hint[9] = other;
        for goal in [None, Some(other)] {
            let path = q.route_with_hint(scout, goal, &hint).unwrap();
            assert_eq!(cost(path), optimal);
            assert!(path.iter().map(|a| a.plot).eq(hint.iter().copied()));
            assert_eq!(q.take_path_to(scout, plot(8)).unwrap().len(), 6);
        }
        hint[2] = PlotId::new(999);
        assert_eq!(
            cost(q.route_with_hint(scout, None, &hint).unwrap()),
            optimal
        );
        hint[9] = PlotId::NONE;
        assert_eq!(
            cost(q.route_with_hint(scout, None, &hint).unwrap()),
            optimal
        );
    }
}

#[test]
fn exhausted_routes_only_exclude_unreachable_stops_in_the_same_observation() {
    let r = stock_rules();
    let mut scratch = movement::SpatialScratch::default();
    for blocked in [true, false] {
        let (sim, (scout, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            corridor(w);
            w.set_war(A, B, true);
            let scout = spawn(w, A, UnitKind::Scout, 3);
            let other = spawn(w, A, UnitKind::Scout, 10);
            if blocked {
                spawn(w, B, UnitKind::Warrior, 5);
            }
            for i in 0..192 {
                let p = PlotId::new(i);
                let m = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, p);
                w.remember_plot(A, p, m);
            }
            (scout, other)
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = view.spatial_queries_with_scratch(scratch);
        assert_eq!(q.route(scout, plot(8)).is_none(), blocked);
        assert_eq!(
            q.route_with_hint(scout, Some(plot(7)), &[]).is_none(),
            blocked
        );
        assert!(q.route(other, plot(8)).is_some());
        assert_eq!(q.route(scout, plot(9)).is_none(), blocked);
        assert!(q.route(scout, plot(4)).is_some());
        assert_eq!(q.route(scout, plot(7)).is_none(), blocked);
        scratch = q.into_scratch(None);
    }
}

#[path = "navigation/bounds.rs"]
mod bounds;

#[path = "navigation/tunnels.rs"]
mod tunnels;

#[path = "navigation/weighted.rs"]
mod weighted;
