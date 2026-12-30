use super::*;
use AttackMode::{Bombard, Melee, Ranged};
use PlayerKind::{Barbarian, CityState, Major};
use c6_core::{PromotionKind, UnitKind};

fn duel(w: &mut WorldMut<'_>) {
    spawn(w, A, UnitKind::Settler, 1);
    spawn(w, B, UnitKind::Settler, 20);
    w.set_war(A, B, true);
}

// Fix the combat stream after initial discovery and Great Person draws.
fn rolls(sim: &mut Simulator, wanted: &[u32]) {
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_gameplay_rng(
            (1..100_000)
                .map(c6_core::StockRng::from_seed)
                .find(|&rng| {
                    let mut stream = rng;
                    wanted.iter().all(|n| stream.below(12) == *n)
                })
                .unwrap(),
        );
    *sim = Simulator::from_snapshot(state);
}

fn strike(attacker: UnitId, mode: AttackMode) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        mode,
        plot: plot(8),
    })
}

#[test]
fn fractional_wounds_drive_damage_but_never_weapon_ratio_xp() {
    // At 18 and 4 damage, the Q8 wound deductions are 460 and 100.
    // The catapult also loses 17 against land units, only for damage.
    for (kind, mode, shown, hit, counter, xp, received) in [
        (UnitKind::Warrior, Melee, 18, 28, 32, 4, 3),
        (UnitKind::Archer, Ranged, 23, 34, 0, 3, 3),
        (UnitKind::Catapult, Bombard, 16, 26, 0, 3, 3),
    ] {
        let (mut sim, (a, b)) = scenario(&[Major, CityState], |w| {
            duel(w);
            let a = spawn(w, A, kind, 7);
            let b = spawn(w, B, UnitKind::Warrior, 8);
            w.edit_unit(a, |u| u.hp = 82);
            w.edit_unit(b, |u| u.hp = 96);
            (a, b)
        });
        rolls(&mut sim, &[6, 6]);
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let f = view.projected_attack(a, mode, plot(8)).unwrap().forecast;
        assert_eq!((f.attacker_strength, f.defender_strength), (shown, 20));
        assert_eq!((f.defender_damage, f.attacker_damage), (hit, counter));
        assert_eq!(
            view.iter_legal_attacks(a)
                .find(|o| o.target_plot == plot(8))
                .unwrap()
                .forecast,
            f
        );
        sim.execute(A, strike(a, mode)).unwrap();
        let u = sim.state().units().get(a).unwrap();
        let d = sim.state().units().get(b).unwrap();
        assert_eq!((u.hp, d.hp), (82 - counter as i16, 96 - hit as i16));
        assert_eq!((u.xp, d.xp), (xp, received));
    }
}

#[test]
fn lethal_fractional_hit_reaches_promotion_and_advance_takes_destination_defenses() {
    let r = stock_rules();
    let wall = r
        .improvements
        .iter()
        .find(|d| d.key == "great_wall")
        .unwrap()
        .kind;
    for (pillaged, hp, turns) in [(true, 36, 0), (false, 1, 2)] {
        let (mut sim, (a, b)) = scenario(&[Major, CityState], |w| {
            duel(w);
            w.set_improvement(plot(8), wall);
            w.set_improvement_pillaged(plot(8), pillaged);
            let a = spawn(w, A, UnitKind::Warrior, 7);
            let b = spawn(w, B, UnitKind::Warrior, 8);
            w.edit_unit(a, |u| {
                u.hp = 90;
                u.xp = 10;
                u.fortified_turns = 1;
            });
            w.edit_unit(b, |u| u.hp = hp);
            (a, b)
        });
        // 19.0234 vs 13.6328 at roll 5 deals 36. Rounding first deals 35.
        rolls(&mut sim, &[5, 6]);
        attack(&mut sim, a, 8);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let u = v.own_unit(a).unwrap();
        assert!(sim.state().units().get(b).is_none());
        assert_eq!((u.plot, u.fortified_turns, u.xp), (plot(8), turns, 15));
        assert!(u.can_promote() && v.iter_legal_promotions(a).next().is_none());
        assert!(!v.can_attack(a, Melee, plot(8)));
        assert_eq!(u.attacks_remaining, 0);
    }
}

#[test]
fn promotion_keeps_prior_healing_eligibility_and_releases_the_next_threshold() {
    for (moved, start_hp, end_hp) in [(false, 25, 85), (true, 25, 75), (false, 47, 100)] {
        let (mut sim, a) = scenario(&[Major, Major], |w| {
            duel(w);
            let a = spawn(w, A, UnitKind::Warrior, 6);
            w.edit_unit(a, |u| {
                u.hp = start_hp;
                u.xp = 15;
            });
            a
        });
        if moved {
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit {
                    unit: a,
                    to: plot(7),
                }),
            )
            .unwrap();
        }
        let cmd = Command::Unit(UnitOrder::PromoteUnit {
            unit: a,
            promotion: PromotionKind::Battlecry,
        });
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .iter_legal_promotions(a)
                .collect::<Vec<_>>()
                .contains(&PromotionKind::Battlecry)
        );
        sim.execute(A, cmd.clone()).unwrap();
        let u = sim.state().units().get(a).unwrap();
        assert_eq!(
            (u.level, u.xp, u.xp_for_next_level(), u.hp),
            (1, 15, 45, start_hp + 50)
        );
        assert!(u.movement.is_zero() && !u.can_promote());
        assert!(sim.validate(A, &cmd).is_err());
        let mut restored = Simulator::from_snapshot(sim.snapshot());
        restored.execute(A, Command::EndTurn).unwrap();
        crate::finish_recovery_round(&mut restored);
        assert_eq!(restored.state().units().get(a).unwrap().hp, end_hp);
    }
}

#[test]
fn stationary_corps_inherits_spent_reinforcement_without_losing_fortification_or_recovery() {
    let (mut sim, (primary, reinforcement)) = scenario(&[Major, Major], |w| {
        duel(w);
        w.edit_player_facts(A, |facts| {
            facts.civics.insert(c6_core::CivicKind::Nationalism.index())
        });
        let a = spawn(w, A, UnitKind::Warrior, 7);
        let b = spawn(w, A, UnitKind::Warrior, 8);
        w.edit_unit(a, |u| {
            u.fortified_turns = 2;
            u.hp = 40;
            u.xp = 14;
        });
        w.edit_unit(b, |u| {
            u.movement = MovementPoints::ZERO;
            u.acted_this_turn = true;
            u.eligible_to_heal = false;
            u.hp = 61;
            u.xp = 45;
            u.level = 1;
            u.promotions.insert(PromotionKind::Tortoise.index());
        });
        (a, b)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(v.can_merge_units(primary, reinforcement));
    assert!(!v.can_merge_units(reinforcement, primary));
    sim.execute(
        A,
        Command::Unit(UnitOrder::MergeUnits {
            primary,
            reinforcement,
        }),
    )
    .unwrap();
    let u = sim.state().units().get(primary).unwrap();
    assert_eq!((u.hp, u.fortified_turns, u.level, u.xp), (51, 2, 1, 45));
    assert!(u.movement.is_zero() && u.has_promotion(PromotionKind::Tortoise) && u.can_promote());
    for player in [A, B] {
        sim.execute(player, Command::EndTurn).unwrap();
    }
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.own_unit(primary).unwrap().hp, 61);
    assert!(
        v.iter_legal_promotions(primary)
            .collect::<Vec<_>>()
            .contains(&PromotionKind::Battlecry)
    );
}

#[test]
fn promoted_minor_defends_against_barbarians_at_soft_cap_then_locks_xp() {
    let (mut sim, (archers, b)) = scenario(&[Barbarian, CityState, Major, Major], |w| {
        spawn(w, B, UnitKind::Settler, 15);
        spawn(w, C, UnitKind::Settler, 1);
        spawn(w, PlayerId::new(3), UnitKind::Settler, 20);
        w.set_war(A, B, true);
        let archers = [7, 9, 10].map(|x| spawn(w, A, UnitKind::Archer, x));
        let b = spawn(w, B, UnitKind::Warrior, 8);
        w.edit_unit(b, |u| {
            u.level = 1;
            u.xp = 43;
            u.promotions.insert(PromotionKind::Tortoise.index());
            u.fortified_turns = 2;
        });
        w.edit_unit_grants(b, |g| g.experience_percent = 100);
        (archers, b)
    });
    for (a, expected) in archers.into_iter().zip([44, 45, 45]) {
        sim.execute(A, strike(a, Ranged)).unwrap();
        assert_eq!(sim.state().units().get(a).unwrap().xp, 0);
        let u = sim.state().units().get(b).unwrap();
        assert_eq!((u.xp, u.fortified_turns), (expected, 2));
        assert_eq!(u.can_promote(), expected == 45);
        assert!(sim.validate(A, &strike(a, Ranged)).is_err());
    }
}

#[test]
fn embarked_warrior_cannot_retaliate_and_only_the_attack_roll_is_drawn() {
    let (mut sim, (a, b)) = scenario(&[Major, CityState], |w| {
        duel(w);
        for x in [7, 8] {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        let a = spawn(w, A, UnitKind::Galley, 7);
        let b = spawn(w, B, UnitKind::Warrior, 8);
        w.edit_unit(b, |u| u.embarked = true);
        (a, b)
    });
    let mut stream = sim.state().rng().gameplay;
    stream.below(12);
    attack(&mut sim, a, 8);
    assert_eq!(sim.state().rng().gameplay, stream);
    assert_eq!(sim.state().units().get(a).unwrap().hp, 100);
    assert_eq!(sim.state().units().get(b).unwrap().xp, 5);
}

#[test]
fn stalled_melee_spends_movement_before_fortify_or_a_second_attack() {
    let (mut sim, a) = scenario(&[Major, Major], |w| {
        duel(w);
        let a = spawn(w, A, UnitKind::Warrior, 7);
        land_promotions::learn(w, a, "elite_guard");
        w.edit_unit(a, |u| {
            u.attacks_remaining = 2;
            u.fortified_turns = 2;
        });
        spawn(w, B, UnitKind::Warrior, 8);
        a
    });
    attack(&mut sim, a, 8);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let u = v.own_unit(a).unwrap();
    assert_eq!(
        (u.plot, u.movement, u.attacks_remaining, u.fortified_turns),
        (plot(7), MovementPoints::ONE, 1, 0)
    );
    assert!(
        v.can_attack(a, Melee, plot(8)) && c6_sim::movement::orders::can_heal(sim.world(), A, a)
    );
    let mut second = Simulator::from_snapshot(sim.snapshot());
    attack(&mut second, a, 8);
    assert_eq!(second.state().units().get(a).unwrap().attacks_remaining, 0);
    assert!(second.validate(A, &strike(a, Melee)).is_err());
    let wounded = u.hp;
    sim.execute(
        A,
        Command::Movement(MovementOrder::FortifyUntilHealed { unit: a }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(a).unwrap().fortified_turns, 0);
    sim.execute(A, Command::EndTurn).unwrap();
    crate::finish_recovery_round(&mut sim);
    assert_eq!(sim.state().units().get(a).unwrap().hp, wounded);
}

#[test]
fn civilian_capture_uses_neither_combat_rolls_nor_an_attack() {
    let (mut sim, a) = scenario(&[Major, Major], |w| {
        duel(w);
        spawn(w, B, UnitKind::Builder, 8);
        spawn(w, A, UnitKind::Warrior, 7)
    });
    let stream = sim.state().rng().gameplay;
    attack(&mut sim, a, 8);
    let u = sim.state().units().get(a).unwrap();
    assert_eq!(sim.state().rng().gameplay, stream);
    assert_eq!((u.xp, u.attacks_remaining, u.plot), (0, 1, plot(8)));
}
