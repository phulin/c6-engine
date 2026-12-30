//! Formation::Movement on the seed-one Duel. Classical roads remove
//! river costs without changing the price of a flat grassland edge.
use super::*;
use crate::movement::SpatialQueries;
use crate::movement::search::MovementPolicy as Policy;
use c6_core::UnitKind;
use c6_core::{Direction, RouteTier};

fn fork(sim: &mut Simulator, start: PlotId) -> (PlotId, PlotId, PlotId) {
    let g = sim.state.board().geometry();
    let ne = g.neighbor(start, Direction::NorthEast).unwrap();
    let e = shift(start, 1);
    let goal = shift(ne, 1);
    let mut w = sim.world_mut();
    for p in [start, ne, e, goal] {
        w.set_route(p, RouteTier::Classical);
    }
    (ne, e, goal)
}

fn leg(sim: &mut Simulator, command: Command) -> Vec<PlotId> {
    let actor = sim.state.active_player();
    let mut cold = replay(sim);
    sim.validate(actor, &command).unwrap();
    sim.runtime.traced_steps = Some(Vec::new());
    let report = sim.execute(actor, command.clone()).unwrap();
    assert_eq!(report, cold.execute(actor, command).unwrap());
    assert_eq!(sim.state, cold.state);
    sim.runtime.traced_steps.take().unwrap()
}

#[test]
fn end_turn_ownership_breaks_a_direction_tie_for_orders_and_blocked_legs() {
    let r = stock_rules();
    for own in [false, true] {
        let (mut sim, start) = field();
        let (ne, east, destination) = fork(&mut sim, start);
        let bad = shift(start, -1);
        let mut w = sim.world_mut();
        w.set_terrain(bad, Terrain::Mountain, false);
        if own {
            w.claim_plot_for_city(capital(w.state(), ROME), ne);
        }
        let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
        {
            w.set_unit_movement(unit, MovementPoints::ONE);
            w.set_unit_has_moved(unit, true);
        };
        // Equal 1009 scores put the newer east node ahead of NE.
        // An owned end-turn tile costs 1006 and takes precedence.
        let expected = if own { ne } else { east };
        let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
        let path = q.ordered(unit, destination, Policy::MOVE).unwrap();
        assert_eq!(
            path.iter().map(|a| (a.plot, a.turn)).collect::<Vec<_>>(),
            [(expected, 0), (destination, 1)]
        );
        assert_eq!(q.take_path_to(unit, expected).unwrap().len(), 1);
        for order in [
            MovementOrder::MoveTo { unit, destination },
            MovementOrder::MoveVia {
                unit,
                via: vec![bad],
                destination,
            },
        ] {
            let mut branch = replay(&sim);
            assert_eq!(leg(&mut branch, Command::Movement(order)), [expected]);
            assert_eq!(
                branch.state.units().get(unit).unwrap().standing_order,
                StandingOrder::MoveTo {
                    destination,
                    allow_attack: false
                }
            );
        }
    }
}

#[test]
fn ordinary_move_cannot_capture_a_visible_worker_or_use_it_for_transit() {
    let r = stock_rules();
    let (mut sim, start) = field();
    let (ne, east, goal) = fork(&mut sim, start);
    let mut w = sim.world_mut();
    w.set_war(ROME, CHINA, true);
    let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
    let worker = spawn_unit(&mut w, CHINA, UnitKind::Builder, east, None);
    let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
    assert!(q.ordered(unit, east, Policy::MOVE).is_none());
    assert_eq!(
        q.ordered(unit, east, Policy::PREVIEW).unwrap()[0].plot,
        east
    );
    assert_eq!(q.ordered(unit, goal, Policy::MOVE).unwrap()[0].plot, ne);
    for order in [
        MovementOrder::MoveTo {
            unit,
            destination: goal,
        },
        MovementOrder::MoveVia {
            unit,
            via: vec![east],
            destination: goal,
        },
    ] {
        let mut branch = replay(&sim);
        assert_eq!(leg(&mut branch, Command::Movement(order)), [ne, goal]);
        assert_eq!(branch.state.units().get(worker).unwrap().owner, CHINA);
    }
    assert!(
        leg(
            &mut sim,
            Command::Movement(MovementOrder::MoveTo {
                unit,
                destination: east
            })
        )
        .is_empty()
    );
    // A melee capture resolves through combat, with no standalone step.
    execute(
        &mut sim,
        ROME,
        Command::Movement(MovementOrder::AttackMove {
            unit,
            destination: east,
        }),
    );
    assert_eq!(sim.state.units().get(unit).unwrap().plot, east);
    assert!(sim.state.units().get(worker).is_none());
}

#[test]
fn a_continuing_order_discards_a_still_legal_detour_after_a_checkpoint() {
    let (mut sim, start) = field();
    let (ne, east, destination) = fork(&mut sim, start);
    let mut w = sim.world_mut();
    let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
    let guard = spawn_unit(&mut w, ROME, UnitKind::Builder, start, None);
    w.link_escort(guard, unit);
    for id in [unit, guard] {
        {
            w.set_unit_movement(id, MovementPoints::ONE);
            w.set_unit_has_moved(id, true);
        };
    }
    let order = MovementOrder::MoveVia {
        unit,
        via: vec![ne, east],
        destination,
    };
    assert_eq!(leg(&mut sim, Command::Movement(order)), [ne]);
    let previous = sim
        .state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::Barbarian)
        .unwrap()
        .0;
    sim.world_mut().set_active_player(previous);
    assert_eq!(leg(&mut sim, Command::EndTurn), [destination]);
    for id in [unit, guard] {
        let u = sim.state.units().get(id).unwrap();
        assert_eq!(
            (u.plot, u.movement, u.standing_order),
            (destination, MovementPoints::ONE, StandingOrder::None)
        );
    }
}

// Standard 46, 141407. A city-state warrior plans across land that
// another player has claimed since the warrior last saw it.
#[test]
fn projected_order_checks_new_borders_in_fog() {
    let r = stock_rules();
    for closed in [false, true] {
        let (mut sim, start) = field();
        let middle = shift(start, 1);
        let goal = shift(start, 2);
        let mut w = sim.world_mut();
        w.set_met(ROME, CHINA);
        if closed {
            {
                w.grant_civic(CHINA, c6_core::CivicKind::EarlyEmpire)
            };
        }
        for p in [start, middle, goal] {
            w.set_route(p, RouteTier::Classical);
        }
        let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
        let mut w = sim.world_mut();
        w.set_plot_visible(ROME, middle, false);
        w.claim_plot_for_city(capital(w.state(), CHINA), middle);

        let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
        let leg = q.ordered(unit, goal, Policy::PROJECTED).unwrap();
        assert_eq!(leg.iter().any(|step| step.plot == middle), !closed);
    }
}

// Standard 46, 146124. A scout requests an attack on an encampment
// completed in fog. The request ends before the scout spends any moves.
#[test]
fn attack_into_fog_checks_a_new_encampment() {
    let r = stock_rules();
    let (mut sim, goal) = field();
    let start = shift(goal, -4);
    let city = capital(sim.state(), CHINA);
    let mut w = sim.world_mut();
    w.set_met(ROME, CHINA);
    w.set_war(ROME, CHINA, true);
    let unit = spawn_unit(&mut w, ROME, UnitKind::Scout, shift(goal, -1), None);
    sim.world_mut().move_unit(unit, start);
    let mut w = sim.world_mut();
    w.claim_plot_for_city(city, goal);
    economy::complete_item(
        &mut w,
        city,
        ProductionItem::District {
            kind: c6_core::DistrictKind::Encampment,
            plot: goal,
        },
    );
    let viewer = sim.state.players().get(ROME).unwrap();
    assert!(viewer.discovered.contains(goal.index()) && !viewer.visible.contains(goal.index()));
    let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
    assert!(q.ordered(unit, goal, Policy::MOVE).is_none());
    let before = sim.state.units().get(unit).unwrap().movement;
    assert!(
        leg(
            &mut sim,
            Command::Movement(MovementOrder::AttackMove {
                unit,
                destination: goal
            })
        )
        .is_empty()
    );
    let scout = sim.state.units().get(unit).unwrap();
    assert_eq!(
        (scout.plot, scout.movement, scout.standing_order),
        (start, before, StandingOrder::None)
    );
}

#[test]
fn unknown_goal_projects_the_same_route_regardless_of_hidden_terrain() {
    let r = stock_rules();
    for terrain in [Terrain::Grassland, Terrain::Mountain] {
        let (mut sim, start) = field();
        let destination = shift(start, 4);
        let mut w = sim.world_mut();
        w.set_terrain(destination, terrain, false);
        for offset in 0..=2 {
            w.set_route(shift(start, offset), RouteTier::Classical);
        }
        let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
        let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
        assert!(q.route(unit, destination).is_none());
        let clear = vec![0; sim.state.board().plot_count()];
        assert!(
            q.ordered(unit, destination, Policy::PREVIEW.avoiding(&clear))
                .is_none()
        );
        let steps = q.ordered(unit, destination, Policy::MOVE).unwrap();
        assert_eq!(
            steps.iter().map(|s| s.plot).collect::<Vec<_>>(),
            [
                shift(start, 1),
                shift(start, 2),
                shift(start, 3),
                destination
            ]
        );
        assert_eq!(
            leg(
                &mut sim,
                Command::Movement(MovementOrder::MoveTo { unit, destination })
            ),
            [shift(start, 1), shift(start, 2)]
        );
    }
}

#[test]
fn visible_burning_waypoint_uses_both_target_axes_and_the_issuers_automation() {
    let r = stock_rules();
    for (manual, aligned) in [(false, false), (false, true), (true, false)] {
        let (mut sim, start) = field();
        let (ne, east, middle) = fork(&mut sim, start);
        let destination = if aligned {
            shift(start, 3)
        } else {
            shift(middle, 1)
        };
        let next = if aligned { shift(start, 2) } else { middle };
        let mut w = sim.world_mut();
        if manual {
            human(&mut w, ROME);
        } else {
            w.set_human_difficulty(ROME, None);
        }
        w.set_feature(east, Feature::BurningWoods);
        for p in [next, destination] {
            w.set_route(p, RouteTier::Classical);
        }
        let unit = spawn_unit(&mut w, ROME, UnitKind::Horseman, start, None);
        spawn_unit(&mut w, ROME, UnitKind::Builder, destination, None);
        let first = if aligned || manual { east } else { ne };
        let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
        if !manual {
            assert_eq!(
                q.ordered(unit, destination, Policy::MOVE).unwrap()[0].plot,
                first
            );
        }
        assert_eq!(
            leg(
                &mut sim,
                Command::Movement(MovementOrder::MoveVia {
                    unit,
                    via: vec![east, next],
                    destination
                })
            ),
            [first, next, destination]
        );
    }
}

#[test]
fn allied_land_does_not_earn_the_owners_tie_break() {
    use crate::state::diplomacy::{Deal, Terms};
    let r = stock_rules();
    let (mut sim, start) = field();
    let (ne, east, destination) = fork(&mut sim, start);
    let mut w = sim.world_mut();
    w.set_met(ROME, CHINA);
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        active: true,
        expires: 20,
        terms: Terms {
            alliance: Some(c6_rules::Alliance::Economic),
            ..Default::default()
        },
    });
    w.claim_plot_for_city(capital(w.state(), CHINA), ne);
    let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
    {
        w.set_unit_movement(unit, MovementPoints::ONE);
        w.set_unit_has_moved(unit, true);
    };
    assert!(sim.state.diplomacy().get(ROME, CHINA).alliance);
    let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
    assert_eq!(
        q.ordered(unit, destination, Policy::MOVE).unwrap()[0].plot,
        east
    );
    assert_eq!(
        leg(
            &mut sim,
            Command::Movement(MovementOrder::MoveTo { unit, destination })
        ),
        [east]
    );
}

#[test]
fn avoiding_enemy_territory_tests_the_departure_owner_at_war() {
    let r = stock_rules();
    for war in [false, true] {
        let (mut sim, start) = field();
        let mut w = sim.world_mut();
        w.set_met(ROME, CHINA);
        w.set_war(ROME, CHINA, war);
        w.claim_plot_for_city(capital(w.state(), CHINA), start);
        let unit = spawn_unit(&mut w, ROME, UnitKind::Scout, start, None);
        let destination = shift(start, 1);
        let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
        assert_eq!(
            q.ordered(unit, destination, Policy::explore(true, false))
                .is_some(),
            !war
        );
        assert_eq!(
            q.ordered(unit, destination, Policy::MOVE).unwrap()[0].plot,
            destination
        );
    }
}

// Standard 46, 265946. Replanning from a stack cannot defer the
// rough step to tomorrow without finding a legal stop first.
#[test]
fn replanning_in_transit_spends_the_last_move_to_leave_the_stack() {
    for stacked in [false, true] {
        let (mut sim, transit) = field();
        let (back, hill, destination) = (shift(transit, -1), shift(transit, 1), shift(transit, 2));
        let neighbors = sim.state.board().geometry().neighbors_raw(transit);
        let mut w = sim.world_mut();
        for p in neighbors {
            if p != back && p != hill {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        for p in [back, transit] {
            w.set_route(p, RouteTier::Classical);
        }
        w.set_terrain(hill, Terrain::Grassland, true);
        w.set_met(ROME, CHINA);
        let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, transit, None);
        {
            w.set_unit_movement(unit, MovementPoints::ONE);
            w.set_unit_has_moved(unit, true);
        };
        if stacked {
            spawn_unit(&mut w, CHINA, UnitKind::Archer, transit, None);
        }
        let order = Command::Movement(MovementOrder::ProjectedMove {
            unit,
            destination,
            known_only: false,
            avoid_land_danger: false,
        });
        assert_eq!(
            leg(&mut sim, order),
            if stacked { vec![back] } else { vec![] }
        );
        let u = sim.state.units().get(unit).unwrap();
        assert_eq!(u.movement.is_zero(), stacked);
        assert!(u.has_pending_operation());
    }
}

// Standard 44, 278727. The scout can see the first two units, but
// only discovers that it cannot stop beyond them while in transit.
#[test]
fn blocked_transit_keeps_movement_spent_and_new_sight_when_returning() {
    let r = stock_rules();
    for blocked in [true, false] {
        let (mut sim, start) = field();
        let [first, second, stop, destination] = [1, 2, 3, 4].map(|n| shift(start, n));
        let exits = sim
            .state
            .board()
            .geometry()
            .neighborhood(second, 1)
            .collect::<Vec<_>>();
        let mut w = sim.world_mut();
        for p in exits {
            if ![first, second, stop].contains(&p) {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        for p in [start, first, second, stop, destination] {
            w.set_route(p, RouteTier::Classical);
        }
        w.set_met(ROME, CHINA);
        let unit = spawn_unit(&mut w, ROME, UnitKind::Scout, start, None);
        for p in [first, second] {
            spawn_unit(&mut w, CHINA, UnitKind::Warrior, p, None);
        }
        if blocked {
            spawn_unit(&mut w, CHINA, UnitKind::Warrior, stop, None);
        }
        assert!(
            !sim.state
                .players()
                .get(ROME)
                .unwrap()
                .visible
                .contains(stop.index())
        );
        let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
        let path = q.ordered(unit, destination, Policy::MOVE).unwrap();
        assert_eq!(
            path.iter().take(3).map(|s| s.plot).collect::<Vec<_>>(),
            [first, second, stop]
        );
        let moves = leg(
            &mut sim,
            Command::Movement(MovementOrder::MoveTo { unit, destination }),
        );
        let last = if blocked { start } else { stop };
        assert_eq!(moves, [first, second, last]);
        let scout = sim.state.units().get(unit).unwrap();
        assert_eq!(scout.plot, last);
        assert_eq!(
            scout.movement,
            if blocked {
                MovementPoints::ONE
            } else {
                MovementPoints::ZERO
            }
        );
        assert!(
            sim.state
                .players()
                .get(ROME)
                .unwrap()
                .discovered
                .contains(stop.index())
        );
        if blocked {
            assert_eq!(scout.standing_order, StandingOrder::None);
        }
    }
}

#[test]
fn escorted_transit_reveals_a_concealed_blocker_at_the_first_stop_with_or_without_a_river() {
    let r = stock_rules();
    for river in [true, false] {
        let (mut sim, start) = field();
        let b = sim.state.board();
        let start = b
            .geometry()
            .neighborhood(start, 1)
            .find(|&p| !b.crosses_river(shift(p, 2), shift(p, 3)))
            .unwrap();
        let transit = shift(start, 1);
        let stop = shift(start, 2);
        let destination = shift(start, 3);
        let mut w = sim.world_mut();
        w.set_met(ROME, CHINA);
        w.set_war(ROME, CHINA, true);
        for p in [start, transit, stop, destination] {
            w.set_route(p, RouteTier::Modern);
        }
        if river {
            w.set_river(stop, Direction::East);
        }
        let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
        let worker = spawn_unit(&mut w, ROME, UnitKind::Builder, start, None);
        w.link_escort(unit, worker);
        let stationary = spawn_unit(&mut w, ROME, UnitKind::Warrior, transit, None);
        let blocker = spawn_unit(&mut w, CHINA, UnitKind::Scout, destination, None);
        let camo = r
            .promotions
            .iter()
            .find(|p| p.key == "camouflage")
            .unwrap()
            .kind;
        {
            w.grant_unit_promotion(blocker, camo.index());
        };
        assert!(!visible(&sim, blocker));
        let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
        let path = q.ordered(unit, destination, Policy::MOVE).unwrap();
        assert_eq!(path[0].plot, transit);
        assert!(!path[0].can_stop);
        let moves = leg(
            &mut sim,
            Command::Movement(MovementOrder::MoveVia {
                unit,
                via: vec![transit, stop],
                destination,
            }),
        );
        assert_eq!(moves, [transit, stop]);
        for id in [unit, worker] {
            let member = sim.state.units().get(id).unwrap();
            assert_eq!(
                (member.plot, member.movement, member.moved_into_zoc),
                (stop, MovementPoints::ONE, !river)
            );
            assert_eq!(member.standing_order, StandingOrder::None);
        }
        assert_eq!(sim.state.units().get(stationary).unwrap().plot, transit);
        assert!(visible(&sim, blocker));
        assert_eq!(sim.state.units().get(blocker).unwrap().hp, 100);
    }
}

#[test]
fn issued_orders_price_unexplored_terrain_and_roads_privately() {
    use MovementPoints as Mp;
    use Terrain::{Coast, Grassland, Plains};
    let r = stock_rules();
    for (terrain, feature, road, remaining) in [
        (Grassland, Feature::None, RouteTier::None, Mp::ONE),
        (Plains, Feature::Rainforest, RouteTier::None, Mp::ZERO),
        (Plains, Feature::Rainforest, RouteTier::Classical, Mp::ONE),
        (
            Plains,
            Feature::Rainforest,
            RouteTier::Modern,
            Mp::ONE + Mp::HALF,
        ),
        (Grassland, Feature::Marsh, RouteTier::None, Mp::ZERO),
        (Coast, Feature::None, RouteTier::None, Mp::ZERO),
    ] {
        let (mut sim, start) = field();
        let neighbors = sim.state.board().geometry().neighbors_raw(start);
        let rivers = sim.state.board().edge_masks(start).0;
        let dir = (0..6).find(|i| rivers & (1 << i) == 0).unwrap();
        let middle = neighbors[dir];
        let goal = sim.state.board().geometry().neighbors_raw(middle)[dir];
        let mut w = sim.world_mut();
        for p in neighbors {
            if p != middle {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        w.set_terrain(middle, terrain, false);
        w.set_feature(middle, feature);
        w.set_route(start, RouteTier::Modern);
        w.set_route(middle, road);
        let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
        sim.world_mut().set_plot_discovered(ROME, middle, false);
        sim.world_mut().set_plot_visible(ROME, middle, false);
        sim.world_mut().set_plot_discovered(ROME, goal, true);
        sim.world_mut().set_plot_visible(ROME, goal, true);
        let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
        // An unembarkable warrior can plan up to the unseen coast.
        // The revealed land beyond requires a legal landing (109868).
        let target = if terrain == Terrain::Coast {
            assert!(q.ordered(unit, goal, Policy::PROJECTED).is_none());
            assert!(q.ordered(unit, goal, Policy::ATTACK).is_none());
            middle
        } else {
            goal
        };
        let first = q.ordered(unit, target, Policy::PROJECTED).unwrap()[0];
        assert_eq!(first.plot, middle);
        assert_eq!(first.remaining, remaining);
        let first = q.ordered(unit, target, Policy::ATTACK).unwrap()[0];
        assert_eq!(first.plot, middle);
        assert_eq!(first.remaining, remaining);

        let first = q.ordered(unit, target, Policy::MOVE).unwrap()[0];
        assert_eq!((first.plot, first.remaining), (middle, remaining));

        // Beyond that first unexplored step, a hidden coast does not
        // change a land approach into a water approach (Standard 32891).
        if terrain == Terrain::Plains && road == RouteTier::None {
            let mut w = sim.world_mut();
            w.set_terrain(goal, Terrain::Coast, false);
            w.set_plot_discovered(ROME, goal, false);
            w.set_plot_visible(ROME, goal, false);
            let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, ROME);
            let second = q.ordered(unit, goal, Policy::ATTACK).unwrap()[1];
            assert_eq!(
                (second.plot, second.turn, second.remaining),
                (goal, 1, MovementPoints::ONE)
            );
        }
    }
}

// Standard 51880. A recruit shares the destination with a veteran.
// The veteran returns to the slinger's plot and the recruit stays put.
#[test]
fn swap_into_a_crowded_plot_exchanges_both_units() {
    let (mut sim, start) = field();
    let (_, target, _) = fork(&mut sim, start);
    let mut w = sim.world_mut();
    let first = spawn_unit(&mut w, ROME, UnitKind::Slinger, start, None);
    let veteran = spawn_unit(&mut w, ROME, UnitKind::Warrior, target, None);
    let recruit = spawn_unit(&mut w, ROME, UnitKind::Warrior, target, None);
    let before = *sim.state.units().get(recruit).unwrap();
    let second = sim
        .state
        .units_at(target)
        .find(|&id| crate::movement::prepare_swap(sim.world(), ROME, first, id).is_ok())
        .unwrap();
    assert_eq!(second, veteran);
    assert_eq!(
        leg(
            &mut sim,
            Command::Movement(MovementOrder::SwapUnits { first, second })
        ),
        [target, start]
    );
    let units = sim.state.units();
    assert_eq!(units.get(first).unwrap().plot, target);
    assert_eq!(units.get(veteran).unwrap().plot, start);
    assert_eq!(units.get(recruit).unwrap(), &before);
}

// Windows Standard seed 46, events 46133–46156. A newly trained warrior
// still occupies the slinger's starting plot. The wounded partner stays
// on the jungle with its full movement and can retreat immediately.
#[test]
fn swap_from_a_crowded_plot_moves_only_the_issuer() {
    let (mut sim, start) = field();
    let jungle = shift(start, 1);
    let retreat = shift(start, 2);
    let mut w = sim.world_mut();
    w.set_terrain(jungle, Terrain::Plains, false);
    w.set_feature(jungle, Feature::Rainforest);
    let first = spawn_unit(&mut w, ROME, UnitKind::Slinger, start, None);
    let guard = spawn_unit(&mut w, ROME, UnitKind::Warrior, start, None);
    let second = spawn_unit(&mut w, ROME, UnitKind::Warrior, jungle, None);
    w.set_unit_standing_order(second, StandingOrder::Skip);
    let balance = sim.state.units().get(second).unwrap().movement;
    assert_eq!(
        leg(
            &mut sim,
            Command::Movement(MovementOrder::SwapUnits { first, second })
        ),
        [jungle]
    );
    let units = sim.state.units();
    assert_eq!(units.get(guard).unwrap().plot, start);
    let slinger = units.get(first).unwrap();
    assert_eq!(
        (slinger.plot, slinger.movement),
        (jungle, MovementPoints::ZERO)
    );
    let partner = units.get(second).unwrap();
    assert_eq!(
        (partner.plot, partner.movement, partner.standing_order),
        (jungle, balance, StandingOrder::None)
    );
    assert_eq!(
        leg(
            &mut sim,
            Command::Movement(MovementOrder::MoveUnit {
                unit: second,
                to: retreat
            })
        ),
        [retreat]
    );
}

// Standard 46, 143617. The settler waits for a hill. A scout removes
// a village elsewhere at 143643 before the turn closes.
#[test]
fn a_village_claim_preserves_the_settlers_wait_but_a_terrain_edit_invalidates_it() {
    let (mut sim, start) = field();
    let destination = shift(start, 1);
    let village = shift(start, -3);
    let mut w = sim.world_mut();
    w.set_terrain(destination, Terrain::Grassland, true);
    w.place_village(village);
    let unit = spawn_unit(&mut w, ROME, UnitKind::Settler, start, None);
    {
        w.set_unit_movement(unit, MovementPoints::ONE);
        w.set_unit_has_moved(unit, true);
    };
    sim.runtime.changes = Default::default();
    let order = Command::Movement(MovementOrder::MoveTo { unit, destination });
    assert!(leg(&mut sim, order).is_empty());
    for terrain_change in [false, true] {
        let mut state = sim.snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        assert!(w.take_goody(village));
        if terrain_change {
            w.set_feature(village, Feature::Woods);
        }

        let steps = w.take_waypoints(unit);
        if terrain_change {
            assert!(steps.is_empty());
        } else {
            assert_eq!(steps.len(), 1);
            assert_eq!(
                (steps[0].plot, steps[0].turn),
                (destination, sim.state.turn() + 1)
            );
        }
    }
}

// Standard 44, 296463–296506. An off-path road built by a trader
// does not invalidate a scout's planned wait for rainforest.
#[test]
fn a_road_only_reprices_orders_that_use_its_plot() {
    let (mut sim, start) = field();
    let next = shift(start, 1);
    let distant = shift(start, -3);
    let mut w = sim.world_mut();
    w.set_feature(next, Feature::Rainforest);
    let unit = spawn_unit(&mut w, ROME, UnitKind::Scout, start, None);
    {
        w.set_unit_movement(unit, MovementPoints::ONE);
        w.set_unit_has_moved(unit, true);
    };
    sim.runtime.changes = Default::default();
    let order = Command::Movement(MovementOrder::MoveTo {
        unit,
        destination: next,
    });
    assert!(leg(&mut sim, order).is_empty());
    for changed in [distant, start, next] {
        let mut state = sim.snapshot();
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_route(changed, RouteTier::Classical);

        let steps = w.take_waypoints(unit);
        assert_eq!(steps.len(), usize::from(changed == distant));
        if changed == distant {
            assert_eq!((steps[0].plot, steps[0].turn), (next, sim.state.turn() + 1));
        }
    }
}

// Standard 45, 222728. A peaceful foreign archer occupies the requested
// destination on the primary layer. A missionary shares the tile.
#[test]
fn projected_move_checks_occupants_on_the_moving_units_layer() {
    for (kind, allowed) in [(UnitKind::Builder, false), (UnitKind::Missionary, true)] {
        let (mut sim, start) = field();
        let destination = shift(start, 1);
        let mut w = sim.world_mut();
        w.set_met(ROME, CHINA);
        w.set_route(start, RouteTier::Classical);
        w.set_route(destination, RouteTier::Classical);
        spawn_unit(&mut w, CHINA, UnitKind::Archer, destination, None);
        let unit = spawn_unit(&mut w, ROME, kind, start, None);
        let order = Command::Movement(MovementOrder::ProjectedMove {
            unit,
            destination,
            known_only: false,
            avoid_land_danger: true,
        });
        let steps = leg(&mut sim, order);
        assert_eq!(steps, if allowed { vec![destination] } else { vec![] });
    }
}

// Standard 45, 277013. The missionary spots an enemy archer at its
// destination during an ordinary AI move and continues onto the tile.
#[test]
fn only_the_ai_missionary_continues_onto_a_newly_visible_archer() {
    for manual in [false, true] {
        let (mut sim, start) = field();
        let destination = shift(start, 3);
        let mut w = sim.world_mut();
        if manual {
            human(&mut w, ROME);
        } else {
            w.set_human_difficulty(ROME, None);
            w.set_computer_difficulty(ROME, Some(Difficulty::Prince));
        }
        w.set_met(ROME, CHINA);
        w.set_war(ROME, CHINA, true);
        for dx in 0..=3 {
            w.set_route(shift(start, dx), RouteTier::Classical);
        }
        spawn_unit(&mut w, CHINA, UnitKind::Archer, destination, None);
        let unit = spawn_unit(&mut w, ROME, UnitKind::Missionary, start, None);
        let visible = |s: &Simulator| {
            s.state
                .players()
                .get(ROME)
                .unwrap()
                .visible
                .contains(destination.index())
        };
        assert!(!visible(&sim));
        let path = leg(
            &mut sim,
            Command::Movement(MovementOrder::MoveTo { unit, destination }),
        );
        assert!(visible(&sim));
        assert_eq!(path.last() == Some(&destination), !manual);
    }
}

// Standard 45, 231927. A settler on a known route avoids a threatened
// horseman's tile as an intermediate stop, but may request it directly.
#[test]
fn known_settler_route_uses_a_guard_only_at_the_destination() {
    for stop_at_guard in [true, false] {
        let (mut sim, start) = field();
        let post = shift(start, 1);
        let beyond = shift(start, 2);
        let g = sim.state.board().geometry();
        let threat = g.neighbor(start, Direction::NorthEast).unwrap();
        let neighbors = g.neighbors_raw(start);
        let mut w = sim.world_mut();
        w.set_met(ROME, CHINA);
        w.set_war(ROME, CHINA, true);
        for plot in neighbors {
            if plot != post && plot != threat {
                w.set_terrain(plot, Terrain::Mountain, false);
            }
        }
        for plot in [start, post, beyond, threat] {
            w.set_route(plot, RouteTier::Classical);
        }
        let unit = spawn_unit(&mut w, ROME, UnitKind::Settler, start, None);
        spawn_unit(&mut w, ROME, UnitKind::Horseman, post, None);
        spawn_unit(&mut w, CHINA, UnitKind::Horseman, threat, None);
        let order = Command::Movement(MovementOrder::ProjectedMove {
            unit,
            destination: if stop_at_guard { post } else { beyond },
            known_only: true,
            avoid_land_danger: true,
        });
        let steps = leg(&mut sim, order);
        assert_eq!(steps, if stop_at_guard { vec![post] } else { vec![] });
    }
}

// Standard 43, 116434. After a flat step the settler waits before
// woods. Closing automation must not discard this known-terrain plan.
#[test]
fn known_civilian_order_retains_its_wait_before_woods() {
    let (mut sim, start) = field();
    let stop = shift(start, 1);
    let destination = shift(start, 2);
    let mut w = sim.world_mut();
    w.set_route(start, RouteTier::Classical);
    w.set_route(stop, RouteTier::Classical);
    w.set_feature(destination, Feature::Woods);
    let unit = spawn_unit(&mut w, ROME, UnitKind::Settler, start, None);
    let order = Command::Movement(MovementOrder::ProjectedMove {
        unit,
        destination,
        known_only: true,
        avoid_land_danger: true,
    });
    assert_eq!(leg(&mut sim, order), [stop]);
    let mut snapshot = sim.snapshot();
    let steps = snapshot
        .world_mut(&mut crate::SimRuntime::setup())
        .take_waypoints(unit);
    assert_eq!(steps.len(), 1);
    assert_eq!(
        (steps[0].plot, steps[0].turn),
        (destination, sim.state.turn() + 1)
    );
    sim.finish_unit_orders(ROME);
    let settler = sim.state.units().get(unit).unwrap();
    assert_eq!(
        (settler.plot, settler.movement),
        (stop, MovementPoints::ONE)
    );
    assert!(settler.has_pending_operation());
}

// Standard 46, 124152. The settler leaves the builder's next tile at
// 124165. Closing automation can now spend the builder's remaining move.
#[test]
fn closing_automation_resumes_a_civilian_route_after_a_settler_moves() {
    let (mut sim, start) = field();
    let next = shift(start, 1);
    let destination = shift(start, 2);
    let turn = sim.state.turn() + 1;
    let mut w = sim.world_mut();
    for plot in [start, next, destination] {
        w.set_route(plot, RouteTier::Classical);
    }
    let builder = spawn_unit(&mut w, MOHENJO, UnitKind::Builder, start, None);
    let settler = spawn_unit(&mut w, MOHENJO, UnitKind::Settler, next, None);
    {
        w.set_unit_standing_order(
            builder,
            StandingOrder::MoveTo {
                destination,
                allow_attack: false,
            },
        );
        w.set_unit_avoid_capture(builder, true);
        w.set_unit_has_moved(builder, true);
        w.set_unit_movement(builder, MovementPoints::ONE);
    };
    sim.runtime.changes = Default::default();
    let mut w = sim.world_mut();
    w.set_waypoints(
        builder,
        [destination, next]
            .map(|plot| crate::state::game::Waypoint {
                plot,
                turn,
                tunnel: false,
                unseen: false,
            })
            .to_vec(),
    );
    w.move_unit(settler, shift(start, 3));
    sim.finish_unit_orders(MOHENJO);
    let u = sim.state.units().get(builder).unwrap();
    assert_eq!(u.plot, next);
    assert!(u.movement.is_zero());
    assert!(u.has_pending_operation());
}

// Standard 44, 221295. A builder planned to wait before woods. Once
// a spearman leaves the destination, the builder uses its last move
// on an alternate approach instead.
#[test]
fn builder_rechecks_its_wait_when_a_friendly_unit_leaves_the_goal() {
    for leaves_goal in [false, true] {
        let (mut sim, start) = field();
        let (woods, east, destination) = fork(&mut sim, start);
        let turn = sim.state.turn() + 1;
        let mut w = sim.world_mut();
        w.set_route(woods, RouteTier::None);
        w.set_feature(woods, Feature::Woods);
        let builder = spawn_unit(&mut w, MOHENJO, UnitKind::Builder, start, None);
        let source = if leaves_goal {
            destination
        } else {
            shift(start, 3)
        };
        let guard = spawn_unit(&mut w, MOHENJO, UnitKind::Warrior, source, None);
        {
            w.set_unit_standing_order(
                builder,
                StandingOrder::MoveTo {
                    destination,
                    allow_attack: false,
                },
            );
            w.set_unit_avoid_capture(builder, true);
            w.set_unit_has_moved(builder, true);
            w.set_unit_movement(builder, MovementPoints::ONE);
        };
        sim.runtime.changes = Default::default();
        let mut w = sim.world_mut();
        w.set_waypoints(
            builder,
            [destination, woods]
                .map(|plot| crate::state::game::Waypoint {
                    plot,
                    turn,
                    tunnel: false,
                    unseen: false,
                })
                .to_vec(),
        );
        w.move_unit(guard, shift(start, 2));
        sim.finish_unit_orders(MOHENJO);
        let u = sim.state.units().get(builder).unwrap();
        assert_eq!(u.plot, if leaves_goal { east } else { start });
        assert_eq!(u.movement.is_zero(), leaves_goal);
        assert!(u.has_pending_operation());
    }
}

// Standard 45, 194875 and 194933. The prophet approaches an occupied
// road from the side without postponing tomorrow's passage through it.
#[test]
fn closing_automation_can_rejoin_a_blocked_civilian_route_tomorrow() {
    rejoin_civilian_route(false);
}

// Standard 46, 185360–185385. A builder cannot enter rainforest
// with its last move, but can approach it from another side today.
#[test]
fn closing_automation_can_approach_expensive_terrain_from_the_side() {
    rejoin_civilian_route(true);
}

fn rejoin_civilian_route(rough: bool) {
    let (mut sim, start) = field();
    let (next, east, _) = fork(&mut sim, start);
    let g = sim.state.board().geometry();
    let destination = g.neighbor(next, Direction::NorthEast).unwrap();
    let nearby = g.neighborhood(start, 2).collect::<Vec<_>>();
    let turn = sim.state.turn() + 1;
    let mut w = sim.world_mut();
    for plot in nearby {
        if ![start, next, east, destination].contains(&plot) {
            w.set_terrain(plot, Terrain::Mountain, false);
        }
    }
    w.set_route(destination, RouteTier::Classical);
    let kind = if rough {
        w.set_route(next, RouteTier::None);
        w.set_river(start, Direction::NorthEast);
        w.set_feature(next, Feature::Rainforest);
        UnitKind::Builder
    } else {
        spawn_unit(&mut w, MOHENJO, UnitKind::Builder, next, None);
        UnitKind::GreatProphet
    };
    let civilian = spawn_unit(&mut w, MOHENJO, kind, start, None);
    {
        w.set_unit_standing_order(
            civilian,
            StandingOrder::MoveTo {
                destination,
                allow_attack: false,
            },
        );
        w.set_unit_avoid_capture(civilian, true);
        w.set_unit_has_moved(civilian, true);
        w.set_unit_movement(civilian, MovementPoints::ONE);
    };
    sim.runtime.changes = Default::default();
    sim.world_mut().set_waypoints(
        civilian,
        [destination, next]
            .map(|plot| crate::state::game::Waypoint {
                plot,
                turn: turn + u32::from(rough && plot == destination),
                tunnel: false,
                unseen: false,
            })
            .to_vec(),
    );
    sim.finish_unit_orders(MOHENJO);
    let u = sim.state.units().get(civilian).unwrap();
    assert_eq!(u.plot, east);
    assert!(u.movement.is_zero());
    assert!(u.has_pending_operation());
}

#[test]
fn closing_automation_skips_a_costly_waypoint_for_an_earlier_arrival() {
    let (mut sim, start) = field();
    let (next, east, destination) = fork(&mut sim, start);
    let mut w = sim.world_mut();
    w.set_route(next, RouteTier::None);
    w.set_terrain(next, Terrain::Grassland, true);
    let id = spawn_unit(&mut w, MOHENJO, UnitKind::GreatProphet, start, None);
    {
        w.set_unit_standing_order(
            id,
            StandingOrder::MoveTo {
                destination,
                allow_attack: false,
            },
        );
        w.set_unit_avoid_capture(id, true);
        w.set_unit_has_moved(id, true);
        w.set_unit_movement(id, MovementPoints::ONE);
    };
    sim.runtime.changes = Default::default();
    let tomorrow = sim.state.turn() + 1;
    sim.world_mut().set_waypoints(
        id,
        [destination, next]
            .map(|plot| crate::state::game::Waypoint {
                plot,
                turn: tomorrow + 2 * u32::from(plot == destination),
                tunnel: false,
                unseen: false,
            })
            .to_vec(),
    );
    sim.finish_unit_orders(MOHENJO);
    let prophet = sim.state.units().get(id).unwrap();
    assert_eq!(prophet.plot, east);
    assert!(prophet.movement.is_zero());
    assert!(prophet.has_pending_operation());
}

#[test]
fn closing_automation_respects_voluntary_stops_on_civilian_routes() {
    for (cached, blocker, kind) in [
        (false, None, UnitKind::Slinger),
        (true, None, UnitKind::Slinger),
        // Standard 42, 349948. Repricing the newly visible tile left a
        // cached leg to that stop instead of the full route.
        (true, None, UnitKind::Missionary),
        (true, Some(MOHENJO), UnitKind::Slinger),
        // Standard 43, 181900. A peaceful foreign archer occupies the
        // next stop. The scout takes an open alternate step at turn end.
        (true, Some(ROME), UnitKind::Slinger),
        // Standard 44, 253163. A builder takes an alternate approach
        // instead of waiting behind a peaceful foreign warrior.
        (true, Some(ROME), UnitKind::Builder),
        (false, Some(MOHENJO), UnitKind::Builder),
        (true, Some(MOHENJO), UnitKind::Builder),
        // Standard 45, 265315. The next missionary still occupies
        // the planned stop when the second one takes the detour.
        (true, Some(MOHENJO), UnitKind::Missionary),
    ] {
        let (mut sim, start) = field();
        let (next, east, destination) = fork(&mut sim, start);
        let mut w = sim.world_mut();
        let civilian = kind != UnitKind::Slinger;
        if let Some(owner) = blocker {
            // Standard seed 44, 117355 reroutes around a friendly slinger.
            // Seed 46, 98345 waits before a friendly builder on the next
            // leg of a projected route that avoids capture.
            let blocker_kind = if civilian && owner == ROME {
                UnitKind::Warrior
            } else {
                kind
            };
            spawn_unit(&mut w, owner, blocker_kind, next, None);
        } else {
            w.set_route(next, RouteTier::None);
            w.set_terrain(next, Terrain::Grassland, true);
        }
        let id = spawn_unit(&mut w, MOHENJO, kind, start, None);
        {
            w.set_unit_standing_order(
                id,
                StandingOrder::MoveTo {
                    destination,
                    allow_attack: false,
                },
            );
            w.set_unit_avoid_capture(id, civilian);
            w.set_unit_has_moved(id, true);
            w.set_unit_movement(id, MovementPoints::ONE);
        };
        sim.runtime.changes = Default::default();
        if cached {
            let turn = sim.state.turn() + 1;
            let path = if civilian && blocker.is_none() {
                vec![next]
            } else {
                vec![destination, next]
            };
            sim.world_mut().set_waypoints(
                id,
                path.into_iter()
                    .map(|plot| crate::state::game::Waypoint {
                        plot,
                        turn,
                        tunnel: false,
                        // Standard 44, 117191. The prior move already
                        // brought the hill into view before automation.
                        unseen: !civilian && blocker.is_none() && plot == next,
                    })
                    .collect(),
            );
        }
        sim.finish_unit_orders(MOHENJO);
        let u = sim.state.units().get(id).unwrap();
        let wait =
            cached && (blocker.is_none() || kind == UnitKind::Builder && blocker == Some(MOHENJO));
        assert_eq!(u.plot, if wait { start } else { east });
        assert_eq!(u.movement.is_zero(), !wait);
        assert!(u.has_pending_operation());
    }
}

// Standard 44, 262312 and 262332. The second builder enters the
// first builder's next stop after the first one has planned its route.
#[test]
fn closing_automation_replans_when_a_friendly_unit_takes_the_next_slot() {
    for incoming in [UnitKind::Builder, UnitKind::Warrior] {
        let (mut sim, start) = field();
        let (next, east, destination) = fork(&mut sim, start);
        let turn = sim.state.turn() + 1;
        let mut w = sim.world_mut();
        w.set_route(next, RouteTier::None);
        w.set_feature(next, Feature::Woods);
        let waiting = spawn_unit(&mut w, MOHENJO, UnitKind::Builder, start, None);
        let other = spawn_unit(&mut w, MOHENJO, incoming, east, None);
        {
            w.set_unit_standing_order(
                waiting,
                StandingOrder::MoveTo {
                    destination,
                    allow_attack: false,
                },
            );
            w.set_unit_avoid_capture(waiting, true);
            w.set_unit_has_moved(waiting, true);
            w.set_unit_movement(waiting, MovementPoints::ONE);
        };
        sim.runtime.changes = Default::default();
        sim.world_mut().set_waypoints(
            waiting,
            [destination, next]
                .map(|plot| crate::state::game::Waypoint {
                    plot,
                    turn,
                    tunnel: false,
                    unseen: false,
                })
                .to_vec(),
        );
        let plan = crate::movement::prepare_step(sim.world(), MOHENJO, other, next).unwrap();
        crate::movement::apply_step(&mut sim.world_mut(), plan);
        sim.finish_unit_orders(MOHENJO);
        let u = sim.state.units().get(waiting).unwrap();
        assert_eq!(
            u.plot,
            if incoming == UnitKind::Builder {
                east
            } else {
                start
            }
        );
        assert_eq!(u.movement.is_zero(), incoming == UnitKind::Builder);
        assert!(u.has_pending_operation());
    }
}

#[test]
fn swap_with_an_unaffordable_first_step_wakes_both_units_in_place() {
    let (mut sim, start) = field();
    let marsh = shift(start, 1);
    let mut w = sim.world_mut();
    w.set_feature(marsh, Feature::Marsh);
    let first = spawn_unit(&mut w, ROME, UnitKind::Slinger, start, None);
    let second = spawn_unit(&mut w, ROME, UnitKind::Warrior, marsh, None);
    {
        w.set_unit_movement(first, MovementPoints::ONE);
        w.set_unit_has_moved(first, true);
        w.set_unit_standing_order(first, StandingOrder::Skip);
    };
    w.set_unit_standing_order(second, StandingOrder::Skip);
    let full = sim.state.units().get(second).unwrap().movement;
    assert!(
        leg(
            &mut sim,
            Command::Movement(MovementOrder::SwapUnits { first, second })
        )
        .is_empty()
    );
    for (id, plot, moves) in [(first, start, MovementPoints::ONE), (second, marsh, full)] {
        let u = sim.state.units().get(id).unwrap();
        assert_eq!(
            (u.plot, u.movement, u.standing_order),
            (plot, moves, StandingOrder::None)
        );
    }
}

// Standard 45, event 141572. The settler can accept a swap while
// its escort has finished, but the formation cannot leave this turn.
#[test]
fn swap_with_a_spent_return_escort_moves_only_the_builder() {
    let (mut sim, start) = field();
    let hill = shift(start, 1);
    let mut w = sim.world_mut();
    w.set_terrain(hill, Terrain::Grassland, true);
    let first = spawn_unit(&mut w, ROME, UnitKind::Builder, start, None);
    let second = spawn_unit(&mut w, ROME, UnitKind::Settler, hill, None);
    let guard = spawn_unit(&mut w, ROME, UnitKind::Warrior, hill, None);
    w.link_escort(second, guard);
    {
        w.set_unit_movement(guard, MovementPoints::ZERO);
        w.set_unit_standing_order(guard, StandingOrder::Fortify);
    };
    {
        w.set_unit_standing_order(
            second,
            StandingOrder::MoveTo {
                destination: shift(start, 2),
                allow_attack: false,
            },
        )
    };
    let balance = sim.state.units().get(second).unwrap().movement;
    assert!(crate::movement::prepare_swap(sim.world(), ROME, first, second).is_err());
    assert_eq!(
        leg(
            &mut sim,
            Command::Movement(MovementOrder::SwapUnits { first, second })
        ),
        [hill]
    );
    for (id, moves) in [
        (first, MovementPoints::ZERO),
        (second, balance),
        (guard, MovementPoints::ZERO),
    ] {
        let u = sim.state.units().get(id).unwrap();
        assert_eq!(
            (u.plot, u.movement, u.standing_order),
            (hill, moves, StandingOrder::None)
        );
    }
}

#[test]
fn tactical_order_rechecks_a_wait_at_the_visibility_boundary_mid_route() {
    for (initially_hidden, occupied) in [(false, true), (true, true), (false, false), (true, false)]
    {
        let (mut sim, stop) = field();
        let (blocked, east, destination) = fork(&mut sim, stop);
        let start = shift(stop, -1);
        let mut w = sim.world_mut();
        w.set_route(start, RouteTier::Classical);
        let id = spawn_unit(&mut w, MOHENJO, UnitKind::Slinger, start, None);
        if occupied {
            spawn_unit(&mut w, ROME, UnitKind::Archer, blocked, None);
        } else {
            w.set_route(blocked, RouteTier::None);
            w.set_terrain(blocked, Terrain::Grassland, true);
        }
        {
            w.set_unit_standing_order(
                id,
                StandingOrder::MoveTo {
                    destination,
                    allow_attack: false,
                },
            );
            w.set_unit_has_moved(id, true);
        };
        sim.runtime.changes = Default::default();
        let turn = sim.state.turn();
        sim.world_mut().set_waypoints(
            id,
            [destination, blocked, stop]
                .map(|plot| crate::state::game::Waypoint {
                    plot,
                    turn: if plot == stop { turn } else { turn + 1 },
                    tunnel: false,
                    unseen: initially_hidden && plot == blocked,
                })
                .to_vec(),
        );
        sim.finish_unit_orders(MOHENJO);
        let u = sim.state.units().get(id).unwrap();
        assert_eq!(u.plot, if initially_hidden { east } else { stop });
        assert_eq!(u.movement.is_zero(), initially_hidden);
        assert!(u.has_pending_operation());
    }
}

// Standard 42, 300831. The missionary reaches sight of today's
// planned stop. Repricing the entire route would pick another branch.
#[test]
fn projected_order_retries_a_newly_visible_current_stop_before_the_goal() {
    let (mut sim, start) = field();
    let (stop, east, destination) = fork(&mut sim, start);
    let mut w = sim.world_mut();
    let unit = spawn_unit(&mut w, ROME, UnitKind::Missionary, start, None);
    {
        w.set_unit_movement(unit, MovementPoints::ONE);
        w.set_unit_has_moved(unit, true);
        w.set_unit_standing_order(
            unit,
            StandingOrder::MoveTo {
                destination,
                allow_attack: false,
            },
        );
    };
    let turn = sim.state.turn();
    let mut direct = replay(&sim);
    let advance = |s: &mut Simulator, order| {
        s.advance_unit_move_to(ROME, unit, false, Some(order));
        s.state.units().get(unit).unwrap().plot
    };
    assert_eq!(advance(&mut direct, Policy::projected(true, true)), east);
    sim.runtime.changes = Default::default();
    sim.world_mut().set_waypoints(
        unit,
        [destination, stop]
            .map(|plot| crate::state::game::Waypoint {
                plot,
                turn: if plot == stop { turn } else { turn + 1 },
                tunnel: false,
                unseen: plot == stop,
            })
            .to_vec(),
    );
    assert_eq!(advance(&mut sim, Policy::projected(false, true)), stop);
}

#[test]
fn city_state_builder_uses_danger_before_the_archer_reveals_a_scout() {
    let r = stock_rules();
    let (mut sim, goal) = field();
    sim.world_mut().set_external_controller(MOHENJO, true);
    let start = shift(goal, -1);
    let look = sim
        .state
        .board()
        .geometry()
        .neighbor(goal, Direction::NorthEast)
        .unwrap();
    let threat = shift(look, 2);
    let mut w = sim.world_mut();
    w.set_met(MOHENJO, CHINA);
    w.set_war(MOHENJO, CHINA, true);
    for p in [start, goal, look, shift(goal, 1), shift(goal, 2), threat] {
        w.set_route(p, RouteTier::Classical);
    }
    let builder = spawn_unit(&mut w, MOHENJO, UnitKind::Builder, start, None);
    let archer = spawn_unit(&mut w, MOHENJO, UnitKind::Archer, goal, None);
    spawn_unit(&mut w, CHINA, UnitKind::Scout, threat, None);
    sim.advance_roster(CHINA);
    let visible = |sim: &Simulator| {
        sim.state
            .players()
            .get(MOHENJO)
            .unwrap()
            .visible
            .contains(threat.index())
    };
    assert!(!visible(&sim));
    sim.execute(
        MOHENJO,
        Command::Movement(MovementOrder::MoveTo {
            unit: archer,
            destination: look,
        }),
    )
    .unwrap();
    assert!(visible(&sim));
    let mut q = SpatialQueries::new(r, &sim.state, &sim.runtime, MOHENJO);
    assert!(q.civilian_danger().levels[goal.index()] > 0);
    sim.execute(
        MOHENJO,
        Command::Movement(MovementOrder::ProjectedMove {
            unit: builder,
            destination: goal,
            known_only: false,
            avoid_land_danger: true,
        }),
    )
    .unwrap();
    assert_eq!(sim.state.units().get(builder).unwrap().plot, goal);
}

// Standard 43, 246005. The planned stop in woods consumes tomorrow's
// whole budget. A builder can instead retrace one step, pass a friendly
// settler tomorrow, then reach the same rainforest on schedule.
#[test]
fn closing_builder_can_bypass_woods_to_rejoin_the_next_waypoint() {
    let (mut sim, start) = field();
    let g = sim.state.board().geometry();
    let woods = g.neighbor(start, Direction::NorthEast).unwrap();
    let stack = g.neighbor(start, Direction::NorthWest).unwrap();
    let west = g.neighbor(start, Direction::West).unwrap();
    let destination = g.neighbor(woods, Direction::NorthWest).unwrap();
    let nearby = g.neighborhood(start, 2).collect::<Vec<_>>();
    let mut w = sim.world_mut();
    for plot in nearby {
        if ![start, woods, stack, west, destination].contains(&plot) {
            w.set_terrain(plot, Terrain::Mountain, false);
        }
    }
    for plot in [start, west, stack] {
        w.set_route(plot, RouteTier::Classical);
    }
    w.claim_plot_for_city(capital(w.state(), MOHENJO), west);
    w.set_feature(woods, Feature::Woods);
    w.set_feature(destination, Feature::Rainforest);
    spawn_unit(&mut w, MOHENJO, UnitKind::Settler, stack, None);
    let builder = spawn_unit(&mut w, MOHENJO, UnitKind::Builder, start, None);
    {
        w.set_unit_standing_order(
            builder,
            StandingOrder::MoveTo {
                destination,
                allow_attack: false,
            },
        );
        w.set_unit_avoid_capture(builder, true);
        w.set_unit_has_moved(builder, true);
        w.set_unit_movement(builder, MovementPoints::ONE);
    };
    sim.runtime.changes = Default::default();
    let tomorrow = sim.state.turn() + 1;
    sim.world_mut().set_waypoints(
        builder,
        [destination, woods]
            .map(|plot| crate::state::game::Waypoint {
                plot,
                turn: tomorrow + u32::from(plot == destination),
                tunnel: false,
                unseen: false,
            })
            .to_vec(),
    );
    sim.finish_unit_orders(MOHENJO);
    let u = sim.state.units().get(builder).unwrap();
    assert_eq!(u.plot, west);
    assert!(u.movement.is_zero());
    assert!(u.has_pending_operation());
}
