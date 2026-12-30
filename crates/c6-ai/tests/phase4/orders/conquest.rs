use super::*;
use c6_ai::{HeuristicPolicy, Policy};
use c6_core::UnitKind;
use c6_rules::Feature;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn embarked(w: &mut WorldMut<'_>, kind: UnitKind) -> UnitId {
    let id = spawn(w, A, kind, 5);
    w.edit_unit(id, |u| u.embarked = true);
    id
}

fn shore(w: &mut WorldMut<'_>) {
    spawn(w, A, UnitKind::Settler, 1);
    spawn(w, B, UnitKind::Settler, 20);
    w.set_war(A, B, true);
    w.set_terrain(plot(5), Terrain::Coast, false);
    w.player_facts_mut(A)
        .unwrap()
        .techs
        .insert(c6_core::TechKind::Shipbuilding.index());
}

#[test]
fn landing_uses_the_target_coast_for_both_the_weapon_and_the_penalty() {
    let r = stock_rules();
    for lake in [true, false] {
        let (mut sim, (unit, ram, defender)) = scenario(&[PlayerKind::Major; 2], |w| {
            shore(w);
            if lake {
                w.set_feature(plot(5), Feature::Lake);
            }
            let unit = embarked(w, UnitKind::Horseman);
            let ram = embarked(w, UnitKind::BatteringRam);
            w.link_escort(unit, ram);
            let defender = spawn(w, B, UnitKind::Warrior, 6);
            w.edit_unit(defender, |d| d.hp = 1);
            (unit, ram, defender)
        });
        let v = view(&sim);
        let attack = v
            .iter_legal_attacks(unit)
            .find(|a| a.target_plot == plot(6))
            .unwrap();
        // A land attack from a lake retains Ancient embarked strength.
        // A sea landing restores the weapon, then subtracts the shore penalty.
        assert_eq!(
            attack.forecast.attacker_strength,
            if lake {
                10
            } else {
                i32::from(r.unit(UnitKind::Horseman).melee) - 10
            }
        );
        let mut direct = restore(&sim);
        super::super::attack(&mut direct, unit, 6);
        issue(
            &mut sim,
            AttackMove {
                unit,
                destination: plot(6),
            },
        );
        assert_eq!(sim.state(), direct.state());
        assert!(sim.state().units().get(defender).is_none());
        for id in [unit, ram] {
            let member = view(&sim).own_unit(id).unwrap();
            assert_eq!(member.plot, plot(6));
            assert!(!member.embarked && !member.has_pending_operation());
            assert!(member.movement.is_zero());
        }
    }
}

#[test]
fn attack_cannot_park_a_ship_on_the_final_edge_but_an_earlier_landing_can() {
    for enemy in [6, 7] {
        let (mut sim, (ship, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
            shore(w);
            // A one-hex beach with no alternative landing path.
            for p in w.state().board().geometry().neighbors_raw(plot(5)) {
                if p != plot(6) {
                    w.set_terrain(p, Terrain::Mountain, false);
                }
            }
            let ship = spawn(w, A, UnitKind::Galley, 5);
            let unit = embarked(w, UnitKind::Warrior);
            w.link_escort(ship, unit);
            spawn(w, B, UnitKind::Warrior, enemy);
            (ship, unit)
        });
        let destination = plot(enemy);
        let v = view(&sim);
        let mut q = v.spatial_queries(Default::default());
        if enemy == 6 {
            assert!(!v.can_attack(unit, AttackMode::Melee, destination));
            assert!(q.ordered(unit, destination, MovePolicy::PREVIEW).is_none());
            assert!(
                !q.attack_origins(unit, AttackMode::Melee, destination, 1)
                    .contains(&plot(5))
            );
            issue(&mut sim, AttackMove { unit, destination });
            assert_eq!(view(&sim).own_unit(unit).unwrap().plot, plot(5));
            assert!(view(&sim).own_unit(ship).unwrap().escort.is_some());
            issue(&mut sim, BreakEscort { unit: ship });
            assert!(view(&sim).can_attack(unit, AttackMode::Melee, destination));
        } else {
            assert!(
                q.attack_origins(unit, AttackMode::Melee, destination, 2)
                    .contains(&plot(6))
            );
            issue(&mut sim, MoveUnit { unit, to: plot(6) });
            next(&mut sim);
            assert!(view(&sim).can_attack(unit, AttackMode::Melee, destination));
        }
        assert_eq!(view(&sim).own_unit(ship).unwrap().plot, plot(5));
    }
}

#[test]
fn queued_reinforcement_follows_a_ranged_kill_but_never_repeats_the_attack() {
    let (mut sim, (unit, archer, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        w.set_war(A, B, true);
        let unit = spawn(w, A, UnitKind::Warrior, 5);
        // Spend the last action on approach. A movement lock alone
        // would still let the warrior attack before the archer fires.
        w.edit_unit(unit, |u| u.movement = MovementPoints::ONE);
        let archer = spawn(w, A, UnitKind::Archer, 8);
        let enemy = spawn(w, B, UnitKind::Warrior, 7);
        w.edit_unit(enemy, |u| u.hp = 1);
        (unit, archer, enemy)
    });
    let destination = plot(7);
    issue(&mut sim, AttackMove { unit, destination });
    assert!(view(&sim).can_cancel(unit));
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: archer,
            mode: AttackMode::Ranged,
            plot: destination,
        }),
    )
    .unwrap();
    assert!(sim.state().units().get(enemy).is_none());
    let mut resumed = restore(&sim);
    next(&mut resumed);
    let u = view(&resumed).own_unit(unit).unwrap();
    assert_eq!(u.plot, destination);
    assert!(!u.has_pending_operation());
    assert_eq!(u.attacks_remaining, 1);
}

#[test]
fn coastal_city_admits_the_ship_and_a_saved_reinforcement_cannot_stack_on_the_winner() {
    let (mut sim, (ship, unit, follower, city)) = scenario(&[PlayerKind::Major; 2], |w| {
        shore(w);
        found(w, A, 1);
        found(w, B, 16);
        let city = found(w, B, 6);
        w.edit_city(city, |c| c.hp = 1);
        let ship = spawn(w, A, UnitKind::Galley, 5);
        let unit = embarked(w, UnitKind::Swordsman);
        w.link_escort(ship, unit);
        let follower = spawn(w, A, UnitKind::Warrior, 8);
        // Reserve the final attack for the ship. The follower must spend
        // its last action on the approach to leave a pending order.
        w.edit_unit(follower, |u| u.movement = MovementPoints::ONE);
        (ship, unit, follower, city)
    });
    let destination = plot(6);
    issue(
        &mut sim,
        AttackMove {
            unit: follower,
            destination,
        },
    );
    assert!(view(&sim).can_cancel(follower));
    issue(&mut sim, AttackMove { unit, destination });
    assert_eq!(sim.state().pending_capture().unwrap().city, city);
    for id in [unit, ship] {
        let u = view(&sim).own_unit(id).unwrap();
        assert_eq!(u.plot, destination);
        assert!(!u.embarked && !u.has_pending_operation());
    }
    let mut sim = restore(&sim);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    let mut rng = sim.state().rng().policy;
    for actor in [A, B] {
        let mut policy = HeuristicPolicy::new();
        while !sim.obligations(actor).is_empty() {
            let cmd =
                policy.choose_command(&PlayerView::from_simulator(&sim, actor).unwrap(), &mut rng);
            sim.execute(actor, cmd).unwrap();
        }
        sim.execute(actor, Command::EndTurn).unwrap();
    }
    assert_eq!(view(&sim).own_unit(unit).unwrap().plot, destination);
    let u = view(&sim).own_unit(follower).unwrap();
    assert_eq!(u.plot, plot(7));
    assert!(!u.has_pending_operation());
    assert_eq!(u.attacks_remaining, 1);
}
