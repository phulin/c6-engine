use super::*;
use c6_core::RouteTier;
use c6_rules::Feature;
use c6_sim::BuilderAction::{self, *};

fn action(builder: UnitId, action: BuilderAction) -> Command {
    Command::Unit(UnitOrder::BuilderAction { builder, action })
}

#[test]
fn adjacent_tunnel_checks_its_origin_and_installs_the_best_unit_route_for_free() {
    let ids = stock_rules().1;
    for (rail, water, fallout, valid) in [
        (false, false, false, true),
        (true, false, false, true),
        (false, true, false, false),
        (true, false, true, false),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            let mut p = w.player_mut(A).unwrap();
            p.insert_tech(ids.chemistry);
            if rail {
                p.insert_tech(ids.steam_power);
            }
            w.set_terrain(plot(7), Terrain::Mountain, false);
            if water {
                w.set_terrain(plot(6), Terrain::Coast, false);
            }
            if fallout {
                w.set_fallout(plot(6), 4);
            }
            let unit = spawn(w, A, ids.military_engineer, 6);
            w.edit_unit(unit, |u| u.embarked = water);
            unit
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.can_build_tunnel(unit, plot(7)), valid);
        assert!(!view.can_build_tunnel(unit, plot(5)));
        assert!(!view.legal_improvements(unit).contains(&ids.mountain_tunnel));
        let order = Command::Unit(UnitOrder::BuildTunnel {
            engineer: unit,
            mountain: plot(7),
        });
        let before = sim.snapshot();
        assert_eq!(sim.execute(A, order).is_ok(), valid);
        if !valid {
            assert_eq!(sim.state(), &before);
            continue;
        }
        let b = sim.state().board();
        assert_eq!(b.improvement_owner(plot(7)), Some(A));
        assert_eq!(b.owner(plot(7)), None);
        assert_eq!(b.improvement(plot(7)), Some(ids.mountain_tunnel));
        assert_eq!(
            b.route(plot(7)),
            if rail {
                RouteTier::Railroad
            } else {
                RouteTier::Ancient
            }
        );
        assert_eq!(sim.state().units().get(unit).unwrap().charges, 1);
        for k in [ids.coal, ids.iron] {
            assert_eq!(sim.state().players().get(A).unwrap().strategic_amount(k), 0);
        }
    }
}

#[test]
fn silo_requires_clear_flat_or_volcanic_land_and_checks_resource_visibility() {
    let (r, ids) = stock_rules();
    for (hill, feature, iron, revealed, valid) in [
        (true, Feature::None, false, false, false),
        (true, Feature::VolcanicSoil, false, false, true),
        (false, Feature::Woods, false, false, false),
        (false, Feature::None, true, false, true),
        (false, Feature::None, true, true, false),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            w.player_mut(A).unwrap().insert_tech(ids.rocketry);
            w.set_terrain(plot(3), Terrain::Grassland, hill);
            w.set_feature(plot(3), feature);
            if iron {
                w.set_resource(plot(3), ids.iron);
            }
            if revealed {
                w.player_mut(A)
                    .unwrap()
                    .insert_tech(r.resource(ids.iron).reveal_tech.unwrap());
            }
            spawn(w, A, ids.military_engineer, 3)
        });
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .legal_improvements(unit)
                .contains(&ids.missile_silo),
            valid
        );
        assert_eq!(
            sim.execute(
                A,
                Command::Unit(UnitOrder::ImproveTile {
                    builder: unit,
                    improvement: ids.missile_silo
                })
            )
            .is_ok(),
            valid
        );
    }
}

#[test]
fn suzerain_builds_a_silo_but_outside_territory_improvements_require_neutral_or_own_land() {
    let (r, ids) = stock_rules();
    let (mut sim, unit) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 19);
            found(w, C, 11);
            w.set_met(A, C);
            w.add_envoys(A, C, 3);
            let mut p = w.player_mut(A).unwrap();
            for t in [
                ids.rocketry,
                ids.flight,
                ids.chemistry,
                r.improvement(ids.fort).prereq_tech.unwrap(),
            ] {
                p.insert_tech(t);
            }
            spawn(w, A, ids.military_engineer, 10)
        },
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let legal = view.legal_improvements(unit);
    assert!(legal.contains(&ids.missile_silo));
    assert!(!legal.contains(&ids.fort));
    assert!(!legal.contains(&ids.airstrip));
    sim.execute(
        A,
        Command::Unit(UnitOrder::ImproveTile {
            builder: unit,
            improvement: ids.missile_silo,
        }),
    )
    .unwrap();
    let b = sim.state().board();
    assert_eq!(b.owner(plot(10)), Some(C));
    assert_eq!(b.improvement_owner(plot(10)), Some(A));
    assert_eq!(b.outside_improvements(), &[plot(10)]);
}

#[test]
fn improvement_repair_and_removal_have_distinct_ownership_and_fallout_rules() {
    let ids = stock_rules().1;
    for (x, builder, fallout, repair, remove) in [
        (3, A, true, true, false),
        (7, B, false, true, false),
        (7, A, false, true, true),
        (11, C, false, true, true),
        (17, B, false, false, false),
        (17, A, false, false, true),
    ] {
        let (sim, id) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                found(w, A, 2);
                found(w, B, 18);
                found(w, C, 12);
                w.set_met(A, C);
                w.add_envoys(A, C, 3);
                w.set_improvement_by(plot(x), ids.mine, Some(builder));
                w.set_improvement_pillaged(plot(x), true);
                if fallout {
                    w.set_fallout(plot(x), 4);
                }
                spawn(w, A, ids.military_engineer, x)
            },
        );
        for (op, valid) in [(RepairImprovement, repair), (RemoveImprovement, remove)] {
            let mut branch =
                Simulator::from_snapshot(sim.snapshot()).with_runtime_verification(true);
            let view = PlayerView::from_simulator(&branch, A).unwrap();
            assert_eq!(view.builder_action_yields(id, op).is_some(), valid);
            assert_eq!(branch.execute(A, action(id, op)).is_ok(), valid);
            if !valid {
                assert_eq!(branch.state(), sim.state());
                continue;
            }
            let b = branch.state().board();
            assert!(!b.is_improvement_pillaged(plot(x)));
            assert_eq!(
                b.improvement(plot(x)),
                (op == RepairImprovement).then_some(ids.mine)
            );
            assert_eq!(
                b.improvement_owner(plot(x)),
                (op == RepairImprovement).then_some(builder)
            );
            let u = branch.state().units().get(id).unwrap();
            assert!(u.movement.is_zero() && u.acted_this_turn);
            assert_eq!(u.charges, 2);
        }
    }
}

#[test]
fn route_pillage_uses_war_and_movement_rules_but_has_no_plunder_and_preserves_the_improvement() {
    let ids = stock_rules().1;
    for (x, war, q8, legal) in [
        (3, false, 512, false),
        (8, false, 511, false),
        (8, false, 512, true),
        (16, true, 512, false),
        (17, false, 512, false),
        (17, true, 512, true),
    ] {
        let (mut sim, (unit, engineer)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            w.set_met(A, B);
            if war {
                w.set_war(A, B, true);
            }
            w.set_route(plot(x), RouteTier::Railroad);
            if x != 16 {
                w.set_improvement(plot(x), ids.mine);
            }
            let unit = spawn(w, A, ids.warrior, x);
            w.edit_unit(unit, |u| u.movement = MovementPoints::from_q8(q8));
            (unit, spawn(w, A, ids.military_engineer, x))
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(view.can_pillage_route(unit), legal);
        assert!(!view.can_pillage_route(engineer));
        assert!(!view.can_repair_route(engineer));
        let gold = sim.state().players().get(A).unwrap().gold;
        let order = Command::Combat(CombatOrder::PillageRoute { unit });
        assert_eq!(sim.execute(A, order).is_ok(), legal);
        if !legal {
            continue;
        }
        assert_eq!(sim.state().players().get(A).unwrap().gold, gold);
        assert!(sim.state().units().get(unit).unwrap().movement.is_zero());
        let b = sim.state().board();
        assert_eq!(b.route(plot(x)), RouteTier::None);
        assert_eq!(b.route_tier(plot(x)), RouteTier::Railroad);
        assert!(!b.is_improvement_pillaged(plot(x)));
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_repair_route(engineer)
        );
        sim.execute(A, Command::Unit(UnitOrder::RepairRoute { unit: engineer }))
            .unwrap();
        assert_eq!(sim.state().board().route(plot(x)), RouteTier::Railroad);
        let engineer = sim.state().units().get(engineer).unwrap();
        assert_eq!(engineer.charges, 2);
        assert!(engineer.movement.is_zero());
    }
}

#[test]
fn religious_charges_do_not_repair_and_advanced_route_pillage_costs_one_move() {
    let (r, ids) = stock_rules();
    let (mut sim, (raider, missionary)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 16);
        w.set_route(plot(8), RouteTier::Classical);
        let unit = spawn(w, A, ids.horseman, 8);
        let promotion = r
            .promotions
            .iter()
            .find(|p| p.key == "depredation")
            .unwrap()
            .kind;
        w.edit_unit(unit, |u| {
            u.promotions.insert(promotion.index());
        });
        (unit, spawn(w, A, ids.missionary, 8))
    });
    let moves = sim.state().units().get(raider).unwrap().movement;
    sim.execute(
        A,
        Command::Combat(CombatOrder::PillageRoute { unit: raider }),
    )
    .unwrap();
    assert_eq!(
        sim.state().units().get(raider).unwrap().movement,
        moves.spend(MovementPoints::from_whole(1))
    );
    assert!(sim.state().units().get(missionary).unwrap().charges > 0);
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_repair_route(missionary)
    );
    assert!(
        sim.execute(
            A,
            Command::Unit(UnitOrder::RepairRoute { unit: missionary })
        )
        .is_err()
    );
}

#[test]
fn engineers_legions_and_toa_can_clear_woods_but_harvesting_needs_a_civilian() {
    let (r, ids) = stock_rules();
    let legion = r
        .units
        .iter()
        .find(|d| d.key == "roman_legion")
        .unwrap()
        .kind;
    let toa = r
        .leader(Some(c6_rules::Leader::Kupe))
        .unwrap()
        .unit(ids.swordsman);
    for kind in [legion, ids.military_engineer, toa] {
        let (mut sim, (chopper, harvester)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 16);
            w.player_mut(A).unwrap().insert_tech(ids.mining);
            w.player_mut(A)
                .unwrap()
                .insert_tech(r.resource(ids.wheat).harvest.unwrap().tech);
            w.set_feature(plot(3), Feature::Woods);
            w.set_resource(plot(1), ids.wheat);
            (spawn(w, A, kind, 3), spawn(w, A, kind, 1))
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(
            view.builder_action_yields(chopper, RemoveFeature)
                .unwrap()
                .production
                > 0
        );
        assert!(
            view.builder_action_yields(harvester, HarvestResource)
                .is_none()
        );
        sim.execute(A, action(chopper, RemoveFeature)).unwrap();
        assert_eq!(sim.state().board().feature(plot(3)), Feature::None);
        let u = sim.state().units().get(chopper).unwrap();
        assert_eq!(u.charges, r.unit(kind).charges - 1);
        assert!(u.movement.is_zero());
    }
}

#[path = "engineering/improvements.rs"]
mod improvements;
