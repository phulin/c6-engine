use super::*;
use c6_core::{DistrictKind, UnitKind};
use c6_sim::combat::{self, CombatTarget, strikes::Site};
use c6_sim::movement;

pub(super) fn learn(w: &mut WorldMut<'_>, id: UnitId, key: &str) {
    let k = stock_rules()
        .promotions
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind;
    w.edit_unit(id, |u| {
        u.promotions.insert(k.index());
    });
}
pub(super) fn strength(
    w: &WorldMut<'_>,
    unit: UnitId,
    other: UnitId,
    attack: bool,
    mode: AttackMode,
) -> i32 {
    let s = w.state();
    let from = s.units().get(unit).unwrap().plot;
    let to = s.units().get(other).unwrap().plot;
    combat::evaluate_unit_strength(
        c6_sim::World::from_parts(stock_rules(), s, &SimRuntime::rebuild(s)),
        unit,
        attack,
        mode,
        Some(CombatTarget::Unit(other)),
        if attack { from } else { to },
        if attack { to } else { from },
    )
}

#[test]
fn matchup_filters_use_promotion_class_and_require_the_correct_combat_role() {
    use AttackMode::*;
    let r = stock_rules();
    let monk = r
        .units
        .iter()
        .find(|u| u.key == "warrior_monk")
        .unwrap()
        .kind;
    for (own, other, promotion, mode, offense, defense) in [
        (
            UnitKind::Warrior,
            UnitKind::Spearman,
            "battlecry",
            Melee,
            7,
            0,
        ),
        (UnitKind::Warrior, monk, "battlecry", Melee, 0, 0),
        (UnitKind::Spearman, UnitKind::Warrior, "thrust", Melee, 5, 5),
        (
            UnitKind::Spearman,
            UnitKind::Warrior,
            "schiltron",
            Melee,
            0,
            10,
        ),
        (
            UnitKind::Spearman,
            UnitKind::Knight,
            "schiltron",
            Melee,
            0,
            0,
        ),
        (
            UnitKind::Knight,
            UnitKind::Spearman,
            "reactive_armor",
            Melee,
            0,
            7,
        ),
        (
            UnitKind::Knight,
            UnitKind::Horseman,
            "reactive_armor",
            Melee,
            0,
            0,
        ),
        (
            UnitKind::Knight,
            UnitKind::Knight,
            "reactive_armor",
            Melee,
            0,
            7,
        ),
        (
            UnitKind::Horseman,
            UnitKind::Catapult,
            "spiking_the_guns",
            Melee,
            7,
            0,
        ),
        (
            UnitKind::Horseman,
            UnitKind::Archer,
            "coursers",
            Melee,
            5,
            0,
        ),
        (UnitKind::Knight, UnitKind::Archer, "barding", Ranged, 0, 7),
        (
            UnitKind::Knight,
            UnitKind::Catapult,
            "barding",
            Bombard,
            0,
            0,
        ),
        (
            UnitKind::Catapult,
            UnitKind::Warrior,
            "grape_shot",
            Bombard,
            7,
            7,
        ),
        (
            UnitKind::Catapult,
            UnitKind::Warrior,
            "shrapnel",
            Bombard,
            10,
            10,
        ),
        (UnitKind::Knight, UnitKind::Warrior, "rout", Melee, 5, 0),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let u = spawn(w, A, own, 4);
            let v = spawn(w, B, other, 5);
            w.edit_unit(v, |x| x.hp = 80);
            let scores =
                |w: &WorldMut<'_>| [true, false].map(|attack| strength(w, u, v, attack, mode));
            let [a, d] = scores(w);
            learn(w, u, promotion);
            assert_eq!(scores(w), [a + offense, d + defense], "{promotion}");
        });
    }
}

#[test]
fn emplacement_has_no_district_subject_for_either_type_of_strike() {
    let scores = |promoted| {
        let (sim, (city, unit, target)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 3);
            found(w, B, 12);
            w.set_war(A, B, true);
            w.edit_city(city, |c| {
                c.strikes_remaining = 1;
                c.outer_hp = 100;
                c.outer_max_hp = 100;
            });
            let target = spawn(w, B, UnitKind::Archer, 5);
            if promoted {
                learn(w, target, "emplacement");
            }
            (city, spawn(w, A, UnitKind::Archer, 4), target)
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let city = view.forecast_strike(Site::City(city), target).unwrap();
        let unit = view
            .iter_legal_attacks(unit)
            .find(|a| a.target_plot == plot(5))
            .unwrap()
            .forecast;
        [city.defender_strength, unit.defender_strength]
    };
    assert_eq!(scores(true), scores(false));
}
#[test]
fn urban_and_garrison_bonuses_use_separate_attacker_and_defender_sites() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, B, 7);
        let site = super::ground::fort(w, city);
        let attacker = spawn(w, A, UnitKind::Warrior, 5);
        let defender = spawn(w, B, UnitKind::Archer, 6);
        let scores = |w: &WorldMut<'_>| {
            [
                strength(w, attacker, defender, true, AttackMode::Melee),
                strength(w, defender, attacker, false, AttackMode::Melee),
            ]
        };
        let [a, d] = scores(w);
        learn(w, attacker, "urban_warfare");
        learn(w, defender, "garrison");
        assert_eq!(scores(w), [a + 10, d + 10]);
        w.edit_district(site, |x| x.pillaged = true);
        assert_eq!(scores(w), [a, d]);
        w.set_improvement(plot(5), c6_core::ImprovementKind::Fort);
        assert_eq!(scores(w), [a, d + 10]);
        w.set_improvement_pillaged(plot(5), true);
        assert_eq!(scores(w), [a, d]);
        w.edit_district(site, |x| {
            x.pillaged = false;
            x.kind = DistrictKind::Campus;
        });
        assert!(!r.district(DistrictKind::Campus).defensible);
        assert_eq!(scores(w), [a + 10, d + 10]);
    });
}
#[test]
fn arrow_storm_includes_defenses_and_incendiaries_requires_a_defensible_plot() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, B, 7);
        let site = super::ground::fort(w, city);
        let unit = spawn(w, A, UnitKind::Archer, 5);
        let scores = |w: &WorldMut<'_>| {
            combat::evaluate_unit_strength(
                c6_sim::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
                unit,
                true,
                AttackMode::Ranged,
                Some(CombatTarget::District(site)),
                plot(5),
                plot(6),
            )
        };
        let a = scores(w);
        learn(w, unit, "arrow_storm");
        assert_eq!(scores(w), a + 7);
        learn(w, unit, "incendiaries");
        assert_eq!(scores(w), a + 14);
        w.edit_district(site, |x| x.pillaged = true);
        assert_eq!(scores(w), a + 7);
    });
}
#[test]
fn adjacent_hold_the_line_uses_cavalry_tags_and_excludes_anti_cavalry_recipients() {
    let r = stock_rules();
    let keshig = r
        .units
        .iter()
        .find(|u| u.key == "mongolian_keshig")
        .unwrap()
        .kind;
    scenario(&[PlayerKind::Major; 2], |w| {
        let recipient = spawn(w, A, UnitKind::Warrior, 4);
        let source = spawn(w, A, UnitKind::Spearman, 3);
        let enemy = spawn(w, B, keshig, 5);
        let scores = |w: &WorldMut<'_>| strength(w, recipient, enemy, false, AttackMode::Ranged);
        let a = scores(w);
        learn(w, source, "hold_the_line");
        assert_eq!(scores(w), a + 10);
        w.move_unit(source, plot(2));
        assert_eq!(scores(w), a);
        w.edit_unit(recipient, |u| u.kind = UnitKind::Spearman);
        let d = scores(w);
        assert_eq!(d, r.unit(UnitKind::Spearman).melee as i32 + 10);
        w.move_unit(source, plot(3));
        assert_eq!(scores(w), d);
        w.edit_unit(enemy, |u| u.kind = UnitKind::Archer);
        assert_eq!(scores(w), d - 10);
    });
}
#[test]
fn square_and_double_envelopment_scale_only_enabled_melee_adjacency() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let a = spawn(w, A, UnitKind::Horseman, 4);
        let b = spawn(w, B, UnitKind::Spearman, 5);
        let flank = spawn(w, A, UnitKind::Warrior, 8);
        w.move_unit(flank, PlotId::new(4 * 24 + 5));
        spawn(w, B, UnitKind::Warrior, 6);
        let scores = |w: &WorldMut<'_>| {
            [
                strength(w, a, b, true, AttackMode::Melee),
                strength(w, b, a, false, AttackMode::Melee),
            ]
        };
        let [x, y] = scores(w);
        learn(w, a, "double_envelopment");
        learn(w, b, "square");
        assert_eq!(scores(w), [x, y]);
        for id in [A, B] {
            w.player_facts_mut(id)
                .unwrap()
                .civics
                .insert(r.flanking_civic.unwrap().index());
        }
        assert_eq!(scores(w), [x + 4, y + 4]);
        w.edit_unit(flank, |u| u.embarked = true);
        assert_eq!(scores(w), [x, y + 4]);
    });
}
#[test]
fn amphibious_ignores_shore_and_river_surcharges_and_their_combat_penalties() {
    let r = stock_rules();
    for shore in [true, false] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let unit = spawn(w, A, UnitKind::Warrior, 4);
            if shore {
                w.set_terrain(plot(4), Terrain::Coast, false);
                w.edit_unit(unit, |u| u.embarked = true);
                w.player_facts_mut(A)
                    .unwrap()
                    .techs
                    .insert(r.embark_tech.unwrap().index());
            } else {
                w.set_river(plot(4), c6_core::Direction::East);
            }
            let cost = |w: &WorldMut<'_>| {
                movement::evaluate_step(
                    c6_sim::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
                    unit,
                    plot(4),
                    plot(5),
                    shore,
                    false,
                )
                .unwrap()
                .cost
            };
            assert_eq!(cost(w), MovementPoints::from_whole(3));
            learn(w, unit, "amphibious");
            assert_eq!(cost(w), MovementPoints::ONE);
            let enemy = spawn(w, B, UnitKind::Warrior, 5);
            let scores = |w: &WorldMut<'_>| {
                [
                    strength(w, unit, enemy, true, AttackMode::Melee),
                    strength(w, enemy, unit, false, AttackMode::Melee),
                ]
            };
            let [a, d] = scores(w);
            w.edit_unit(unit, |u| u.promotions = Default::default());
            assert_eq!(scores(w), if shore { [a - 10, d] } else { [a, d + 5] });
        });
    }
}
#[test]
fn forward_observers_can_use_another_units_vision_across_a_mountain() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 15);
        w.set_war(A, B, true);
        let u = spawn(w, A, UnitKind::Catapult, 5);
        learn(w, u, "forward_observers");
        w.set_terrain(plot(6), Terrain::Mountain, false);
        spawn(w, B, UnitKind::Warrior, 7);
        spawn(w, B, UnitKind::Warrior, 8);
        spawn(w, A, UnitKind::Scout, 9);
        u
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    for x in [7, 8] {
        assert!(view.can_attack(unit, AttackMode::Bombard, plot(x)));
    }
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Bombard,
            plot: plot(8),
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(unit).unwrap().movement.is_zero());
}
