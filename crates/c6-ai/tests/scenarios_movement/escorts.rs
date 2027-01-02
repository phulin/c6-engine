use super::*;
use c6_core::{PromotionKind, TechKind, UnitKind};
use c6_sim::{CombatOrder, MovementOrder, UnitOrder};

fn link(sim: &mut Simulator, guard: UnitId, charge: UnitId) {
    assert!(
        PlayerView::from_simulator(sim, A)
            .unwrap()
            .can_escort(guard, charge)
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::Escort { guard, charge }),
    )
    .unwrap();
}
fn assert_group(sim: &Simulator, members: &[UnitId]) {
    let view = PlayerView::from_simulator(sim, A).unwrap();
    let foreign = PlayerView::from_simulator(sim, B).unwrap();
    for &id in members {
        assert_eq!(
            view.formation_members(id).unwrap().collect::<Vec<_>>(),
            members
        );
        assert!(foreign.formation_members(id).is_none());
        assert_eq!(
            sim.state().units().get(id).unwrap().escort.is_none(),
            members.len() == 1
        );
    }
}
fn setup() -> (Simulator, [UnitId; 4]) {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 18);
        w.grant_tech(A, TechKind::Shipbuilding);
        for x in 4..=10 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let jong = r
            .units
            .iter()
            .find(|d| d.key == "indonesian_jong")
            .unwrap()
            .kind;
        [
            UnitKind::BatteringRam,
            UnitKind::Warrior,
            UnitKind::Builder,
            jong,
        ]
        .map(|kind| spawn(w, A, kind, 3))
    })
}
#[test]
fn four_classes_move_in_join_order_on_one_shared_budget_and_split_individually() {
    let (mut sim, [ram, soldier, builder, ship]) = setup();
    for (guard, charge) in [(ram, builder), (builder, ram), (soldier, soldier)] {
        assert!(
            sim.execute(
                A,
                Command::Movement(MovementOrder::Escort { guard, charge })
            )
            .is_err()
        );
    }
    link(&mut sim, ship, builder);
    link(&mut sim, ram, ship);
    link(&mut sim, soldier, ram);
    let members = [ship, builder, ram, soldier];
    assert_group(&sim, &members);
    let state = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(state);
    for (i, id) in members.into_iter().enumerate() {
        let to = plot(4 + i as u32);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(!view.can_escort(id, ship));
        let step = view
            .spatial_queries(Default::default())
            .route(id, to)
            .unwrap()[0];
        assert_eq!(step.remaining, MovementPoints::from_whole(4 - i as u32));
        assert_eq!(step.embarked, id != ship);
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit: id, to }),
        )
        .unwrap();
        assert_eq!(sim.state().units_at(to).collect::<Vec<_>>(), members);
        assert_group(&sim, &members);
    }
    for (removed, rest) in [
        (ship, &members[1..]),
        (builder, &members[2..]),
        (ram, &members[3..]),
    ] {
        sim.execute(
            A,
            Command::Movement(MovementOrder::BreakEscort { unit: removed }),
        )
        .unwrap();
        assert_group(&sim, &[removed]);
        assert_group(&sim, rest);
    }
    assert_eq!(
        sim.state().units().get(ship).unwrap().movement,
        MovementPoints::ONE
    );
    assert!(sim.state().units().get(soldier).unwrap().movement.is_zero());
}

#[test]
fn joining_an_existing_group_moves_only_the_acting_member_and_relinks_swapped_slots() {
    let (mut sim, [ram, soldier, builder, ship]) = setup();
    link(&mut sim, soldier, builder);
    link(&mut sim, ship, ram);
    link(&mut sim, builder, ship);
    assert_group(&sim, &[ship, ram, builder]);
    assert_group(&sim, &[soldier]);
    link(&mut sim, soldier, ship);
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.remove_unit(ram);
    w.transfer_unit(builder, B);
    let sim = Simulator::from_snapshot(s);
    assert_group(&sim, &[ship, soldier]);
    assert!(sim.state().units().get(builder).unwrap().escort.is_none());
}

#[test]
fn promotion_preserves_membership_while_an_upgrade_detaches_only_its_recipient() {
    let (mut sim, [ram, soldier, builder, ship]) = setup();
    for id in [soldier, ram, builder] {
        link(&mut sim, ship, id);
    }
    let partners = [ship, ram, builder];
    let balances = partners.map(|id| {
        let u = sim.state().units().get(id).unwrap();
        assert!(!u.has_moved);
        u.movement
    });
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_unit_xp(soldier, 15);
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(
        A,
        Command::Unit(UnitOrder::PromoteUnit {
            unit: soldier,
            promotion: PromotionKind::Battlecry,
        }),
    )
    .unwrap();
    assert_group(&sim, &[ship, soldier, ram, builder]);
    let promoted = sim.state().units().get(soldier).unwrap();
    assert!(promoted.has_moved && promoted.movement.is_zero());
    for (id, balance) in partners.into_iter().zip(balances) {
        let u = sim.state().units().get(id).unwrap();
        assert!(u.has_moved);
        assert_eq!(u.movement, balance);
    }
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_unit_movement(soldier, w.unit(soldier).movement_start);
    {
        w.set_gold(A, 50000);
        w.grant_tech(A, TechKind::IronWorking);
        w.set_strategic_stock(A, c6_core::ResourceKind::Iron, 20);
    }
    let mut sim = Simulator::from_snapshot(s);
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit: soldier }))
        .unwrap();
    assert_group(&sim, &[ship, ram, builder]);
    assert!(sim.state().units().get(soldier).is_none());
}

#[test]
fn cavalry_protects_its_entire_group_from_zone_of_control() {
    let (mut sim, [rider, ram, worker]) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_war(A, B, true);
        spawn(w, B, UnitKind::Warrior, 7);
        [
            UnitKind::Horseman,
            UnitKind::BatteringRam,
            UnitKind::Builder,
        ]
        .map(|kind| spawn(w, A, kind, 5))
    });
    link(&mut sim, rider, ram);
    link(&mut sim, rider, worker);
    for id in [rider, ram, worker] {
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(
            view.spatial_queries(Default::default())
                .route(id, plot(6))
                .unwrap()[0]
                .remaining,
            MovementPoints::ONE
        );
    }
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: worker,
            to: plot(6),
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state().units().get(ram).unwrap().movement,
        MovementPoints::ONE
    );
}

fn landing() -> (Simulator, [UnitId; 4]) {
    scenario(&[PlayerKind::Major; 2], |w| {
        for x in 0..24 {
            for y in [2, 4] {
                w.set_terrain(PlotId::new(y * 24 + x), Terrain::Mountain, false);
            }
        }
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 19);
        w.set_terrain(plot(3), Terrain::Coast, false);
        w.grant_tech(A, TechKind::Shipbuilding);
        let members = [
            UnitKind::Galley,
            UnitKind::Warrior,
            UnitKind::BatteringRam,
            UnitKind::Builder,
        ]
        .map(|k| spawn(w, A, k, 3));
        for &id in &members[1..] {
            w.set_unit_embarked(id, true);
            w.link_escort(members[0], id);
        }
        members
    })
}

#[test]
fn ordinary_shore_leaves_ship_behind_and_changes_the_captain_of_a_saved_order() {
    let (mut sim, members) = landing();
    let [ship, land, _, _] = members;
    for id in members {
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.can_step(id, plot(4)));
        let mut nav = v.spatial_queries(Default::default());
        let path = nav.route(id, plot(5)).unwrap();
        assert_eq!(
            path.iter()
                .map(|a| (a.turn, a.embarked, a.remaining))
                .collect::<Vec<_>>(),
            [
                (0, false, MovementPoints::ZERO),
                (1, false, MovementPoints::ONE)
            ]
        );
    }
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveTo {
            unit: ship,
            destination: plot(6),
        }),
    )
    .unwrap();
    assert_group(&sim, &[ship]);
    assert_group(&sim, &members[1..]);
    let boat = sim.state().units().get(ship).unwrap();
    assert_eq!(
        (boat.plot, boat.movement, boat.orders),
        (plot(3), MovementPoints::from_whole(3), UnitOrders::IDLE)
    );
    assert!(matches!(
        sim.state().units().get(land).unwrap().orders,
        UnitOrders {
            operation: Some(c6_sim::state::Operation::Active(
                c6_sim::state::UnitOperation::MoveTo { .. }
            )),
            ..
        }
    ));
    let state = bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut restored = Simulator::from_snapshot(state);
    for game in [&mut sim, &mut restored] {
        game.execute(A, Command::EndTurn).unwrap();
        game.execute(B, Command::EndTurn).unwrap();
        for id in &members[1..] {
            let u = game.state().units().get(*id).unwrap();
            assert_eq!(
                (u.plot, u.embarked, u.orders),
                (plot(6), false, UnitOrders::IDLE)
            );
        }
    }
    assert_eq!(sim.state(), restored.state());
}
#[test]
fn blocked_or_unaffordable_landing_spends_nothing_and_leaves_the_group_intact() {
    let (sim, members) = landing();
    for blocked in [true, false] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if blocked {
            spawn(&mut w, A, UnitKind::Builder, 4);
        } else {
            w.set_unit_movement(members[2], MovementPoints::ONE);
            w.set_unit_has_moved(members[2], true);
        }
        let mut game = Simulator::from_snapshot(state.clone());
        for id in members {
            assert!(
                game.execute(
                    A,
                    Command::Movement(MovementOrder::MoveUnit {
                        unit: id,
                        to: plot(4)
                    })
                )
                .is_err()
            );
            assert_eq!(game.state(), &state);
        }
        assert_group(&game, &members);
    }
}

#[test]
fn a_landing_cannot_leave_the_naval_member_on_a_transit_only_stack() {
    let (sim, [ship, ..]) = landing();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_terrain(plot(4), Terrain::Coast, false);
    spawn(&mut w, A, UnitKind::Galley, 4);
    w.set_terrain(plot(2), Terrain::Mountain, false);
    let game = Simulator::from_snapshot(state);
    let view = PlayerView::from_simulator(&game, A).unwrap();
    let mut nav = view.spatial_queries(Default::default());
    assert!(nav.route(ship, plot(5)).is_none());
}

#[test]
fn a_great_admiral_and_ship_both_stay_at_sea_as_separate_units() {
    let (sim, [ship, soldier, ram, builder]) = landing();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.remove_unit(builder);
    let kind = stock_rules()
        .units
        .iter()
        .find(|u| u.key == "great_admiral")
        .unwrap()
        .kind;
    let admiral = spawn(&mut w, A, kind, 3);
    w.link_escort(ship, admiral);
    let mut game = Simulator::from_snapshot(state);
    {
        let view = PlayerView::from_simulator(&game, A).unwrap();
        let mut nav = view.spatial_queries(Default::default());
        for id in [ship, soldier, ram, admiral] {
            assert!(view.can_step(id, plot(4)));
            assert!(nav.route(id, plot(4)).is_some());
        }
    }
    game.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: admiral,
            to: plot(4),
        }),
    )
    .unwrap();
    for id in [ship, admiral] {
        assert_group(&game, &[id]);
        assert_eq!(game.state().units().get(id).unwrap().plot, plot(3));
    }
    assert_group(&game, &[soldier, ram]);
    for id in [soldier, ram] {
        assert_eq!(game.state().units().get(id).unwrap().plot, plot(4));
    }
}

#[test]
fn movement_places_the_guard_first_and_rebuilds_a_captive_without_grants() {
    for compatible in [true, false] {
        let (mut sim, (guard, charge, captive)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 19);
            w.set_war(A, B, true);
            let guard = spawn(w, A, UnitKind::Warrior, 7);
            let charge = spawn(
                w,
                A,
                if compatible {
                    UnitKind::BatteringRam
                } else {
                    UnitKind::Settler
                },
                7,
            );
            w.link_escort(charge, guard);
            let captive = spawn(w, B, UnitKind::Builder, 8);
            w.set_unit_hp(captive, 66);
            w.set_unit_charges(captive, 1);
            w.set_unit_xp(captive, 17);
            w.set_unit_experience_percent(captive, 50);
            (guard, charge, captive)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        for id in [guard, charge] {
            assert!(v.can_step(id, plot(8)));
            assert!(
                v.spatial_queries(Default::default())
                    .route(id, plot(8))
                    .is_some()
            );
        }
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: charge,
                to: plot(8),
            }),
        )
        .unwrap();
        assert_group(&sim, &[charge, guard]);
        let s = sim.state();
        assert!(s.units().get(captive).is_none());
        assert_eq!(s.unit_grants(captive), Default::default());
        let replacement = s.units().iter().find(|(_, v)| v.kind == UnitKind::Builder);
        assert_eq!(replacement.is_some(), compatible);
        if let Some((id, v)) = replacement {
            assert_eq!(s.captured_from(id), Some(B));
            assert_eq!(
                (v.plot, v.owner, v.hp, v.charges, v.xp),
                (plot(8), A, 66, 1, 0)
            );
            assert_eq!(s.unit_grants(id), Default::default());
            assert!(v.movement.is_zero() && v.acted_this_turn && v.escort.is_none());
            assert!(s.arrival_order(guard) < s.arrival_order(id));
        }
    }
}

#[test]
fn melee_places_the_whole_group_after_resolving_garrison_and_clears_lost_levy() {
    for city in [true, false] {
        let (mut sim, (guard, charge, target, captive)) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                found(w, A, 2);
                found(w, B, 19);
                found(w, C, 14);
                w.set_war(A, B, true);
                if city {
                    let c = found(w, B, 8);
                    w.set_city_hp(c, 1);
                }
                let guard = spawn(w, A, UnitKind::Warrior, 7);
                let charge = spawn(w, A, UnitKind::BatteringRam, 7);
                w.link_escort(charge, guard);
                let target = spawn(w, B, UnitKind::Warrior, 8);
                w.set_unit_hp(target, 1);
                w.add_levy(c6_sim::state::diplomacy::Levy {
                    counter_active: true,
                    city_state: C,
                    commander: B,
                    expires: 30,
                    units: vec![target],
                });
                let captive = spawn(w, B, UnitKind::Builder, 8);
                w.link_escort(target, captive);
                (guard, charge, target, captive)
            },
        );
        attack(&mut sim, guard, 8);
        assert_group(&sim, &[charge, guard]);
        let s = sim.state();
        for id in [guard, charge] {
            let u = s.units().get(id).unwrap();
            assert_eq!(u.plot, plot(8));
            assert!(u.movement.is_zero() && u.has_moved);
        }
        assert!(!s.diplomacy().is_levied(target));
        assert!(s.units().get(target).is_none());
        assert!(s.units().get(captive).is_none());
        assert!(!s.units().iter().any(|(_, v)| v.kind == UnitKind::Builder));
        assert!(s.units().get(guard).unwrap().xp > 0);
        assert_eq!(s.units().get(charge).unwrap().xp, 0);
    }
}

#[test]
fn a_solo_melee_victor_can_capture_a_second_occupant_but_civilians_do_not_spend_attacks() {
    for defended in [true, false] {
        let (mut sim, (guard, captive)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 19);
            w.set_war(A, B, true);
            if defended {
                let target = spawn(w, B, UnitKind::Warrior, 8);
                w.set_unit_hp(target, 1);
            }
            (
                spawn(w, A, UnitKind::Warrior, 7),
                spawn(w, B, UnitKind::Builder, 8),
            )
        });
        attack(&mut sim, guard, 8);
        let s = sim.state();
        assert!(s.units().get(captive).is_none());
        let replacement = *s.players().get(A).unwrap().units.last().unwrap();
        assert_eq!(s.captured_from(replacement), Some(B));
        let u = s.units().get(guard).unwrap();
        assert_eq!(u.plot, plot(8));
        assert_eq!(u.attacks_remaining, u8::from(!defended));
        assert_eq!(
            u.movement,
            if defended {
                MovementPoints::ZERO
            } else {
                MovementPoints::ONE
            }
        );
        assert_eq!(u.xp > 0, defended);
    }
}

#[test]
fn remaining_attacks_preserve_independent_pools_until_the_last_shot() {
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 19);
        w.set_war(A, B, true);
        let guard = spawn(w, A, UnitKind::Archer, 7);
        let charge = spawn(w, A, UnitKind::Builder, 7);
        w.set_unit_attacks_remaining(guard, 2);
        w.set_unit_movement(charge, MovementPoints::ONE);
        w.link_escort(charge, guard);
        spawn(w, B, UnitKind::Infantry, 9);
        (guard, charge)
    });
    for last in [false, true] {
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker: guard,
                plot: plot(9),
                mode: AttackMode::Ranged,
            }),
        )
        .unwrap();
        assert_group(&sim, &[charge, guard]);
        let pools = [guard, charge].map(|id| sim.state().units().get(id).unwrap().movement);
        assert_eq!(
            pools,
            if last {
                [MovementPoints::ZERO; 2]
            } else {
                [MovementPoints::from_whole(2), MovementPoints::ONE]
            }
        );
    }
}

#[test]
fn a_retreating_civilian_keeps_its_identity_and_an_engineer_is_not_capturable() {
    let rules = stock_rules();
    for retreat in [true, false] {
        let kind = rules
            .units
            .iter()
            .find(|d| {
                d.key
                    == if retreat {
                        "naturalist"
                    } else {
                        "military_engineer"
                    }
            })
            .unwrap()
            .kind;
        let (mut sim, (guard, target)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 19);
            w.set_war(A, B, true);
            (spawn(w, A, UnitKind::Warrior, 7), spawn(w, B, kind, 8))
        });
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: guard,
                to: plot(8),
            }),
        )
        .unwrap();
        let s = sim.state();
        if retreat {
            let u = s.units().get(target).unwrap();
            assert_eq!(
                (u.plot, u.owner, u.movement),
                (plot(19), B, MovementPoints::ZERO)
            );
        } else {
            assert!(!s.units().iter().any(|(_, u)| u.kind == kind));
        }
    }
}

#[test]
fn escort_mobility_shares_only_the_escorts_own_exemptions() {
    use c6_rules::training::Training;
    let r = stock_rules();
    let promotion = r
        .promotions
        .iter()
        .find(|p| p.key == "escort_mobility")
        .unwrap()
        .kind;
    for (shares, alpine, whole) in [(false, true, 2), (true, false, 2), (true, true, 1)] {
        let (mut sim, (horse, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            let horse = spawn(w, A, UnitKind::Horseman, 4);
            let builder = spawn(w, A, UnitKind::Builder, 4);
            w.set_terrain(plot(5), Terrain::Grassland, true);
            if shares {
                w.grant_unit_promotion(horse, promotion.index());
            }
            if alpine {
                w.add_unit_training(horse, Training::Alpine);
            }
            (horse, builder)
        });
        link(&mut sim, horse, builder);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        for id in [horse, builder] {
            let cost = c6_sim::movement::prepare_step(sim.state(), A, id, plot(5))
                .unwrap()
                .cost;
            assert_eq!(cost, MovementPoints::from_whole(whole));
            let step = v
                .spatial_queries(Default::default())
                .route(id, plot(5))
                .unwrap()[0];
            assert_eq!(
                step.remaining,
                MovementPoints::from_whole((if shares { 4 } else { 2 }) - whole)
            );
        }
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: builder,
                to: plot(5),
            }),
        )
        .unwrap();
        assert_group(&sim, &[horse, builder]);
    }
}

#[test]
fn cliffs_allow_embarkation_from_cities_or_with_commando() {
    let r = stock_rules();
    let commando = r
        .promotions
        .iter()
        .find(|p| p.key == "commando")
        .unwrap()
        .kind;
    for (city, promoted) in [(true, false), (false, true), (false, false)] {
        let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, if city { 4 } else { 1 });
            w.grant_tech(A, TechKind::Shipbuilding);
            let id = spawn(w, A, UnitKind::Warrior, 4);
            w.set_terrain(plot(5), Terrain::Coast, false);
            w.set_cliff(plot(4), c6_core::Direction::East);
            if promoted {
                w.grant_unit_promotion(id, commando.index());
            }
            id
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.can_step(id, plot(5)), city || promoted);
        assert_eq!(
            c6_sim::movement::prepare_step(sim.state(), A, id, plot(5)).is_ok(),
            city || promoted
        );
    }
}

#[test]
fn promotion_requires_no_queued_movement_operation() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        let id = spawn(w, A, UnitKind::Warrior, 4);
        w.set_unit_xp(id, 15);
        w.set_unit_orders(
            id,
            UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
                destination: plot(11),
                mode: c6_sim::state::MoveMode::Ordinary,
            }),
        );
        id
    });
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_promotions(unit)
            .next()
            .is_none()
    );
    assert!(
        sim.execute(
            A,
            Command::Unit(UnitOrder::PromoteUnit {
                unit,
                promotion: PromotionKind::Battlecry
            })
        )
        .is_err()
    );
}

mod duel;

mod captive_placement;

#[test]
fn parked_ship_gets_a_fresh_formation_after_a_shared_move_flag() {
    let (sim, [ship, land, ..]) = landing();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    // A new technology raises the maximum before the shore step.
    let tech = stock_rules()
        .techs
        .iter()
        .find(|d| d.key == "square_rigging")
        .unwrap()
        .kind;
    w.grant_tech(A, tech);
    let mut probe = Simulator::from_snapshot(w.state().clone());
    let order = || {
        Command::Movement(MovementOrder::MoveUnit {
            unit: land,
            to: plot(4),
        })
    };
    assert!(probe.execute(A, order()).is_err());
    for id in w.state().escort_group(ship).members() {
        w.set_unit_has_moved(id, true);
        w.set_unit_movement(id, MovementPoints::from_whole(3));
        w.set_unit_movement_start(id, w.unit(id).movement);
    }
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(A, order()).unwrap();
    let boat = sim.state().units().get(ship).unwrap();
    assert!(!boat.has_moved);
    assert_eq!(boat.plot, plot(3));
    assert_eq!(boat.movement, MovementPoints::from_whole(3));
    assert!(sim.state().units().get(land).unwrap().has_moved);
}

#[test]
fn naval_escort_crosses_a_coastal_city_without_disembarking() {
    let (sim, ship) = scenario(&[PlayerKind::Major; 2], |w| {
        for x in [3, 5] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        found(w, A, 4);
        found(w, B, 19);
        let ship = spawn(w, A, UnitKind::Galley, 3);
        let admiral = spawn(w, A, UnitKind::GreatAdmiral, 3);
        w.link_escort(ship, admiral);
        ship
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let mut nav = view.spatial_queries(Default::default());
    let path = nav.route(ship, plot(5)).unwrap();
    assert_eq!(path[0].plot, plot(4));
    assert_eq!(path.last().unwrap().turn, 0);
}
