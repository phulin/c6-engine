use super::*;
use PlayerKind::{Barbarian, FreeCities, Major};
use c6_core::UnitKind;
use c6_rules::{Leader, training::Training};
use duel_promotions::{duel, kind, veteran};

fn view(game: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(game, A).unwrap()
}
fn resume(game: &Simulator) -> Simulator {
    let bytes = bincode::serialize(game.state()).unwrap();
    Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
}

#[test]
fn prince_duel_credits_the_last_point_once_and_a_spent_archer_waits_to_promote() {
    let (mut game, (archer, target)) = duel(|w, [p, _, q]| {
        let archer = spawn_at(w, A, UnitKind::Archer, p);
        w.set_unit_xp(archer, 14);
        spawn_at(w, B, UnitKind::Warrior, q);
        (archer, q)
    });
    assert_eq!(
        c6_sim::combat::prepare_unit_attack(
            game.world(),
            view(&game).actor(),
            archer,
            AttackMode::Ranged,
            target
        )
        .ok()
        .map(|plan| c6_sim::combat::forecast_experience(game.world(), plan)),
        Some(1)
    );
    assert_eq!(
        c6_sim::combat::prepare_unit_attack(game.world(), B, archer, AttackMode::Ranged, target)
            .ok()
            .map(|plan| c6_sim::combat::forecast_experience(game.world(), plan)),
        None
    );
    let mut copy = resume(&game);
    for sim in [&mut game, &mut copy] {
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker: archer,
                mode: AttackMode::Ranged,
                plot: target,
            }),
        )
        .unwrap();
        assert_eq!(view(sim).own_unit(archer).unwrap().xp, 15);
        assert!(view(sim).iter_legal_promotions(archer).next().is_none());
        assert_eq!(
            c6_sim::combat::prepare_unit_attack(
                sim.world(),
                view(sim).actor(),
                archer,
                AttackMode::Ranged,
                target
            )
            .ok()
            .map(|plan| c6_sim::combat::forecast_experience(sim.world(), plan)),
            None
        );
    }
    assert_eq!(game.state(), copy.state());
}

#[test]
fn promoted_unit_soft_cap_precedes_training_but_free_city_district_still_multiplies() {
    for (owner, city, expected) in [
        (Barbarian, false, 1),
        (FreeCities, false, 1),
        (FreeCities, true, 2),
        (Major, true, 5),
    ] {
        let (mut sim, a) = scenario(&[Major, owner], |w| {
            found(w, A, 2);
            if city {
                found(w, B, 8);
            } else {
                spawn(w, B, UnitKind::Warrior, 8);
            }
            w.set_war(A, B, true);
            let a = spawn(w, A, UnitKind::Archer, 6);
            veteran(w, a, &["volley"]);
            {
                w.add_unit_training(a, Training::Barracks);
                w.add_unit_training(a, Training::Armory);
            };
            a
        });
        let cmd = Command::Combat(CombatOrder::Attack {
            attacker: a,
            mode: AttackMode::Ranged,
            plot: plot(8),
        });
        assert_eq!(
            c6_sim::combat::prepare_unit_attack(
                sim.world(),
                view(&sim).actor(),
                a,
                AttackMode::Ranged,
                plot(8)
            )
            .ok()
            .map(|plan| c6_sim::combat::forecast_experience(sim.world(), plan)),
            Some(expected)
        );
        let mut copy = resume(&sim);
        sim.execute(A, cmd.clone()).unwrap();
        copy.execute(A, cmd).unwrap();
        assert_eq!(sim.state(), copy.state());
        assert_eq!(view(&sim).own_unit(a).unwrap().xp, 15 + expected);
    }
}

#[test]
fn building_a_roman_fort_spends_the_charge_but_preserves_the_legions_prior_eligibility() {
    let r = stock_rules();
    let legion = kind("roman_legion");
    let improvement = r
        .improvements
        .iter()
        .find(|d| d.key == "roman_fort")
        .unwrap()
        .kind;
    for moved in [false, true] {
        let (mut sim, unit) = scenario(&[Major; 2], |w| {
            {
                w.set_leader(A, Some(Leader::Trajan));
            };
            {
                w.grant_unique_unit_index(A, legion.index());
                w.set_resource_stock(
                    A,
                    c6_core::ResourceKind::new((c6_core::ResourceKind::Iron.index()) as u16),
                    20,
                );
                w.set_gold(A, 100000);
            };
            found(w, A, 2);
            found(w, B, 19);
            let unit = spawn(w, A, legion, if moved { 2 } else { 3 });
            w.set_unit_hp(unit, 55);
            unit
        });
        if moved {
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit { unit, to: plot(3) }),
            )
            .unwrap();
        }
        sim.execute(
            A,
            Command::Unit(UnitOrder::ImproveTile {
                builder: unit,
                improvement,
            }),
        )
        .unwrap();
        let mut game = resume(&sim);
        let u = view(&game).own_unit(unit).unwrap();
        assert!(u.acted_this_turn && u.movement.is_zero() && u.charges == 0);
        assert_eq!(
            view(&game)
                .own_unit(unit)
                .map(|u| c6_sim::movement::orders::recovery(game.world(), u)),
            Some(if moved { 0 } else { 15 })
        );
        game.execute(A, Command::ForceEndTurn).unwrap();
        crate::finish_recovery_round(&mut game);
        assert_eq!(
            view(&game).own_unit(unit).unwrap().hp,
            if moved { 55 } else { 70 }
        );
    }
}

#[test]
fn live_movement_allowance_gates_fortification_separately_from_the_heal_order() {
    let (mut sim, unit) = scenario(&[Major; 2], |w| {
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 20);
        let id = spawn(w, A, UnitKind::Warrior, 7);
        veteran(w, id, &["battlecry", "commando"]);
        w.set_unit_hp(id, 55);
        id
    });
    assert_eq!(
        view(&sim).movement_allowance(unit),
        Some(MovementPoints::from_whole(3))
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::FortifyUntilHealed { unit }),
    )
    .unwrap();
    let mut game = resume(&sim);
    assert_eq!(view(&game).own_unit(unit).unwrap().fortified_turns, 0);
    assert_eq!(
        view(&game)
            .own_unit(unit)
            .map(|u| c6_sim::movement::orders::recovery(game.world(), u)),
        Some(10)
    );
    game.execute(A, Command::EndTurn).unwrap();
    crate::finish_recovery_round(&mut game);
    let u = view(&game).own_unit(unit).unwrap();
    assert_eq!((u.hp, u.fortified_turns), (65, 0));
    game.execute(A, Command::EndTurn).unwrap();
    assert_eq!(game.state().units().get(unit).unwrap().fortified_turns, 1);
}
