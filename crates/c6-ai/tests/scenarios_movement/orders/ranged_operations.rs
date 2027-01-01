use super::*;
use c6_core::{BuildingKind, UnitKind};
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn fire(attacker: UnitId) -> Command {
    Command::Combat(CombatOrder::RangeAttack {
        attacker,
        plot: plot(7),
    })
}

fn encounter(kind: UnitKind) -> (Simulator, (UnitId, UnitId)) {
    scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        w.set_war(A, B, true);
        let shooter = spawn(w, A, kind, 5);
        w.set_unit_movement(shooter, MovementPoints::ZERO);
        (shooter, spawn(w, B, UnitKind::Warrior, 7))
    })
}

#[test]
fn held_shot_waits_for_refill_and_can_be_cancelled_across_restore() {
    let (mut sim, (unit, target)) = encounter(UnitKind::Archer);
    let v = view(&sim);
    assert!(c6_sim::combat::plot_order(sim.state(), v.actor(), unit, plot(7), false).is_ok());
    assert!(!v.can_attack(unit, AttackMode::Ranged, plot(7)));
    assert!(v.ranged_orders(unit).any(|p| p == plot(7)));
    assert!(!c6_sim::combat::plot_order(sim.state(), B, unit, plot(7), false).is_ok());
    sim.execute(A, fire(unit)).unwrap();
    assert_eq!(sim.state().units().get(target).unwrap().hp, 100);
    assert_eq!(
        view(&sim).own_unit(unit).unwrap().orders,
        UnitOrders::held(c6_sim::state::UnitOperation::RangeAttack { plot: plot(7) })
    );
    assert!(
        view(&sim).can_cancel(unit)
            && c6_sim::movement::orders::can_wake(sim.state(), view(&sim).actor(), unit)
    );
    let mut replay = restore(&sim);
    let mut canceled = restore(&sim);
    issue(&mut canceled, Cancel { unit });
    next(&mut canceled);
    assert_eq!(canceled.state().units().get(target).unwrap().hp, 100);
    next(&mut sim);
    next(&mut replay);
    assert_eq!(sim.state(), replay.state());
    assert!(sim.state().units().get(target).unwrap().hp < 100);
    assert!(!view(&sim).can_cancel(unit));
    assert_eq!(view(&sim).own_unit(unit).unwrap().attacks_remaining, 0);
    assert!(
        !c6_sim::combat::plot_order(sim.state(), view(&sim).actor(), unit, plot(7), false).is_ok()
    );
}

#[test]
fn held_operation_rechecks_the_plot_instead_of_following_a_unit() {
    for replace in [false, true] {
        let (mut sim, (unit, target)) = encounter(UnitKind::Archer);
        sim.execute(A, fire(unit)).unwrap();
        sim.execute(A, Command::EndTurn).unwrap();
        sim.execute(
            B,
            Command::Movement(MoveUnit {
                unit: target,
                to: plot(8),
            }),
        )
        .unwrap();
        let mut s = sim.snapshot();
        let replacement = replace.then(|| {
            spawn(
                &mut s.world_mut(&mut c6_sim::SimRuntime::setup()),
                B,
                UnitKind::Warrior,
                7,
            )
        });
        let mut sim = Simulator::from_snapshot(s);
        sim.execute(B, Command::EndTurn).unwrap();
        assert_eq!(sim.state().units().get(target).unwrap().hp, 100);
        assert!(!view(&sim).can_cancel(unit));
        assert_eq!(
            c6_sim::movement::orders::ready_to_move(sim.state(), view(&sim).actor(), unit),
            !replace
        );
        if let Some(id) = replacement {
            assert!(sim.state().units().get(id).unwrap().hp < 100);
        }
    }
}

#[test]
fn setup_and_visibility_gate_the_order_even_while_held() {
    for kind in [
        UnitKind::Catapult,
        UnitKind::Warrior,
        UnitKind::BatteringRam,
    ] {
        let (sim, (unit, _)) = encounter(kind);
        assert!(
            !c6_sim::combat::plot_order(sim.state(), view(&sim).actor(), unit, plot(7), false)
                .is_ok()
        );
        assert!(sim.validate(A, &fire(unit)).is_err());
    }
    let (sim, (unit, _)) = encounter(UnitKind::Archer);
    assert!(
        !c6_sim::combat::plot_order(sim.state(), view(&sim).actor(), unit, plot(16), false).is_ok()
    );
    assert!(
        !c6_sim::combat::plot_order(sim.state(), view(&sim).actor(), unit, PlotId::NONE, false)
            .is_ok()
    );
}

#[test]
fn unspent_bombard_order_matches_direct_forecast_and_resolution_with_spent_support() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        let city = found(w, B, 7);
        w.set_war(A, B, true);
        w.add_city_building(city, BuildingKind::AncientWalls);
        w.set_city_outer_hp(city, 100);
        w.set_city_outer_max_hp(city, 100);
        let unit = spawn(w, A, UnitKind::Catapult, 5);
        let support = spawn(w, A, UnitKind::BatteringRam, 5);
        w.link_escort(unit, support);
        w.set_unit_movement(support, MovementPoints::ZERO);
        unit
    });
    let mut other = restore(&sim);
    let option = view(&sim)
        .iter_legal_attacks(unit)
        .collect::<Vec<_>>()
        .into_iter()
        .find(|a| a.target_plot == plot(7))
        .unwrap();
    assert_eq!(option.mode, AttackMode::Bombard);
    assert_eq!(option.forecast.defender_damage, 1);
    assert!(option.forecast.wall_damage > 1);
    let direct = Command::Combat(CombatOrder::Attack {
        attacker: unit,
        mode: option.mode,
        plot: plot(7),
    });
    sim.execute(A, fire(unit)).unwrap();
    other.execute(A, direct).unwrap();
    assert_eq!(sim.state(), other.state());
}

#[test]
fn visible_attack_and_exploration_goals_can_cross_unseen_intermediates() {
    let mut observed = None;
    for terrain in [Terrain::Grassland, Terrain::Mountain] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_war(A, B, true);
            spawn(w, A, UnitKind::Warrior, 12);
            spawn(w, B, UnitKind::Warrior, 11);
            w.set_terrain(plot(6), terrain, false);
            spawn(w, A, UnitKind::Horseman, 3)
        });
        let v = view(&sim);
        assert!(!v.is_discovered(plot(6)) && v.is_visible(plot(11)));
        let mut q = v.spatial_queries(Default::default());
        let paths = (
            q.ordered(unit, plot(11), MovePolicy::PREVIEW)
                .unwrap()
                .to_vec(),
            q.ordered(unit, plot(10), MovePolicy::explore(true, true))
                .unwrap()
                .to_vec(),
        );
        assert!(paths.0.iter().any(|step| step.plot == plot(6)));
        if let Some(before) = observed {
            assert_eq!(before, paths);
        }
        observed = Some(paths);
        let mut replay = restore(&sim);
        let order = Command::Movement(AttackMove {
            unit,
            destination: plot(11),
        });
        sim.execute(A, order.clone()).unwrap();
        replay.execute(A, order).unwrap();
        assert_eq!(sim.state(), replay.state());
        assert!(view(&sim).is_discovered(plot(6)));
    }
}

#[test]
fn district_knowledge_and_influence_count_the_center_once_before_battle_adjustments() {
    for remaining in [0, 100] {
        let (sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_terrain(plot(7), Terrain::Grassland, true);
            let city = found(w, B, 7);
            w.set_war(A, B, true);
            w.add_city_building(city, BuildingKind::AncientWalls);
            w.set_city_hp(city, w.cities().get(city).unwrap().max_hp / 2);
            w.set_city_outer_max_hp(city, 100);
            w.set_city_outer_hp(city, remaining);
            (city, spawn(w, A, UnitKind::Archer, 5))
        });
        let v = view(&sim);
        let id = sim.state().board().district(plot(7)).unwrap();
        let (q8, walls, shot) = c6_sim::combat::district_ratings(sim.state(), id).unwrap();
        let rating = q8 / 256;
        assert_eq!(walls, remaining > 0);
        assert_eq!(
            v.visible_city_defenses(city).next().unwrap().1,
            (rating - if walls { 0 } else { 10 }).max(0)
        );
        let influence = v.spatial_queries(Default::default()).observed_influence();
        assert_eq!(influence[plot(7).index()], rating as u16);
        assert_eq!(
            influence[plot(6).index()],
            if walls { shot as u16 } else { 1 }
        );
        let hit = v
            .iter_legal_attacks(unit)
            .collect::<Vec<_>>()
            .into_iter()
            .find(|a| a.target_plot == plot(7))
            .unwrap();
        assert_eq!(hit.forecast.defender_strength, rating + 3 - 5);
    }
}

#[test]
fn garrison_contributes_to_excess_strength_but_not_the_threat_baseline() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 5);
        w.set_highest_melee_strength(A, 35);
        let guard = spawn(w, A, UnitKind::Swordsman, 5);
        w.set_unit_hp(guard, 50);
        city
    });
    let v = view(&sim);
    let (defense, bonus) = v.own_city_defense_profile(city).unwrap();
    assert_eq!(defense, 30 + bonus);
    assert_eq!(
        v.own_city_threat_profile(city),
        Some((25 + bonus, (5 + bonus) * 256))
    );
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .own_city_threat_profile(city)
            .is_none()
    );
}

#[test]
fn a_knights_influence_stops_at_an_unfinished_encampment() {
    for (origin, building) in [(5, false), (5, true), (8, false), (8, true)] {
        let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 10);
            found(w, B, 1);
            spawn(w, A, UnitKind::Builder, 4);
            spawn(w, B, UnitKind::Knight, origin);
            spawn(w, B, UnitKind::Builder, 7);
            w.set_war(A, B, true);
            w.claim_plot_for_city(city, plot(8));
            if building {
                w.insert_district(c6_sim::state::District {
                    construction_cost: 0,
                    suspended_progress: 0,
                    suspended_fraction: 0,
                    repair_air_slots: 0,
                    extra_regional_range: 0,
                    extra_regional_production: 0,
                    extra_regional_entertainment: 0,
                    strikes_remaining: 0,
                    last_damage_turn: None,
                    id: c6_core::DistrictId::NONE,
                    city,
                    kind: c6_core::DistrictKind::Encampment,
                    plot: plot(8),
                    completed: false,
                    pillaged: false,
                    hp: 100,
                    max_hp: 100,
                    outer_hp: 0,
                    outer_max_hp: 0,
                });
            }
        });
        let influence = view(&sim)
            .spatial_queries(Default::default())
            .observed_influence();
        assert_eq!(influence[plot(7).index()] == 0, building && origin == 8);
        assert_eq!(influence[plot(9).index()] == 0, building);
    }
}
