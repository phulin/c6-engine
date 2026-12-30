use super::duel_promotions::{duel, kind, veteran};
use super::*;
use AttackMode::{Bombard, Ranged};
use c6_core::RouteTier;
use c6_core::UnitKind;
use c6_rules::great_people::individuals;

fn fire(attacker: UnitId, mode: AttackMode, plot: PlotId) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        mode,
        plot,
    })
}
fn step(unit: UnitId, to: PlotId) -> Command {
    Command::Movement(MovementOrder::MoveUnit { unit, to })
}
fn replay(sim: &mut Simulator, command: Command) {
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut copy = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    assert_eq!(
        sim.execute(A, command.clone()).unwrap(),
        copy.execute(A, command).unwrap()
    );
    assert_eq!(sim.state(), copy.state());
}
fn ready(sim: &Simulator, gun: UnitId, mode: AttackMode, target: PlotId, expected: bool) {
    let v = PlayerView::from_simulator(sim, A).unwrap();
    let from = v.own_unit(gun).unwrap().plot;
    assert_eq!(v.can_attack(gun, mode, target), expected);
    assert_eq!(
        v.iter_legal_attacks(gun)
            .any(|a| a.target_plot == target && a.mode == mode),
        expected
    );
    assert_eq!(
        c6_sim::combat::prepare_unit_attack(sim.world(), A, gun, mode, target)
            .ok()
            .map(|plan| c6_sim::combat::forecast_experience(sim.world(), plan))
            .is_some(),
        expected
    );
    assert_eq!(
        v.spatial_queries(Default::default())
            .attack_origins(gun, mode, target, 1)
            .contains(&from),
        expected
    );
    assert_eq!(sim.validate(A, &fire(gun, mode, target)).is_ok(), expected);
}

#[test]
fn leaving_logistics_with_two_points_preserves_setup_even_on_fractional_roads() {
    let r = stock_rules();
    for (tier, full, expected) in [
        (RouteTier::None, true, true),
        (RouteTier::Railroad, true, true),
        (RouteTier::Railroad, false, false),
    ] {
        let (mut sim, gun) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 7);
            w.set_war(A, B, true);
            w.set_route(plot(4), tier);
            w.set_route(plot(5), tier);
            w.edit_player(A, |player| {
                *player.active_policies_mut() = vec![
                    r.policies
                        .iter()
                        .find(|p| p.key == "logistics")
                        .unwrap()
                        .kind,
                ]
            });
            let gun = spawn(w, A, UnitKind::Catapult, 4);
            if full {
                w.edit_unit(gun, |u| {
                    u.movement = MovementPoints::from_whole(3);
                    u.movement_start = u.movement;
                });
            }
            spawn(w, A, UnitKind::Scout, 8);
            gun
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.spatial_queries(Default::default())
                .attack_origins(gun, Bombard, plot(7), 1)
                .contains(&plot(5)),
            expected
        );
        replay(&mut sim, step(gun, plot(5)));
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(!v.can_attack_after_moving(gun));
        assert!(v.own_unit(gun).unwrap().has_moved);
        ready(&sim, gun, Bombard, plot(7), expected);
        if expected {
            replay(&mut sim, fire(gun, Bombard, plot(7)));
        }
    }
}

#[test]
fn duel_action_budget_and_crew_use_personal_balance_even_with_a_spent_escort() {
    for (expert, short) in [(false, true), (true, true), (false, false)] {
        let (mut sim, (gun, to)) = duel(|w, [from, _, to]| {
            let gun = spawn_at(w, A, kind("catapult"), from);
            if expert {
                veteran(w, gun, &["crew_weapons", "shells", "expert_crew"]);
            }
            if short {
                w.edit_unit(gun, |u| u.movement = MovementPoints::ONE);
            }
            let builder = spawn_at(w, A, kind("builder"), from);
            w.edit_unit(builder, |u| u.movement = MovementPoints::ZERO);
            w.link_escort(gun, builder);
            spawn_at(w, B, kind("crossbowman"), to);
            (gun, to)
        });
        ready(&sim, gun, Bombard, to, expert || !short);
        replay(
            &mut sim,
            Command::Movement(MovementOrder::BreakEscort { unit: gun }),
        );
        ready(&sim, gun, Bombard, to, expert || !short);
        if expert || !short {
            replay(&mut sim, fire(gun, Bombard, to));
        }
    }
}

#[test]
fn duel_expert_marksman_cannot_move_between_shots_by_changing_escorts() {
    let (mut sim, (a, b, from, to)) = duel(|w, [from, _, to]| {
        let a = spawn_at(w, A, kind("archer"), from);
        veteran(
            w,
            a,
            &["volley", "arrow_storm", "suppression", "expert_marksman"],
        );
        w.edit_unit(a, |u| u.attacks_remaining = 2);
        let b = spawn_at(w, A, kind("builder"), from);
        spawn_at(w, B, kind("infantry"), to);
        (a, b, from, to)
    });
    replay(&mut sim, fire(a, Ranged, to));
    replay(
        &mut sim,
        Command::Movement(MovementOrder::Escort {
            guard: a,
            charge: b,
        }),
    );
    ready(&sim, a, Ranged, to, true);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    for id in [a, b] {
        assert!(v.iter_legal_step_moves(id).next().is_none());
    }
    assert_eq!(
        v.spatial_queries(Default::default())
            .attack_origins(a, Ranged, to, 1),
        &[from]
    );
    replay(&mut sim, fire(a, Ranged, to));
    ready(&sim, a, Ranged, to, false);
    assert!(sim.state().units().get(b).unwrap().movement.is_zero());
}

#[test]
fn expert_marksman_can_switch_from_encampment_to_city_with_one_point() {
    let (mut sim, a) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 7);
        ground::fort(w, city);
        w.set_war(A, B, true);
        let a = spawn(w, A, UnitKind::Archer, 5);
        w.edit_unit(a, |u| u.movement = MovementPoints::ONE);
        veteran(
            w,
            a,
            &["volley", "arrow_storm", "suppression", "expert_marksman"],
        );
        w.edit_unit(a, |u| u.attacks_remaining = 2);
        a
    });
    ready(&sim, a, Ranged, plot(6), true);
    replay(&mut sim, fire(a, Ranged, plot(6)));
    assert_eq!(
        sim.state().units().get(a).unwrap().movement,
        MovementPoints::ONE
    );
    ready(&sim, a, Ranged, plot(7), true);
    replay(&mut sim, fire(a, Ranged, plot(7)));
    ready(&sim, a, Ranged, plot(6), false);
}

fn general(w: &mut WorldMut<'_>, owner: PlayerId, x: u32) -> UnitId {
    let id = spawn(w, owner, kind("great_general"), x);
    let person = individuals()
        .find(|(_, d)| d.key == "hannibal_barca")
        .unwrap()
        .0;
    w.great_people_mut()
        .past
        .push(c6_sim::state::great_people::Past {
            cost: 0,
            person,
            turn: 1,
            recipient: Some((owner, id)),
        });
    id
}

#[test]
fn hidden_generals_do_not_expand_projected_counters_or_next_turn_danger() {
    for visible in [false, true] {
        let (sim, (gun, target)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 1);
            found(w, B, 17);
            w.set_war(A, B, true);
            let target = spawn(w, A, UnitKind::Archer, 5);
            let gun = spawn(w, B, UnitKind::Catapult, 7);
            general(w, B, if visible { 7 } else { 8 });
            (gun, target)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.is_visible(plot(7)) && !v.is_visible(plot(8)));
        assert_eq!(
            v.visible_threat(gun).unwrap().max_movement,
            MovementPoints::from_whole(2 + u32::from(visible))
        );
        assert_eq!(
            v.own_unit(target)
                .and_then(|u| v.forecast_return_at(target, gun, u.plot))
                .unwrap()
                .attacker_strength,
            18 + 5 * i32::from(visible)
        );
        let mut q = v.spatial_queries(Default::default());
        assert_eq!(q.danger()[plot(4).index()], u16::from(visible));
        assert_eq!(q.next_turn_danger()[plot(4).index()], u16::from(visible));
    }
}

#[test]
fn entering_command_range_enables_the_projected_shot_and_its_danger() {
    let (mut sim, gun) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 15);
        w.set_war(A, B, true);
        let gun = spawn(w, A, UnitKind::Catapult, 4);
        let p = w
            .state()
            .board()
            .geometry()
            .neighbor(plot(6), c6_core::Direction::NorthEast)
            .unwrap();
        let g = general(w, A, 7);
        w.move_formation(g, p);
        spawn(w, B, UnitKind::Archer, 6);
        spawn(w, B, UnitKind::Warrior, 7);
        gun
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!v.can_attack_after_moving(gun));
    assert!(
        v.spatial_queries(Default::default())
            .attack_origins(gun, Bombard, plot(7), 1)
            .contains(&plot(5))
    );
    let enemy = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(
        enemy.spatial_queries(Default::default()).danger()[plot(7).index()],
        1
    );
    replay(&mut sim, step(gun, plot(5)));
    ready(&sim, gun, Bombard, plot(7), true);
    replay(&mut sim, fire(gun, Bombard, plot(7)));
}

#[test]
fn duel_indirect_fire_bypasses_the_ridge_only_with_current_target_visibility() {
    for (spotter, range) in [(true, 2), (true, 3), (false, 3)] {
        let (mut sim, (gun, to)) = duel(|w, [from, ridge, to]| {
            let gun = spawn_at(w, A, kind("catapult"), from);
            if range == 3 {
                veteran(
                    w,
                    gun,
                    &["crew_weapons", "shells", "expert_crew", "forward_observers"],
                );
            }
            w.set_terrain(ridge, Terrain::Mountain, false);
            if spotter {
                let p = w
                    .state()
                    .board()
                    .geometry()
                    .in_radius(to, 1)
                    .skip(1)
                    .map(|(p, _)| p)
                    .find(|&p| p != ridge && w.state().board().natural_wonder(p).is_none())
                    .unwrap();
                w.set_terrain(p, Terrain::Grassland, false);
                spawn_at(w, A, kind("builder"), p);
            }
            spawn_at(w, B, kind("archer"), to);
            (gun, to)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.is_visible(to), spotter);
        assert_eq!(v.attack_range(gun, Bombard), Some(range));
        ready(&sim, gun, Bombard, to, spotter && range > 2);
        if spotter && range > 2 {
            replay(&mut sim, fire(gun, Bombard, to));
        }
    }
}

#[test]
fn landing_gun_cannot_keep_surplus_embarked_moves_even_with_expert_crew() {
    for (moves, expert, city) in [
        (4, false, false),
        (5, false, false),
        (4, true, false),
        (4, true, true),
    ] {
        // Into a friendly center the landing costs only one of the two
        // land moves, leaving an Expert Crew able to shoot.
        let can_fire = expert && city;
        let (mut sim, gun) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, if city { 5 } else { 1 });
            found(w, B, 16);
            w.set_war(A, B, true);
            w.edit_player_facts(A, |facts| {
                facts.techs.insert(c6_core::TechKind::Shipbuilding.index())
            });
            w.set_terrain(plot(4), Terrain::Coast, false);
            let gun = spawn(w, A, UnitKind::Catapult, 4);
            w.edit_unit(gun, |u| {
                u.embarked = true;
                u.movement = MovementPoints::from_whole(moves);
                u.movement_start = u.movement;
            });
            if expert {
                veteran(w, gun, &["crew_weapons", "shells", "expert_crew"]);
            }
            spawn(w, B, UnitKind::Archer, 6);
            gun
        });
        ready(&sim, gun, Bombard, plot(6), false);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            v.spatial_queries(Default::default())
                .attack_origins(gun, Bombard, plot(6), 1)
                .contains(&plot(5)),
            can_fire
        );
        let enemy = PlayerView::from_simulator(&sim, B).unwrap();
        assert_eq!(
            enemy.spatial_queries(Default::default()).danger()[plot(6).index()],
            u16::from(can_fire)
        );
        replay(&mut sim, step(gun, plot(5)));
        ready(&sim, gun, Bombard, plot(6), can_fire);
        if can_fire {
            replay(&mut sim, fire(gun, Bombard, plot(6)));
        }
    }
}

#[test]
fn partial_placement_does_not_grant_a_distant_linked_generals_bonus_until_the_group_moves() {
    let (mut sim, (gun, g)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 16);
        w.set_war(A, B, true);
        let gun = spawn(w, A, UnitKind::Catapult, 1);
        let g = general(w, A, 1);
        w.link_escort(gun, g);
        w.place_formation_prefix(gun, plot(5), 1);
        spawn(w, B, UnitKind::Archer, 7);
        (gun, g)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!v.can_attack_after_moving(gun));
    let before = v
        .projected_attack(gun, Bombard, plot(7))
        .unwrap()
        .forecast
        .attacker_strength;
    assert!(
        v.spatial_queries(Default::default())
            .attack_origins(gun, Bombard, plot(7), 1)
            .contains(&plot(6))
    );
    replay(&mut sim, step(gun, plot(6)));
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.own_unit(g).unwrap().plot, plot(6));
    assert_eq!(
        v.projected_attack(gun, Bombard, plot(7))
            .unwrap()
            .forecast
            .attacker_strength,
        before + 5
    );
    ready(&sim, gun, Bombard, plot(7), true);
    replay(&mut sim, fire(gun, Bombard, plot(7)));
}

#[test]
fn queued_and_direct_shots_share_the_counter_and_finish_only_formation_movement() {
    let (mut sim, (gun, worker, to)) = duel(|w, [from, _, to]| {
        let gun = spawn_at(w, A, kind("archer"), from);
        let worker = spawn_at(w, A, kind("builder"), from);
        w.link_escort(gun, worker);
        veteran(
            w,
            gun,
            &["volley", "arrow_storm", "suppression", "expert_marksman"],
        );
        w.edit_unit(gun, |u| u.attacks_remaining = 2);
        spawn_at(w, B, kind("infantry"), to);
        (gun, worker, to)
    });
    let before = *sim.state().units().get(worker).unwrap();
    let order = Command::Combat(CombatOrder::RangeAttack {
        attacker: gun,
        plot: to,
    });
    replay(&mut sim, order.clone());
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.own_unit(gun).unwrap().attacks_remaining, 1);
    assert_eq!(v.own_unit(worker), Some(&before));
    assert!(v.iter_legal_step_moves(worker).next().is_none());
    assert!(c6_sim::combat::plot_order(sim.world(), A, gun, to, false).is_ok());
    ready(&sim, gun, Ranged, to, true);
    replay(&mut sim, fire(gun, Ranged, to));
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.own_unit(gun).unwrap().attacks_remaining, 0);
    assert_eq!(
        v.own_unit(worker),
        Some(&Unit {
            movement: MovementPoints::ZERO,
            has_moved: true,
            ..before
        })
    );
    assert!(!c6_sim::combat::plot_order(sim.world(), A, gun, to, false).is_ok());
    assert!(sim.validate(A, &order).is_err());
    ready(&sim, gun, Ranged, to, false);
}
