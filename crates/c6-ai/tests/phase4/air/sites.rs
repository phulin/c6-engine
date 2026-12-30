use super::*;
use c6_core::DistrictId;
use c6_core::{BuildingKind, DistrictKind, ImprovementKind, UnitKind};
use c6_sim::CombatOrder;
use c6_sim::state::District;
use combat::{CombatForecast, CombatTarget};

fn site(w: &mut WorldMut<'_>, city: CityId, defensible: bool) -> DistrictId {
    let hp = if defensible { 100 } else { 0 };
    let center = w.state().board().district(plot(7)).unwrap();
    let template = *w.state().districts().get(center).unwrap();
    w.insert_district(District {
        city,
        plot: plot(6),
        kind: if defensible {
            DistrictKind::Encampment
        } else {
            DistrictKind::Campus
        },
        hp,
        max_hp: hp,
        ..template
    })
}

fn strike(attacker: UnitId, mode: AttackMode) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        mode,
        plot: plot(6),
    })
}

fn preview(
    sim: &Simulator,
    plane: UnitId,
    mode: AttackMode,
) -> Option<(CombatTarget, CombatForecast)> {
    let view = PlayerView::from_simulator(sim, A).unwrap();
    let option = view
        .iter_legal_attacks(plane)
        .collect::<Vec<_>>()
        .into_iter()
        .find(|p| p.target_plot == plot(6) && p.mode == mode);
    assert_eq!(option.is_some(), view.can_attack(plane, mode, plot(6)));
    assert_eq!(
        option.is_some(),
        sim.validate(A, &strike(plane, mode)).is_ok()
    );
    option.map(|o| (o.target, o.forecast))
}

#[test]
fn encampment_precedes_occupants_and_has_independent_wall_and_garrison_damage() {
    for (kind, mode) in [
        (UnitKind::Fighter, AttackMode::Ranged),
        (UnitKind::Bomber, AttackMode::Bombard),
    ] {
        let (mut sim, (plane, city, fort, infantry)) = scenario(&[PlayerKind::Major; 2], |w| {
            let base = found(w, A, 3);
            let city = found(w, B, 7);
            w.set_war(A, B, true);
            let plane = train(w, base, kind);
            let fort = site(w, city, true);
            w.edit_district(fort, |d| d.hp = 70);
            w.set_terrain(plot(6), Terrain::Grassland, true);
            w.add_city_building(city, BuildingKind::AncientWalls);
            w.edit_city(city, |c| {
                c.outer_max_hp = 100;
                c.outer_hp = 20;
            });
            let infantry = spawn(w, B, UnitKind::Infantry, 6);
            w.edit_unit(infantry, |u| u.hp = 50);
            spawn(w, B, UnitKind::Builder, 6);
            (plane, city, fort, infantry)
        });
        let (target, f) = preview(&sim, plane, mode).unwrap();
        assert_eq!(target, CombatTarget::District(fort));
        // 75 infantry, -5 wounds, +3 hills, +3 walls, +2 district, +3 Palace,
        // -30% of the 10-point damage modifier, retained at Q8.
        assert_eq!(f.defender_strength, 78);
        assert_eq!(
            f.attacker_strength,
            if kind == UnitKind::Fighter { 83 } else { 110 }
        );
        assert_eq!(f.defender_damage, 1);
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        rng.below(12);
        sim.execute(A, strike(plane, mode)).unwrap();
        assert_eq!(sim.state().rng().gameplay, rng);
        let d = sim.state().districts().get(fort).unwrap();
        assert_eq!(d.hp, 69);
        assert_eq!(d.outer_max_hp, 100);
        assert!(d.outer_hp < 100);
        if kind == UnitKind::Fighter {
            assert!(d.outer_hp >= 50);
        }
        assert_eq!(sim.state().units().get(infantry).unwrap().hp, 50);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!((c.hp, c.outer_hp), (200, 20));
        assert_eq!(sim.state().units().get(plane).unwrap().xp, 3);
    }
}

#[test]
fn bombers_pillage_costliest_building_then_district_without_taking_ground_plunder() {
    let (mut sim, (plane, city, district)) = scenario(&[PlayerKind::Major; 2], |w| {
        let base = found(w, A, 3);
        let city = found(w, B, 7);
        w.set_war(A, B, true);
        let plane = train(w, base, UnitKind::Bomber);
        w.edit_unit(plane, |u| u.attacks_remaining = 4);
        let district = site(w, city, false);
        w.add_city_building(city, BuildingKind::Library);
        w.add_city_building(city, BuildingKind::University);
        w.edit_city(city, |c| {
            c.building_plots.extend([
                (BuildingKind::Library, plot(6)),
                (BuildingKind::University, plot(6)),
            ])
        });
        (plane, city, district)
    });
    let rng = sim.state().rng().gameplay;
    for i in 0..4 {
        let (target, f) = preview(&sim, plane, AttackMode::Bombard).unwrap();
        assert_eq!(target, CombatTarget::Location(plot(6)));
        assert_eq!(f.pillaged, i < 3);
        assert_eq!(f.defender_damage, 0);
        sim.execute(A, strike(plane, AttackMode::Bombard)).unwrap();
        let c = sim.state().cities().get(city).unwrap();
        assert!(
            c.pillaged_buildings
                .contains(BuildingKind::University.index())
        );
        assert_eq!(
            c.pillaged_buildings.contains(BuildingKind::Library.index()),
            i >= 1
        );
        assert_eq!(
            sim.state().districts().get(district).unwrap().pillaged,
            i >= 2
        );
        assert_eq!(sim.state().rng().gameplay, rng);
    }
}

#[test]
fn air_pillage_uses_the_primary_layer_and_tests_civilians_after_ranking() {
    for (builder, soldier, expected) in [
        (false, false, true),
        (true, false, false),
        (true, true, true),
    ] {
        let (mut sim, (plane, defender)) = scenario(&[PlayerKind::Major; 2], |w| {
            let base = found(w, A, 3);
            found(w, B, 7);
            w.set_war(A, B, true);
            let plane = train(w, base, UnitKind::Bomber);
            w.set_improvement(plot(6), ImprovementKind::Farm);
            spawn(w, B, UnitKind::Trader, 6);
            spawn(w, B, UnitKind::Missionary, 6);
            if builder {
                spawn(w, B, UnitKind::Builder, 6);
            }
            let defender = soldier.then(|| spawn(w, B, UnitKind::Warrior, 6));
            (plane, defender)
        });
        let preview = preview(&sim, plane, AttackMode::Bombard);
        assert_eq!(preview.is_some(), expected);
        if expected {
            let (target, f) = preview.unwrap();
            assert_eq!(
                target,
                defender.map_or(CombatTarget::Location(plot(6)), CombatTarget::Unit)
            );
            assert_eq!(f.pillaged, !soldier);
            sim.execute(A, strike(plane, AttackMode::Bombard)).unwrap();
            assert_eq!(
                sim.state().board().is_improvement_pillaged(plot(6)),
                !soldier
            );
        }
    }
}

#[test]
fn defenses_can_abort_a_pillage_after_takeoff_but_superfortress_can_still_follow_through() {
    let rules = stock_rules();
    let promotion = rules
        .promotions
        .iter()
        .position(|p| p.key == "superfortress")
        .unwrap();
    for (hp, advanced, legal, pillaged) in [
        (49, false, false, false),
        (70, false, true, false),
        (70, true, true, true),
        (1, true, true, false),
    ] {
        let (mut sim, (plane, aa)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 3);
            found(w, B, 7);
            w.set_war(A, B, true);
            let plane = train(w, home, UnitKind::Bomber);
            w.edit_unit(plane, |u| {
                u.hp = hp;
                if advanced {
                    u.promotions.insert(promotion);
                }
            });
            w.set_improvement(plot(6), ImprovementKind::Mine);
            let aa = spawn(w, B, UnitKind::AntiairGun, 7);
            (plane, aa)
        });
        let result = preview(&sim, plane, AttackMode::Bombard);
        assert_eq!(result.is_some(), legal);
        if !legal {
            continue;
        }
        let (target, f) = result.unwrap();
        assert_eq!(target, CombatTarget::Location(plot(6)));
        assert_eq!(f.pillaged, pillaged);
        assert!(f.attacker_damage > 0);
        let mut rng = sim.state().rng().gameplay;
        rng.below(12);
        let gold = sim.state().players().get(A).unwrap().gold;
        sim.execute(A, strike(plane, AttackMode::Bombard)).unwrap();
        let s = sim.state();
        assert_eq!(s.rng().gameplay, rng);
        assert_eq!(s.board().is_improvement_pillaged(plot(6)), pillaged);
        assert_eq!(s.units().get(aa).unwrap().hp, 100);
        assert_eq!(s.players().get(A).unwrap().gold, gold);
        if hp == 1 {
            assert!(s.units().get(plane).is_none());
        } else {
            let u = s.units().get(plane).unwrap();
            assert!(u.hp < 50 && u.movement.is_zero());
        }
    }
}

#[test]
fn noncombat_sites_reject_fighters_incomplete_districts_and_damaged_or_impassable_improvements() {
    for case in 0..5 {
        let (sim, plane) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 3);
            let city = found(w, B, 7);
            if case != 4 {
                w.set_war(A, B, true);
            }
            let plane = train(
                w,
                home,
                if case == 0 {
                    UnitKind::Fighter
                } else {
                    UnitKind::Bomber
                },
            );
            if case == 1 {
                let id = site(w, city, false);
                w.edit_district(id, |d| d.completed = false);
            } else {
                w.set_improvement(plot(6), ImprovementKind::Mine);
                if case == 2 {
                    w.set_improvement_pillaged(plot(6), true);
                }
                if case == 3 {
                    w.set_terrain(plot(6), Terrain::Mountain, false);
                }
            }
            plane
        });
        let mode = if case == 0 {
            AttackMode::Ranged
        } else {
            AttackMode::Bombard
        };
        assert!(preview(&sim, plane, mode).is_none());
    }
}

#[test]
fn lethal_aa_does_not_cancel_garrison_damage_or_automatically_pillage_the_encampment() {
    let (mut sim, (plane, id)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let city = found(w, B, 7);
        w.set_war(A, B, true);
        let plane = train(w, home, UnitKind::Bomber);
        w.edit_unit(plane, |u| u.hp = 1);
        let id = site(w, city, true);
        w.edit_district(id, |d| d.hp = 1);
        spawn(w, B, UnitKind::AntiairGun, 6);
        (plane, id)
    });
    let (target, f) = preview(&sim, plane, AttackMode::Bombard).unwrap();
    assert_eq!(target, CombatTarget::District(id));
    assert!(f.attacker_damage >= 1 && f.defender_damage >= 1);
    let mut rng = sim.state().rng().gameplay;
    for _ in 0..3 {
        rng.below(12);
    }
    sim.execute(A, strike(plane, AttackMode::Bombard)).unwrap();
    assert_eq!(sim.state().rng().gameplay, rng);
    let d = sim.state().districts().get(id).unwrap();
    assert_eq!(d.hp, 0);
    assert!(!d.pillaged);
    assert!(sim.state().units().get(plane).is_none());
}
