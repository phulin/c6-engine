use super::*;
use c6_core::{BuildingKind, ImprovementKind, TechKind, UnitKind};
use c6_rules::PlunderKind;
use c6_sim::CombatOrder;
use c6_sim::economy::actions::prepare_pillage;

#[test]
fn full_allowance_exception_uses_actual_q8_balance_and_advanced_cost_is_one() {
    let r = stock_rules();
    let depredation = r
        .promotions
        .iter()
        .find(|p| p.key == "depredation")
        .unwrap()
        .kind;
    let malon = r
        .units
        .iter()
        .find(|u| u.key == "mapuche_malon_raider")
        .unwrap()
        .kind;
    for (kind, promoted, q8, remainder) in [
        (UnitKind::Warrior, false, 512, Some(0)),
        (UnitKind::Warrior, false, 511, None),
        (UnitKind::Horseman, false, 767, None),
        (UnitKind::Horseman, false, 768, Some(0)),
        (UnitKind::Horseman, false, 1024, Some(256)),
        (UnitKind::Horseman, true, 255, None),
        (UnitKind::Horseman, true, 256, Some(0)),
        (UnitKind::Horseman, true, 511, Some(255)),
        (malon, false, 1024, Some(768)),
    ] {
        let (mut sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 20);
            let id = spawn(w, A, kind, 7);
            w.edit_unit(id, |u| {
                u.movement = MovementPoints::from_q8(q8);
                if promoted {
                    u.promotions.insert(depredation.index());
                }
            });
            w.set_improvement(plot(7), ImprovementKind::Mine);
            id
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.can_pillage(id), remainder.is_some(), "{kind:?}, {q8}");
        let action = Command::Combat(CombatOrder::Pillage { unit: id });
        let result = sim.execute(A, action.clone());
        assert_eq!(result.is_ok(), remainder.is_some());
        if let Some(left) = remainder {
            assert_eq!(sim.state().units().get(id).unwrap().movement.q8(), left);
            assert!(sim.validate(A, &action).is_err());
        }
    }
}

#[test]
fn raid_and_total_war_apply_after_rounding_and_healing_ignores_progress() {
    let r = stock_rules();
    for card in ["raid", "total_war"] {
        let policy = r.policies.iter().find(|p| p.key == card).unwrap().kind;
        for (kind, plunder, expected) in [
            (ImprovementKind::Mine, PlunderKind::Gold, 81),
            (ImprovementKind::Camp, PlunderKind::Faith, 40),
            (ImprovementKind::Farm, PlunderKind::Heal, 75),
            (ImprovementKind::Fort, PlunderKind::None, 0),
            (ImprovementKind::MissileSilo, PlunderKind::None, 0),
        ] {
            let (mut sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
                spawn(w, A, UnitKind::Settler, 1);
                spawn(w, B, UnitKind::Settler, 20);
                let id = spawn(w, A, UnitKind::Warrior, 7);
                w.edit_unit(id, |u| u.hp = 10);
                w.set_improvement(plot(7), kind);
                w.edit_player_facts(A, |p| {
                    p.techs.insert(TechKind::Mining.index());
                });
                w.edit_player(A, |p| {
                    p.active_policies_mut().push(policy);
                });
                id
            });
            let plan = prepare_pillage(r, sim.state(), A, id).unwrap();
            assert_eq!((plan.plunder, plan.amount), (plunder, expected));
            let p = sim.state().players().get(A).unwrap();
            let (gold, faith) = (p.gold, p.faith);
            sim.execute(A, Command::Combat(CombatOrder::Pillage { unit: id }))
                .unwrap();
            let p = sim.state().players().get(A).unwrap();
            assert!(sim.state().board().is_improvement_pillaged(plot(7)));
            assert_eq!(
                p.gold - gold,
                if plunder == PlunderKind::Gold {
                    8100
                } else {
                    0
                }
            );
            assert_eq!(
                p.faith - faith,
                if plunder == PlunderKind::Faith {
                    4000
                } else {
                    0
                }
            );
            assert_eq!(
                sim.state().units().get(id).unwrap().hp,
                if plunder == PlunderKind::Heal { 85 } else { 10 }
            );
        }
    }
}

#[test]
fn embarked_pillaging_requires_the_unit_ability() {
    let r = stock_rules();
    let robot = r
        .units
        .iter()
        .find(|u| u.key == "giant_death_robot")
        .unwrap()
        .kind;
    for (kind, allowed) in [(UnitKind::Warrior, false), (robot, true)] {
        let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
            let id = spawn(w, A, kind, 7);
            w.edit_unit(id, |u| u.embarked = true);
            w.set_terrain(plot(7), Terrain::Coast, false);
            w.set_improvement(plot(7), ImprovementKind::FishingBoats);
            id
        });
        assert_eq!(prepare_pillage(r, sim.state(), A, id).is_ok(), allowed);
    }
}

#[test]
fn campus_loses_the_most_expensive_building_and_raid_advances_active_research() {
    let r = stock_rules();
    let raid = r.policies.iter().find(|p| p.key == "raid").unwrap().kind;
    let (mut sim, (unit, city, district)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 10);
        let district = w.insert_district(c6_sim::state::District {
            id: c6_core::DistrictId::NONE,
            city,
            kind: c6_core::DistrictKind::Campus,
            plot: plot(9),
            completed: true,
            pillaged: false,
            hp: 0,
            max_hp: 0,
            outer_hp: 0,
            outer_max_hp: 0,
            construction_cost: 0,
            suspended_progress: 0,
            suspended_fraction: 0,
            repair_air_slots: 0,
            extra_regional_range: 0,
            extra_regional_production: 0,
            extra_regional_entertainment: 0,
            strikes_remaining: 0,
            last_damage_turn: None,
        });
        w.add_city_building(city, BuildingKind::Library);
        w.add_city_building(city, BuildingKind::University);
        w.edit_city(city, |c| {
            c.building_plots.extend([
                (BuildingKind::Library, plot(9)),
                (BuildingKind::University, plot(9)),
            ])
        });
        w.set_war(A, B, true);
        let unit = spawn(w, A, UnitKind::Warrior, 9);
        w.edit_player(A, |p| {
            p.active_policies_mut().push(raid);
            p.set_current_tech(Some(TechKind::Writing));
        });
        (unit, city, district)
    });
    let plan = prepare_pillage(r, sim.state(), A, unit).unwrap();
    assert_eq!(plan.amount, 37);
    sim.execute(A, Command::Combat(CombatOrder::Pillage { unit }))
        .unwrap();
    let c = sim.state().cities().get(city).unwrap();
    assert!(
        c.pillaged_buildings
            .contains(BuildingKind::University.index())
    );
    assert!(!c.pillaged_buildings.contains(BuildingKind::Library.index()));
    assert!(!sim.state().districts().get(district).unwrap().pillaged);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.tech_progress[TechKind::Writing.index()], 3700);
    assert_eq!(p.science_overflow, 0);
}

#[test]
fn game_speed_precedes_raid_policy_and_is_bypassed_for_healing() {
    let r = stock_rules();
    let policy = r.policies.iter().find(|p| p.key == "raid").unwrap().kind;
    for (speed, gold) in c6_rules::GameSpeed::ALL
        .into_iter()
        .zip([40, 54, 81, 121, 243])
    {
        let (mut sim, (raider, guard)) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 20);
            let raider = spawn(w, A, UnitKind::Warrior, 7);
            let guard = spawn(w, A, UnitKind::Warrior, 12);
            w.edit_unit(guard, |u| u.hp = 10);
            w.set_improvement(plot(7), ImprovementKind::Mine);
            w.set_improvement(plot(12), ImprovementKind::Farm);
            w.edit_player_facts(A, |p| {
                p.techs.insert(TechKind::Mining.index());
            });
            w.edit_player(A, |p| {
                p.active_policies_mut().push(policy);
            });
            (raider, guard)
        });
        assert_eq!(
            prepare_pillage(r, sim.state(), A, raider).unwrap().amount,
            gold
        );
        for unit in [raider, guard] {
            sim.execute(A, Command::Combat(CombatOrder::Pillage { unit }))
                .unwrap();
        }
        assert_eq!(
            sim.state().players().get(A).unwrap().gold,
            i64::from(gold) * 100
        );
        assert_eq!(sim.state().units().get(guard).unwrap().hp, 85);
    }
}
