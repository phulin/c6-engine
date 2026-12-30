use super::*;
use c6_core::{ImprovementKind, TechKind, UnitKind};
use c6_sim::movement::{NavView, prepare_step, reachable_plots, route};
use c6_sim::{MovementOrder, UnitOrder};

#[test]
fn embarkation_caps_before_charge_and_exit_cost_is_local_to_the_search_even_after_restore() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(r.embark_tech.unwrap().index());
        for x in 4..=8 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let id = spawn(w, A, UnitKind::Horseman, 3);
        w.edit_unit(id, |u| {
            u.movement = MovementPoints::from_q8(4 * 256 + 1);
            u.movement_start = u.movement;
        });
        id
    });
    let mut rt = SimRuntime::rebuild(sim.state());
    let reach = reachable_plots(r, sim.state(), &mut rt, unit);
    assert!(reach.contains(&(plot(5), MovementPoints::ZERO)));
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(4) }),
    )
    .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.movement, MovementPoints::ONE);
    let state = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state);
    assert_eq!(
        prepare_step(sim.world(), A, unit, plot(5))
            .unwrap()
            .cost
            .q8(),
        256
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(5) }),
    )
    .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.movement, MovementPoints::ZERO);
    assert_eq!(
        serde_json::from_str::<MovementPoints>("4").unwrap(),
        MovementPoints::ONE
    );
}

#[test]
fn escorts_validate_both_stacks_move_together_and_unlink_on_loss() {
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        let guard = spawn(w, A, UnitKind::Horseman, 5);
        let charge = spawn(w, A, UnitKind::Builder, 5);
        spawn(w, A, UnitKind::Settler, 6);
        (guard, charge)
    });
    sim.execute(
        A,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    )
    .unwrap();
    let before = sim.snapshot();
    assert!(
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: guard,
                to: plot(6)
            })
        )
        .is_err()
    );
    assert_eq!(sim.state(), &before);
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: charge,
            to: plot(4),
        }),
    )
    .unwrap();
    for id in [guard, charge] {
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(u.plot, plot(4));
        // The horseman still has its own points if the formation disbands.
        assert_eq!(
            u.movement,
            MovementPoints::from_whole(if id == guard { 3 } else { 1 })
        );
    }
    let mut restored = sim.snapshot();
    restored
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .remove_unit(guard);
    assert!(restored.units().get(charge).unwrap().escort.is_none());
    sim.execute(
        A,
        Command::Movement(MovementOrder::BreakEscort { unit: guard }),
    )
    .unwrap();
    assert!(sim.state().units().get(charge).unwrap().escort.is_none());
}

#[test]
fn mountain_passages_require_connected_entrances_and_a_clear_exit() {
    let r = stock_rules();
    let (mut sim, (engineer, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 17);
        for x in 3..=6 {
            w.set_terrain(plot(x), Terrain::Mountain, false);
            w.claim_plot_for_city(home, plot(x));
        }
        w.set_improvement(plot(6), ImprovementKind::MountainTunnel);
        let p = w.player_facts_mut(A).unwrap();
        p.techs.insert(
            r.improvement(ImprovementKind::MountainTunnel)
                .prereq_tech
                .unwrap()
                .index(),
        );

        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(plot(7).index());
        });
        (
            spawn(w, A, UnitKind::MilitaryEngineer, 2),
            spawn(w, A, UnitKind::Warrior, 2),
        )
    });
    let order = Command::Movement(MovementOrder::CrossTunnel { unit, to: plot(7) });
    assert!(sim.execute(A, order.clone()).is_err());
    sim.execute(
        A,
        Command::Unit(UnitOrder::BuildTunnel {
            engineer,
            mountain: plot(3),
        }),
    )
    .unwrap();
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .spatial_queries(Default::default())
            .can_cross_tunnel(unit, plot(7))
    );
    sim.execute(A, order).unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.plot, plot(7));
    assert!(u.movement.is_zero());
}

#[test]
fn canals_bridges_and_hostile_units_change_directed_steps() {
    let r = stock_rules();
    let (sim, (ship, unit, canal, guard)) = scenario(&[PlayerKind::Major; 2], |w| {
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
        economy::complete_item(
            w,
            city,
            c6_sim::state::ProductionItem::District {
                kind,
                plot: plot(5),
            },
        );
        let bridge = r.wonders.iter().find(|d| d.bridge).unwrap().kind;
        w.claim_plot_for_city(city, plot(10));
        w.complete_wonder(bridge, city, plot(10));
        w.claim_plot_for_city(foreign, plot(11));
        w.set_improvement(plot(11), ImprovementKind::Fort);
        (
            spawn(w, A, UnitKind::Galley, 4),
            spawn(w, A, UnitKind::Warrior, 9),
            w.state().board().district(plot(5)).unwrap(),
            spawn(w, B, UnitKind::Warrior, 11),
        )
    });
    assert!(prepare_step(sim.world(), A, ship, plot(5)).is_ok());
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
    let step = prepare_step(sim.world(), A, unit, plot(10)).unwrap();
    assert_eq!(step.cost, MovementPoints::HALF);
    assert!(step.triggers_zoc && !step.next_embarked);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.edit_district(canal, |d| d.pillaged = true);
    w.remove_unit(guard);
    navigation = c6_sim::SimRuntime::rebuild(&state);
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
    assert!(
        prepare_step(
            c6_sim::World::from_parts(r, &state, &navigation),
            A,
            ship,
            plot(5)
        )
        .is_err()
    );
    assert!(
        !prepare_step(
            c6_sim::World::from_parts(r, &state, &navigation),
            A,
            unit,
            plot(10)
        )
        .unwrap()
        .triggers_zoc
    );
}

#[test]
fn sailing_embarks_only_builders_and_barbarians_cannot_embark() {
    let (sim, (builder, warrior, barb)) =
        scenario(&[PlayerKind::Major, PlayerKind::Barbarian], |w| {
            w.player_facts_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::Sailing.index());
            w.player_facts_mut(B)
                .unwrap()
                .techs
                .insert(TechKind::Shipbuilding.index());
            w.set_terrain(plot(4), Terrain::Coast, false);
            w.set_terrain(plot(14), Terrain::Coast, false);
            (
                spawn(w, A, UnitKind::Builder, 3),
                spawn(w, A, UnitKind::Warrior, 3),
                spawn(w, B, UnitKind::Warrior, 13),
            )
        });
    for (unit, actor, x, allowed) in [
        (builder, A, 4, true),
        (warrior, A, 4, false),
        (barb, B, 14, false),
    ] {
        assert_eq!(
            prepare_step(sim.world(), actor, unit, plot(x)).is_ok(),
            allowed
        );
        let view = PlayerView::from_simulator(&sim, actor).unwrap();
        assert_eq!(
            view.spatial_queries(Default::default())
                .reach(unit, 1)
                .iter()
                .any(|a| a.plot == plot(x)),
            allowed
        );
    }
}

#[test]
fn embarked_technology_bonuses_change_both_refill_and_search() {
    let rules = stock_rules();
    let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        for x in 2..=10 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Shipbuilding.index());
        let unit = spawn(w, A, UnitKind::Warrior, 3);
        w.edit_unit(unit, |u| {
            u.embarked = true;
            u.movement = MovementPoints::ZERO;
        });
        unit
    });
    let mut state = sim.snapshot();
    let mut rt = SimRuntime::rebuild(&state);
    let mut context = c6_sim::SimRuntime::setup();
    for (key, moves) in [
        ("", 2),
        ("square_rigging", 3),
        ("steam_power", 5),
        ("combustion", 6),
    ] {
        if let Some(t) = rules.techs.iter().find(|t| t.key == key) {
            state
                .world_mut(&mut context)
                .player_facts_mut(A)
                .unwrap()
                .techs
                .insert(t.kind.index());
            rt = c6_sim::SimRuntime::rebuild(&state);
        }
        assert_eq!(
            c6_sim::movement::max_movement(rules, &state, unit),
            MovementPoints::from_whole(moves)
        );
        let path = route(rules, &state, &mut rt, unit, plot(4), NavView::Actual, 32).unwrap();
        assert_eq!(
            (path[0].turn, path[0].remaining),
            (1, MovementPoints::from_whole(moves - 1))
        );
    }
}

#[test]
fn completed_harbor_waives_both_shore_surcharges_even_when_pillaged() {
    for entering in [true, false] {
        for active in [true, false] {
            let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
                let city = found(w, A, 2);
                w.claim_plot_for_city(city, plot(5));
                w.set_terrain(plot(5), Terrain::Coast, false);
                w.player_facts_mut(A)
                    .unwrap()
                    .techs
                    .insert(TechKind::Shipbuilding.index());
                economy::complete_item(
                    w,
                    city,
                    c6_sim::state::ProductionItem::District {
                        kind: c6_core::DistrictKind::Harbor,
                        plot: plot(5),
                    },
                );
                let district = w.state().board().district(plot(5)).unwrap();
                w.edit_district(district, |d| d.pillaged = !active);
                let unit = spawn(w, A, UnitKind::Warrior, if entering { 4 } else { 5 });
                w.edit_unit(unit, |u| u.embarked = !entering);
                unit
            });
            let dest = plot(if entering { 5 } else { 4 });
            let step = prepare_step(sim.world(), A, unit, dest).unwrap();
            assert_eq!(step.cost, MovementPoints::ONE);
            let v = PlayerView::from_simulator(&sim, A).unwrap();
            let mut q = v.spatial_queries(Default::default());
            let arrival = q.reach(unit, 1).iter().find(|a| a.plot == dest).unwrap();
            assert_eq!(arrival.remaining, MovementPoints::ONE);
            assert_eq!(arrival.embarked, entering);
        }
    }
}

#[test]
fn unbridged_river_adds_two_to_flat_cost_and_preserves_horseman_remainder() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 20);
        w.set_river(plot(4), c6_core::Direction::East);
        spawn(w, A, UnitKind::Horseman, 4)
    });
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(5) }),
    )
    .unwrap();
    assert_eq!(
        sim.state().units().get(unit).unwrap().movement,
        MovementPoints::ONE
    );
}

#[test]
fn captured_builders_keep_charges_and_gain_live_embark_access_from_the_previous_owner_only() {
    let r = stock_rules();
    let (mut sim, (guard, worker)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.player_facts_mut(A).unwrap().leader = Some(c6_rules::Leader::QinShiHuang);
        found(w, A, 2);
        found(w, B, 20);
        w.set_war(A, B, true);
        w.set_terrain(plot(11), Terrain::Coast, false);
        let guard = spawn(w, A, UnitKind::Warrior, 9);
        let worker = spawn(w, B, UnitKind::Builder, 10);
        w.edit_unit(worker, |u| u.charges = 1);
        (guard, worker)
    });
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: guard,
            to: plot(10),
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(worker).is_none());
    let id = *sim.state().players().get(A).unwrap().units.last().unwrap();
    assert_eq!(sim.state().captured_from(id), Some(B));
    let captive = sim.state().units().get(id).unwrap();
    assert_eq!(captive.charges, 1);
    assert!(captive.movement.is_zero() && captive.has_moved);
    let mut s = sim.snapshot();
    // Supply a fresh activation, including the formation's first step.
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(id, |u| {
            u.movement = u.movement_start;
            u.has_moved = false;
            u.acted_this_turn = false;
        });
    let before = Simulator::from_snapshot(s.clone());
    assert!(
        !PlayerView::from_simulator(&before, A)
            .unwrap()
            .can_step(id, plot(11))
    );
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.player_facts_mut(B)
            .unwrap()
            .techs
            .insert(TechKind::Sailing.index());
        w.player_facts_mut(B)
            .unwrap()
            .techs
            .insert(r.ocean_tech.unwrap().index());
    }
    let mut game =
        Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(&s).unwrap()).unwrap());
    let view = PlayerView::from_simulator(&game, A).unwrap();
    assert!(view.can_step(id, plot(11)));
    assert!(
        view.spatial_queries(Default::default())
            .reach(id, 1)
            .iter()
            .any(|p| p.plot == plot(11) && p.can_stop)
    );
    game.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: id,
            to: plot(11),
        }),
    )
    .unwrap();
    assert!(game.state().units().get(id).unwrap().embarked);
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_terrain(plot(11), Terrain::Ocean, false);
    let ocean = Simulator::from_snapshot(s);
    assert!(
        !PlayerView::from_simulator(&ocean, A)
            .unwrap()
            .can_step(id, plot(11))
    );
}

#[test]
fn a_levied_army_uses_the_original_owners_embark_right_before_placement_and_after_upgrade() {
    use c6_sim::DiplomacyOrder;
    let (mut sim, old) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 10);
            found(w, C, 19);
            w.set_met(A, C);
            w.add_envoys(A, C, 3);
            let p = w.player_mut(A).unwrap();
            p.set_gold(100000);
            let p = w.player_facts_mut(A).unwrap();
            p.techs.insert(TechKind::IronWorking.index());
            let p = w.player_mut(A).unwrap();
            p.strategic_stock[c6_core::ResourceKind::Iron.index()] = 20;
            w.player_facts_mut(C)
                .unwrap()
                .techs
                .insert(TechKind::Shipbuilding.index());
            w.set_terrain(plot(18), Terrain::Coast, false);
            let id = spawn(w, C, UnitKind::Warrior, 18);
            w.edit_unit(id, |u| u.embarked = true);
            id
        },
    );
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
    )
    .unwrap();
    assert!(sim.state().units().get(old).is_none());
    let id = sim.state().diplomacy().levies()[0].units[0];
    let u = sim.state().units().get(id).unwrap();
    assert_eq!(
        (u.plot, u.embarked, sim.state().captured_from(id)),
        (plot(18), true, Some(C))
    );
    let mut s = sim.snapshot();
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.move_unit(id, plot(19));
        w.edit_unit(id, |u| {
            u.movement = u.movement_start;
            u.embarked = false;
            u.acted_this_turn = false;
        });
    }
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit: id }))
        .unwrap();
    let upgraded = sim.state().diplomacy().levies()[0].units[0];
    assert_ne!(id, upgraded);
    assert_eq!(sim.state().captured_from(upgraded), Some(C));
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(upgraded, |u| {
            u.movement = u.movement_start;
            u.acted_this_turn = false;
        });
    let sim = Simulator::from_snapshot(s);
    assert!(prepare_step(sim.world(), A, upgraded, plot(18)).is_ok());
}

#[test]
fn mathematics_extends_next_turn_sea_routes_for_admirals_and_warships_only() {
    let r = stock_rules();
    let (sim, units) = scenario(&[PlayerKind::Major; 2], |w| {
        for x in 2..=10 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.player_facts_mut(A)
            .unwrap()
            .techs
            .insert(TechKind::Shipbuilding.index());
        [UnitKind::GreatAdmiral, UnitKind::Galley, UnitKind::Builder].map(|kind| {
            let id = spawn(w, A, kind, if kind == UnitKind::Builder { 5 } else { 3 });
            w.edit_unit(id, |u| {
                u.embarked = kind == UnitKind::Builder;
                u.movement = MovementPoints::ZERO;
            });
            id
        })
    });
    let mut state = sim.snapshot();
    let mut rt = SimRuntime::rebuild(&state);
    let mut context = c6_sim::SimRuntime::setup();
    for (learned, moves) in [(false, [4, 3, 2]), (true, [5, 4, 2])] {
        if learned {
            state
                .world_mut(&mut context)
                .player_facts_mut(A)
                .unwrap()
                .techs
                .insert(TechKind::Mathematics.index());
            rt = c6_sim::SimRuntime::rebuild(&state);
        }
        for (id, mp) in units.into_iter().zip(moves) {
            let path = route(r, &state, &mut rt, id, plot(4), NavView::Actual, 32).unwrap();
            assert_eq!(
                (path[0].turn, path[0].remaining),
                (1, MovementPoints::from_whole(mp - 1))
            );
        }
    }
}
