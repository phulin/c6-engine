use super::*;
use AttackMode::{Melee, Ranged};
use MovementOrder::{FortifyUnit, MoveUnit};
use c6_core::{ImprovementKind, UnitKind};
use land_promotions::learn;

fn duel(w: &mut WorldMut<'_>) {
    spawn(w, A, UnitKind::Settler, 1);
    spawn(w, B, UnitKind::Settler, 20);
    w.set_war(A, B, true);
}

fn view(sim: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, A).unwrap()
}

fn resume(s: &Simulator) -> Simulator {
    Simulator::from_snapshot(bincode::deserialize(&bincode::serialize(s.state()).unwrap()).unwrap())
}

#[test]
fn medieval_defenses_grant_fortification_on_arrival_and_charge_tracks_it() {
    let r = stock_rules();
    for (key, bonus, turns) in [
        ("alhambra", 4, 2),
        ("mont_st_michel", 6, 2),
        ("oracle", 0, 0),
    ] {
        let (mut sim, (guard, knight)) = scenario(&[PlayerKind::Major; 2], |w| {
            let city = found(w, A, 6);
            found(w, B, 20);
            w.set_war(A, B, true);
            let k = r.wonders.iter().find(|d| d.key == key).unwrap().kind;
            w.complete_wonder(k, city, plot(7));
            let guard = spawn(w, A, UnitKind::Warrior, 6);
            w.set_unit_fortified_turns(guard, 1);
            let knight = spawn(w, B, UnitKind::Knight, 8);
            learn(w, knight, "charge");
            (guard, knight)
        });
        let v = view(&sim);
        let before = v
            .own_unit(guard)
            .and_then(|u| v.forecast_return_at(guard, knight, u.plot))
            .unwrap();
        let expected = v.forecast_return_at(guard, knight, plot(7)).unwrap();
        // The hypothetical exchange changes terrain but keeps the
        // defender's current fortification, even for the Charge predicate.
        assert_eq!(expected.attacker_strength, before.attacker_strength);
        assert_eq!(expected.defender_strength, before.defender_strength + bonus);
        sim.execute(
            A,
            Command::Movement(MoveUnit {
                unit: guard,
                to: plot(7),
            }),
        )
        .unwrap();
        let saved = resume(&sim);
        assert_eq!(view(&saved).own_unit(guard).unwrap().fortified_turns, turns);
        let actual = view(&saved)
            .forecast_return_at(guard, knight, plot(7))
            .unwrap();
        assert_eq!(
            actual.attacker_strength,
            before.attacker_strength - if turns == 0 { 10 } else { 0 }
        );
        assert_eq!(
            actual.defender_strength,
            before.defender_strength - 3 + bonus + 3 * i32::from(turns)
        );
        let b = PlayerView::from_simulator(&saved, B).unwrap();
        assert_eq!(
            b.projected_attack(knight, Melee, plot(7)).unwrap().forecast,
            actual
        );
    }
}

#[test]
fn moving_a_garrison_changes_district_and_hold_the_line_bonuses_together() {
    let (mut sim, (archer, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 7);
        found(w, B, 20);
        w.set_war(A, B, true);
        let a = spawn(w, A, UnitKind::Archer, 6);
        learn(w, a, "garrison");
        let pike = spawn(w, A, UnitKind::Spearman, 8);
        learn(w, pike, "hold_the_line");
        (a, spawn(w, B, UnitKind::Horseman, 9))
    });
    let before = view(&sim)
        .own_unit(archer)
        .and_then(|u| view(&sim).forecast_return_at(archer, enemy, u.plot))
        .unwrap();
    let at = view(&sim)
        .forecast_return_at(archer, enemy, plot(7))
        .unwrap();
    assert_eq!(at.defender_strength, before.defender_strength + 20);
    sim.execute(
        A,
        Command::Movement(MoveUnit {
            unit: archer,
            to: plot(7),
        }),
    )
    .unwrap();
    assert_eq!(
        view(&sim)
            .own_unit(archer)
            .and_then(|u| view(&sim).forecast_return_at(archer, enemy, u.plot)),
        Some(at)
    );
}

#[test]
fn crowded_escort_must_clear_the_firing_plot_even_for_expert_marksman() {
    let (mut sim, (a, extra)) = scenario(&[PlayerKind::Major; 2], |w| {
        duel(w);
        let a = spawn(w, A, UnitKind::Archer, 7);
        learn(w, a, "expert_marksman");
        w.set_unit_attacks_remaining(a, 2);
        let builder = spawn(w, A, UnitKind::Builder, 7);
        w.link_escort(a, builder);
        let extra = spawn(w, A, UnitKind::Builder, 7);
        spawn(w, B, UnitKind::Warrior, 9);
        (a, extra)
    });
    let shot = Command::Combat(CombatOrder::Attack {
        attacker: a,
        mode: Ranged,
        plot: plot(9),
    });
    assert!(!view(&sim).can_attack(a, Ranged, plot(9)));
    assert!(
        !view(&sim)
            .spatial_queries(Default::default())
            .attack_origins(a, Ranged, plot(9), 1)
            .contains(&plot(7))
    );
    assert!(sim.validate(A, &shot).is_err());
    sim.execute(
        A,
        Command::Movement(MoveUnit {
            unit: extra,
            to: plot(6),
        }),
    )
    .unwrap();
    sim.execute(A, shot.clone()).unwrap();
    let mut saved = resume(&sim);
    assert!(view(&saved).can_attack(a, Ranged, plot(9)));
    assert!(view(&saved).iter_legal_step_moves(a).next().is_none());
    sim.execute(A, shot.clone()).unwrap();
    saved.execute(A, shot).unwrap();
    assert_eq!(saved.state(), sim.state());
}

#[test]
fn depredation_spends_individual_moves_but_only_prior_movement_blocks_recovery() {
    for moved in [false, true] {
        let (mut sim, horse) = scenario(&[PlayerKind::Major; 2], |w| {
            duel(w);
            let horse = spawn(w, A, UnitKind::Horseman, if moved { 6 } else { 7 });
            learn(w, horse, "depredation");
            w.set_improvement(plot(7), ImprovementKind::Mine);
            w.set_route(plot(7), c6_core::RouteTier::Ancient);
            w.set_unit_hp(horse, 60);
            let resource = stock_rules()
                .unit(UnitKind::Horseman)
                .prereq_resource
                .unwrap();
            w.set_strategic_stock(A, resource, 1);
            horse
        });
        if moved {
            sim.execute(
                A,
                Command::Movement(MoveUnit {
                    unit: horse,
                    to: plot(7),
                }),
            )
            .unwrap();
        }
        for order in [
            CombatOrder::Pillage { unit: horse },
            CombatOrder::PillageRoute { unit: horse },
        ] {
            sim.execute(A, Command::Combat(order)).unwrap();
        }
        sim.execute(A, Command::Movement(FortifyUnit { unit: horse }))
            .unwrap();
        let u = view(&sim).own_unit(horse).unwrap();
        assert_eq!(u.fortified_turns, 0);
        assert_eq!(
            u.movement,
            MovementPoints::from_whole(if moved { 1 } else { 2 })
        );
        sim.execute(A, Command::EndTurn).unwrap();
        crate::finish_recovery_round(&mut sim);
        assert_eq!(
            view(&sim).own_unit(horse).unwrap().hp,
            if moved { 60 } else { 70 }
        );
    }
}

#[test]
fn escort_neither_discounts_pillage_nor_keeps_next_turn_threat_exhausted() {
    let (sim, horse) = scenario(&[PlayerKind::Major; 2], |w| {
        duel(w);
        let horse = spawn(w, A, UnitKind::Horseman, 7);
        let builder = spawn(w, A, UnitKind::Builder, 7);
        w.link_escort(horse, builder);
        w.set_unit_movement(horse, MovementPoints::from_whole(2));
        w.set_improvement(plot(7), ImprovementKind::Mine);
        let archer = spawn(w, B, UnitKind::Archer, 10);
        let escort = spawn(w, B, UnitKind::Builder, 10);
        w.link_escort(archer, escort);
        for unit in [archer, escort] {
            w.set_unit_movement(unit, MovementPoints::ZERO);
        }
        spawn(w, A, UnitKind::Scout, 11);
        horse
    });
    assert!(!view(&sim).can_pillage(horse));
    assert!(
        sim.validate(A, &Command::Combat(CombatOrder::Pillage { unit: horse }))
            .is_err()
    );
    let v = view(&sim);
    let mut q = v.spatial_queries(Default::default());
    assert_eq!(q.danger()[plot(7).index()], 0);
    assert_eq!(q.next_turn_danger()[plot(7).index()], 1);
}

#[test]
fn a_stalled_district_attack_costs_escort_recovery_but_a_unit_attack_does_not() {
    for district in [false, true] {
        let (mut sim, (guard, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            spawn(w, A, UnitKind::Settler, 2);
            let city = found(w, B, 7);
            w.set_war(A, B, true);
            if district {
                ground::fort(w, city);
            } else {
                spawn(w, B, UnitKind::Warrior, 6);
            }
            let guard = spawn(w, A, UnitKind::Warrior, 5);
            let builder = spawn(w, A, UnitKind::Builder, 5);
            w.set_unit_hp(builder, 70);
            w.link_escort(guard, builder);
            (guard, builder)
        });
        attack(&mut sim, guard, 6);
        assert_eq!(view(&sim).own_unit(builder).unwrap().plot, plot(5));
        sim.execute(A, Command::EndTurn).unwrap();
        crate::finish_recovery_round(&mut sim);
        assert_eq!(
            view(&sim).own_unit(builder).unwrap().hp,
            if district { 70 } else { 80 }
        );
    }
}

#[test]
fn sentry_requires_a_parent_and_immediately_changes_alert_through_woods() {
    let r = stock_rules();
    let k = |key| r.promotions.iter().find(|p| p.key == key).unwrap().kind;
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        duel(w);
        w.set_feature(plot(5), c6_rules::Feature::Woods);
        spawn(w, B, UnitKind::Warrior, 6);
        let scout = spawn(w, A, UnitKind::Scout, 4);
        learn(w, scout, "alpine");
        w.set_unit_level(scout, 1);
        w.set_unit_xp(scout, 45);
        scout
    });
    let options = view(&sim).iter_legal_promotions(unit).collect::<Vec<_>>();
    assert!(options.contains(&k("sentry")) && options.contains(&k("guerrilla")));
    assert!(!options.contains(&k("spyglass")) && !options.contains(&k("ambush")));
    assert!(c6_sim::movement::orders::can_alert(
        sim.state(),
        view(&sim).actor(),
        unit
    ));
    sim.execute(
        A,
        Command::Unit(UnitOrder::PromoteUnit {
            unit,
            promotion: k("sentry"),
        }),
    )
    .unwrap();
    let saved = resume(&sim);
    assert!(view(&saved).is_visible(plot(6)));
    assert!(!c6_sim::movement::orders::can_alert(
        saved.state(),
        view(&saved).actor(),
        unit
    ));
    assert!(
        saved
            .validate(A, &Command::Movement(MovementOrder::Alert { unit }))
            .is_err()
    );
}
