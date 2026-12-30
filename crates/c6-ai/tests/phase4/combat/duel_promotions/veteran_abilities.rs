use super::*;
use c6_core::{CivicKind, UnitKind};
use c6_sim::movement;
use c6_sim::state::diplomacy::{Deal, Terms};

#[test]
fn inherited_sight_earns_xp_before_copying_training_in_corps_and_armies() {
    let r = stock_rules();
    for (rank, expected) in [
        (MilitaryFormation::Single, MilitaryFormation::Corps),
        (MilitaryFormation::Corps, MilitaryFormation::Army),
    ] {
        let (mut sim, (primary, reinforcement, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 1);
            found(w, B, 19);
            w.edit_player_facts(A, |facts| {
                facts.civics.insert(CivicKind::Nationalism.index())
            });
            w.edit_player_facts(A, |facts| {
                facts.civics.insert(CivicKind::Mobilization.index())
            });
            let primary = spawn(w, A, UnitKind::Scout, 6);
            let reinforcement = spawn(w, A, UnitKind::Scout, 5);
            w.edit_unit(primary, |u| u.formation = rank);
            veteran(w, reinforcement, &["ranger", "sentry", "spyglass"]);
            w.edit_unit_grants(primary, |g| g.training.insert(Training::Timur));
            w.edit_unit_grants(reinforcement, |g| g.training.insert(Training::JohnMonash));
            w.set_natural_wonder(plot(9), c6_core::NaturalWonderKind::new(0));
            let charge = spawn(w, A, UnitKind::Builder, 6);
            w.link_escort(primary, charge);
            (primary, reinforcement, charge)
        });
        assert!(
            !PlayerView::from_simulator(&sim, A)
                .unwrap()
                .is_visible(plot(9))
        );
        let cmd = Command::Unit(UnitOrder::MergeUnits {
            primary,
            reinforcement,
        });
        let before = *sim.state().units().get(charge).unwrap();
        assert!(!before.has_moved);
        let mut replay = restore(sim.state());
        assert_eq!(
            sim.execute(A, cmd.clone()).unwrap(),
            replay.execute(A, cmd).unwrap()
        );
        assert_eq!(sim.state(), replay.state());
        let restored = restore(sim.state());
        let u = restored.state().units().get(primary).unwrap();
        assert_eq!(u.formation, expected);
        assert!(u.has_moved && u.movement.is_zero());
        let partner = restored.state().units().get(charge).unwrap();
        assert!(partner.has_moved);
        assert_eq!(partner.movement, before.movement);
        assert_eq!((u.level, u.xp), (3, 102)); // 90 + floor(10 * 1.25)
        assert_eq!(
            restored.state().unit_grants(primary).training.xp_bonus(),
            100
        );
        assert_eq!(visibility::sight_range(r, restored.state(), u), 3);
        assert!(
            PlayerView::from_simulator(&restored, A)
                .unwrap()
                .is_visible(plot(9))
        );
    }
}

#[test]
fn breakthrough_uses_clear_start_for_reach_and_both_attacks_after_activation() {
    for rough in [false, true] {
        let (mut sim, (id, mid, target)) = duel_on(
            |w, [from, mid, to]| {
                if rough {
                    w.set_feature(from, Feature::Woods);
                }
                let id = spawn_at(w, A, kind("heavy_chariot"), from);
                veteran(
                    w,
                    id,
                    &["barding", "rout", "reactive_armor", "breakthrough"],
                );
                w.edit_unit(id, |u| u.movement = MovementPoints::ZERO);
                spawn_at(w, B, kind("knight"), to);
                (id, mid, to)
            },
            |b, [from, mid, to]| !b.crosses_river(from, mid) && !b.crosses_river(mid, to),
        );
        let expected = MovementPoints::from_whole(if rough { 2 } else { 3 });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = view.spatial_queries(Default::default());
        let arrival = q.reach(id, 2).iter().find(|a| a.plot == mid).unwrap();
        assert_eq!(arrival.turn, 1);
        assert_eq!(
            arrival.unit_remaining,
            Some(expected.spend(MovementPoints::ONE))
        );
        for _ in 0..sim.state().players().slot_count() {
            let actor = sim.state().active_player();
            sim.execute(actor, Command::EndTurn).unwrap();
            if sim.state().active_player() == A {
                break;
            }
        }
        let u = sim.state().units().get(id).unwrap();
        assert_eq!((u.movement, u.attacks_remaining), (expected, 2));
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit: id, to: mid }),
        )
        .unwrap();
        let strike = Command::Combat(CombatOrder::Attack {
            attacker: id,
            mode: AttackMode::Melee,
            plot: target,
        });
        sim.execute(A, strike.clone()).unwrap();
        let mut restored = restore(sim.state());
        assert_eq!(restored.validate(A, &strike).is_ok(), !rough);
        assert_eq!(
            PlayerView::from_simulator(&restored, A)
                .unwrap()
                .can_attack(id, AttackMode::Melee, target),
            !rough
        );
        if !rough {
            restored.execute(A, strike).unwrap();
        }
    }
}

#[test]
fn clear_start_checks_intrinsic_plot_cost_and_current_unit_ability() {
    let r = stock_rules();
    for (name, extra) in [
        ("heavy_chariot", 1),
        ("tank", 1),
        ("modern_armor", 1),
        ("knight", 0),
        ("cuirassier", 0),
        ("egyptian_chariot_archer", 2),
    ] {
        let k = kind(name);
        let base = u32::from(r.unit(k).base_movement);
        let (sim, ids) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            w.set_terrain(plot(2), Terrain::Grassland, true);
            w.set_terrain(plot(4), Terrain::Plains, true);
            w.set_route(plot(4), c6_core::RouteTier::Railroad);
            w.set_feature(plot(5), Feature::Marsh);
            w.set_feature(plot(6), Feature::Rainforest);
            w.set_feature(plot(7), Feature::Floodplains);
            [2, 3, 4, 5, 6, 7].map(|x| {
                let id = spawn(w, A, k, x);
                w.edit_unit_grants(id, |g| g.training.insert(Training::Alpine));
                id
            })
        });
        let actual = ids.map(|id| movement::max_movement(r, sim.state(), id));
        assert_eq!(
            actual,
            [extra, extra, 0, 0, 0, extra].map(|n| MovementPoints::from_whole(base + n)),
            "{name}"
        );
    }
}

#[test]
fn siege_setup_and_projected_refills_use_diplomatic_territory_even_at_peace() {
    let r = stock_rules();
    for allied in [false, true] {
        for (policy, friendly) in [("logistics", true), ("future_victory_domination", false)] {
            let (sim, id) = scenario(&[PlayerKind::Major; 2], |w| {
                found(w, A, 1);
                found(w, B, 9);
                w.set_met(A, B);
                if allied {
                    w.add_deal(Deal {
                        from: A,
                        to: B,
                        active: true,
                        expires: 20,
                        terms: Terms {
                            alliance: Some(c6_rules::Alliance::Military),
                            ..Default::default()
                        },
                    });
                }
                w.edit_player(A, |player| {
                    *player.active_policies_mut() =
                        vec![r.policies.iter().find(|p| p.key == policy).unwrap().kind]
                });
                let id = spawn(w, A, UnitKind::Catapult, 8);
                w.edit_unit(id, |u| u.movement = MovementPoints::ZERO);
                id
            });
            let bonus = friendly == allied;
            assert_eq!(
                combat::can_attack_after_moving(
                    r,
                    sim.state(),
                    sim.state().units().get(id).unwrap()
                ),
                bonus
            );
            let v = PlayerView::from_simulator(&sim, A).unwrap();
            let mut q = v.spatial_queries(Default::default());
            let at = q.reach(id, 2).iter().find(|a| a.plot == plot(7)).unwrap();
            assert_eq!(
                (at.turn, at.remaining),
                (1, MovementPoints::from_whole(1 + u32::from(bonus)))
            );
        }
    }
}

#[test]
fn alpine_training_uses_the_combat_plot_alongside_choke_points() {
    for hills in [false, true] {
        let (sim, (unit, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_war(A, B, true);
            w.set_terrain(plot(4), Terrain::Grassland, !hills);
            w.set_terrain(plot(5), Terrain::Grassland, hills);
            let unit = spawn(w, A, UnitKind::Spearman, 5);
            let enemy = spawn(w, B, UnitKind::Warrior, 4);
            veteran(w, unit, &["thrust", "schiltron", "choke_points"]);
            w.edit_unit_grants(enemy, |g| g.training.insert(Training::Alpine));
            (unit, enemy)
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let reply = view
            .own_unit(unit)
            .and_then(|u| view.forecast_return_at(unit, enemy, u.plot))
            .unwrap();
        let attack = PlayerView::from_simulator(&sim, B)
            .unwrap()
            .iter_legal_attacks(enemy)
            .find(|a| a.target_plot == plot(5))
            .unwrap()
            .forecast;
        assert_eq!(reply.attacker_strength, 25 + 3 * i32::from(hills));
        assert_eq!(reply.defender_strength, 40 + 10 * i32::from(hills));
        assert_eq!(
            (reply.attacker_strength, reply.defender_strength),
            (attack.attacker_strength, attack.defender_strength)
        );
    }
}

#[test]
fn hold_the_line_and_anti_cavalry_use_tags_but_echelon_checks_promotion_class() {
    use super::super::land_promotions::strength;
    for (name, tag, class) in [
        ("heavy_chariot", 10, 5),
        ("barbarian_horse_archer", 10, 0),
        ("sumerian_war_cart", 0, 5),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let recipient = spawn(w, A, UnitKind::Warrior, 4);
            let source = spawn(w, A, UnitKind::Spearman, 3);
            let foe = spawn(w, B, kind(name), 5);
            veteran(
                w,
                source,
                &["echelon", "square", "redeploy", "hold_the_line"],
            );
            assert_eq!(
                strength(w, recipient, foe, false, AttackMode::Melee),
                20 + tag,
                "{name}"
            );
            assert_eq!(
                strength(w, source, foe, false, AttackMode::Melee),
                25 + tag + class,
                "{name}"
            );
        });
    }
}

#[test]
fn upgrading_a_veteran_recomputes_the_clear_start_tag_but_keeps_breakthrough() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 19);
        let id = spawn(w, A, UnitKind::HeavyChariot, 3);
        veteran(
            w,
            id,
            &["charge", "marauding", "armor_piercing", "breakthrough"],
        );
        w.edit_unit(id, |u| u.formation = MilitaryFormation::Corps);
        w.edit_player(A, |p| {
            p.set_gold(200_000);
        });
        w.edit_player_facts(A, |p| {
            p.techs
                .insert(r.unit(UnitKind::Knight).prereq_tech.unwrap().index());
        });
        w.edit_player(A, |p| {
            p.strategic_stock[c6_core::ResourceKind::Iron.index()] = 60;
        });
        id
    });
    assert_eq!(
        movement::max_movement(r, sim.state(), unit),
        MovementPoints::from_whole(3)
    );
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit }))
        .unwrap();
    let restored = restore(sim.state());
    let (id, u) = restored
        .state()
        .units()
        .iter()
        .find(|(_, u)| u.kind == UnitKind::Knight)
        .unwrap();
    assert_eq!(
        (u.formation, u.level, u.xp),
        (MilitaryFormation::Corps, 4, 150)
    );
    assert_eq!(combat::attacks_per_turn(r, restored.state(), u), 2);
    assert!(u.movement.is_zero());
    assert_eq!(
        movement::max_movement(r, restored.state(), id),
        MovementPoints::from_whole(4)
    );
}
