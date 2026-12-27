use super::*;
use c6_sim::UnitOrder;
#[test]
fn promotions_check_any_parent_class_high_indices_and_snapshot_compatibility() {
    let (r, ids) = stock_rules();
    let promo = |key: &str| r.promotions.iter().find(|p| p.key == key).unwrap().kind;
    let band = r.units.iter().find(|u| u.key == "rock_band").unwrap().kind;
    let (mut sim, (warrior, rock)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 19);
        let warrior = spawn(w, A, ids.warrior, 5);
        let rock = spawn(w, A, band, 6);
        w.edit_unit(warrior, |u| {
            u.promotions.insert(ids.battlecry.index());
            u.level = 1;
            u.xp = 45;
        });
        w.edit_unit(rock, |u| u.xp = 15);
        (warrior, rock)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let options = view.legal_promotions(warrior);
    assert!(options.contains(&promo("commando")));
    assert!(!options.contains(&promo("amphibious")));
    for def in &r.promotions {
        let cmd = Command::Unit(UnitOrder::PromoteUnit {
            unit: warrior,
            promotion: def.kind,
        });
        assert_eq!(sim.validate(A, &cmd).is_ok(), options.contains(&def.kind));
    }
    let high = promo("surf_rock");
    assert!(high.index() >= 128);
    sim.execute(
        A,
        Command::Unit(UnitOrder::PromoteUnit {
            unit: rock,
            promotion: high,
        }),
    )
    .unwrap();
    sim.execute(
        A,
        Command::Unit(UnitOrder::PromoteUnit {
            unit: warrior,
            promotion: promo("commando"),
        }),
    )
    .unwrap();
    assert_eq!(
        c6_sim::movement::max_movement(r, sim.state(), warrior),
        MovementPoints::from_whole(3)
    );
    let loaded: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    assert!(loaded.units().get(rock).unwrap().has_promotion(high));
    let legacy: c6_core::BitMask192 = serde_json::from_str("9223372036854775809").unwrap();
    assert!(legacy.contains(0) && legacy.contains(63) && !legacy.contains(64));
}

#[test]
fn formations_require_civics_and_preserve_promotions_and_strength() {
    use c6_rules::MilitaryFormation;
    let (r, ids) = stock_rules();
    for (initial, next, bonus) in [
        (MilitaryFormation::Single, MilitaryFormation::Corps, 10),
        (MilitaryFormation::Corps, MilitaryFormation::Army, 17),
    ] {
        let (mut sim, (a, b)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 20);
            let a = spawn(w, A, ids.warrior, 6);
            let b = spawn(w, A, ids.warrior, 7);
            w.edit_unit(a, |u| {
                u.formation = initial;
                u.promotions.insert(ids.battlecry.index());
            });
            w.edit_unit(b, |u| {
                u.promotions.insert(ids.tortoise.index());
            });
            (a, b)
        });
        let cmd = Command::Unit(UnitOrder::MergeUnits {
            primary: a,
            reinforcement: b,
        });
        let mut state = sim.snapshot();
        assert!(sim.execute(A, cmd.clone()).is_err());
        assert_eq!(sim.state(), &state);
        let unlock = r
            .civics
            .iter()
            .find(|c| c.unlocks_formation == Some(next))
            .unwrap()
            .kind;
        state
            .world_mut(&mut DeltaLog::new())
            .player_mut(A)
            .unwrap()
            .insert_civic(unlock);
        let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_merge_units(a, b)
        );
        sim.execute(A, cmd).unwrap();
        let unit = sim.state().units().get(a).unwrap();
        assert_eq!(unit.formation, next);
        assert!(unit.has_promotion(ids.battlecry) && unit.has_promotion(ids.tortoise));
        assert!(sim.state().units().get(b).is_none());
        let strength = c6_sim::combat::evaluate_unit_strength(
            r,
            sim.state(),
            sim.runtime(),
            a,
            true,
            AttackMode::Melee,
            None,
            plot(6),
            plot(7),
        );
        assert_eq!(strength, 20 + bonus);
    }
}

#[test]
fn siege_support_is_class_and_wall_tier_specific_in_forecast_and_execution() {
    let (_, ids) = stock_rules();
    for (troops, support, walls, bypass, full) in [
        (ids.warrior, ids.battering_ram, 100, false, true),
        (ids.warrior, ids.battering_ram, 200, false, false),
        (ids.spearman, ids.siege_tower, 200, true, false),
        (ids.warrior, ids.siege_tower, 300, false, false),
        (ids.horseman, ids.siege_tower, 100, false, false),
    ] {
        let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            let city = found(w, B, 8);
            w.add_city_building(city, ids.ancient_walls);
            if walls >= 200 {
                w.add_city_building(city, ids.medieval_walls);
            }
            if walls >= 300 {
                w.add_city_building(
                    city,
                    stock_rules()
                        .0
                        .buildings
                        .iter()
                        .find(|b| b.key == "renaissance_walls")
                        .unwrap()
                        .kind,
                );
            }
            w.edit_city(city, |c| {
                c.outer_hp = walls;
                c.outer_max_hp = walls;
            });
            w.set_war(A, B, true);
            spawn(w, A, support, 7);
            (city, spawn(w, A, troops, 7))
        });
        let before = sim.state().cities().get(city).unwrap().hp;
        let preview = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_attacks(unit)
            .find(|a| a.target_plot == plot(8))
            .unwrap()
            .forecast;
        assert!(preview.wall_damage > 0);
        assert_eq!(preview.defender_damage > 1, bypass);
        let expected = |roll| {
            let raw = c6_sim::combat::compute_damage(
                preview.attacker_strength,
                preview.defender_strength,
                roll,
                before as i32,
            );
            if full { raw } else { raw * 15 / 100 }
        };
        assert_eq!(
            preview.wall_damage,
            expected(c6_sim::combat::COMBAT_FORECAST_ROLL)
        );
        attack(&mut sim, unit, 8);
        let c = sim.state().cities().get(city).unwrap();
        assert!(c.outer_hp < walls);
        assert_eq!(before - c.hp > 1, bypass);
        let actual = (walls - c.outer_hp) as i32;
        assert!(
            (0..c6_sim::combat::COMBAT_MAX_EXTRA_DAMAGE as i32)
                .any(|roll| expected(roll).min(walls as i32) == actual)
        );
    }
}

pub(super) fn capture_seed(mode: AttackMode, roll: u32) -> c6_core::StockRng {
    (1..=10000)
        .map(c6_core::StockRng::from_seed)
        .find(|&seed| {
            let mut rng = seed;
            rng.below(12);
            if mode == AttackMode::Melee {
                rng.below(12);
            }
            rng.below(100) == roll
        })
        .unwrap()
}

#[path = "combat/england.rs"]
mod england;
#[path = "combat/ground.rs"]
mod ground;
#[path = "combat/robot.rs"]
mod robot;
#[path = "combat/urban.rs"]
mod urban;

#[path = "combat/experience.rs"]
mod experience;

#[path = "combat/nihang.rs"]
mod nihang;

#[path = "combat/land_promotions.rs"]
mod land_promotions;
#[path = "combat/suzerains.rs"]
mod suzerains;

#[path = "combat/mongolia.rs"]
mod mongolia;
#[path = "combat/naval_promotions.rs"]
mod naval_promotions;

#[path = "combat/promotion_grants.rs"]
mod promotion_grants;
