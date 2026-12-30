use super::land_promotions::{learn, strength};
use super::*;
use c6_sim::combat;
use c6_sim::state::air::Base;

fn kind(name: &str) -> UnitKind {
    stock_rules()
        .0
        .units
        .iter()
        .find(|d| d.key == name)
        .unwrap()
        .kind
}

fn attack(attacker: UnitId, mode: AttackMode, x: u32) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        mode,
        plot: plot(x),
    })
}

#[test]
fn naval_and_air_matchups_use_combat_type_domain_and_class() {
    use AttackMode::*;
    let (_, i) = stock_rules();
    let ship = kind("battleship");
    let raider = kind("privateer");
    for (own, other, key, mode, offense, defense) in [
        (i.galley, raider, "creeping_attack", Melee, 14, 14),
        (i.galley, ship, "creeping_attack", Melee, 0, 0),
        (raider, i.galley, "homing_torpedoes", Ranged, 10, 10),
        (raider, i.warrior, "homing_torpedoes", Ranged, 0, 0),
        (ship, i.warrior, "preparatory_fire", Ranged, 7, 0),
        (ship, raider, "preparatory_fire", Ranged, 0, 0),
        (ship, i.fighter, "proximity_fuses", Ranged, 0, 7),
        (ship, i.archer, "proximity_fuses", Ranged, 0, 0),
        (i.galley, i.fighter, "reinforced_hull", Ranged, 0, 10),
        (i.galley, i.bomber, "reinforced_hull", Bombard, 0, 0),
        (i.galley, i.archer, "reinforced_hull", Ranged, 0, 10),
        (i.fighter, i.galley, "strafe", Ranged, 17, 0),
        (i.fighter, i.knight, "strafe", Ranged, 0, 0),
    ] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let u = spawn(w, A, own, 5);
            let v = spawn(w, B, other, 6);
            let scores = |w: &WorldMut<'_>| [true, false].map(|a| strength(w, u, v, a, mode));
            let [a, d] = scores(w);
            learn(w, u, key);
            assert_eq!(scores(w), [a + offense, d + defense], "{key}");
        });
    }
}

#[test]
fn boarding_rewards_only_sea_kills_and_silent_running_keeps_the_raider_mobile() {
    let (_, i) = stock_rules();
    for (victim, gold) in [(i.galley, 3000), (i.warrior, 0)] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.set_war(A, B, true);
            for x in 4..=6 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            if victim == i.galley {
                w.set_terrain(plot(7), Terrain::Coast, false);
            }
            let u = spawn(w, A, kind("privateer"), 5);
            learn(w, u, "boarding");
            learn(w, u, "silent_running");
            learn(w, u, "wolfpack");
            w.edit_unit(u, |x| x.attacks_remaining = 2);
            let v = spawn(w, B, victim, 7);
            w.edit_unit(v, |x| x.hp = 1);
            u
        });
        let before = sim.state().players().get(A).unwrap().gold;
        sim.execute(A, attack(unit, AttackMode::Ranged, 7)).unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().gold - before, gold);
        assert_eq!(sim.state().units().get(unit).unwrap().attacks_remaining, 1);
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_step(unit, plot(4))
        );
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(4) }),
        )
        .unwrap();
    }
}

#[test]
fn moving_before_an_extra_shot_is_legal_but_moving_between_shots_is_not() {
    let (_, i) = stock_rules();
    for (unit_kind, enemy, promotion) in [
        (i.archer, i.warrior, "expert_marksman"),
        (kind("privateer"), kind("battleship"), "wolfpack"),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.set_war(A, B, true);
            if unit_kind != i.archer {
                for x in 4..=7 {
                    w.set_terrain(plot(x), Terrain::Coast, false);
                }
            }
            let u = spawn(w, A, unit_kind, 4);
            learn(w, u, promotion);
            assert_eq!(
                combat::attacks_per_turn(
                    stock_rules().0,
                    w.state(),
                    w.state().units().get(u).unwrap()
                ),
                2
            );
            w.edit_unit(u, |x| x.attacks_remaining = 2);
            spawn(w, B, enemy, 7);
            u
        });
        let step = |x| Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) });
        sim.execute(A, step(5)).unwrap();
        let shot = || attack(unit, AttackMode::Ranged, 7);
        sim.execute(A, shot()).unwrap();
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.can_attack(unit, AttackMode::Ranged, plot(7)));
        assert!(v.legal_step_moves(unit).is_empty());
        assert!(sim.validate(A, &step(4)).is_err());
        let mut q = v.spatial_queries();
        assert!(q.reach(unit, 1).iter().all(|a| a.plot == plot(5)));
        assert_eq!(
            q.attack_origins(unit, AttackMode::Ranged, plot(7), 1),
            &[plot(5)]
        );
        sim.execute(A, shot()).unwrap();
        let u = sim.state().units().get(unit).unwrap();
        assert!(u.movement.is_zero());
        assert_eq!(u.attacks_remaining, 0);
    }
}

#[test]
fn carrier_capacity_stacks_only_the_three_deck_upgrades() {
    let (r, i) = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        w.set_terrain(plot(5), Terrain::Coast, false);
        let carrier = spawn(w, A, i.aircraft_carrier, 5);
        let base = Base::Carrier(carrier);
        let fill = |w: &mut WorldMut<'_>| {
            assert_eq!(
                combat::air::available_base(r, w.state(), A, base),
                Some(plot(5))
            );
            let plane = spawn(w, A, i.fighter, 5);
            w.base_aircraft(plane, base);
        };
        fill(w);
        fill(w);
        for key in ["flight_deck", "hangar_deck", "folding_wings"] {
            assert!(combat::air::available_base(r, w.state(), A, base).is_none());
            learn(w, carrier, key);
            fill(w);
        }
        learn(w, carrier, "super_carrier");
        assert!(combat::air::available_base(r, w.state(), A, base).is_none());
    });
}

#[test]
fn naval_healing_uses_territory_and_crew_promotions_restore_active_units() {
    let (r, i) = stock_rules();
    let (mut sim, units) = scenario(&[PlayerKind::Major; 2], |w| {
        let (home, _, _) = super::super::trade::setup(w, 18);
        // The round wraps through taxation before this fixture reads HP.
        w.player_mut(A).unwrap().set_gold(100000);
        let mut units = vec![];
        for (kind, x, key, acted, hp) in [
            (i.galley, 3, "auxiliary_ships", false, 70),
            (i.galley, 5, "auxiliary_ships", false, 60),
            (i.galley, 6, "auxiliary_ships", true, 50),
            (kind("quadrireme"), 17, "supply_fleet", false, 55),
            (i.aircraft_carrier, 7, "super_carrier", false, 60),
            (i.aircraft_carrier, 8, "deck_crews", true, 60),
            (i.aircraft_carrier, 9, "super_carrier", true, 50),
            (i.fighter, 2, "ground_crews", true, 70),
        ] {
            if x != 2 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            let u = spawn(w, A, kind, x);
            if kind == i.fighter {
                w.base_aircraft(u, Base::Center(home));
                w.player_mut(A).unwrap().strategic_stock_mut()
                    [r.unit(kind).prereq_resource.unwrap().index()] = 20;
            }
            learn(w, u, key);
            if x == 8 {
                learn(w, u, "super_carrier");
            }
            w.edit_unit(u, |u| {
                u.hp = 50;
                u.acted_this_turn = acted;
                u.eligible_to_heal = !acted || matches!(key, "deck_crews" | "ground_crews");
            });
            units.push((u, key, hp));
        }
        units
    });
    sim.execute(A, Command::EndTurn).unwrap();
    crate::finish_recovery_round(&mut sim);
    for (u, key, hp) in units {
        assert_eq!(sim.state().units().get(u).unwrap().hp, hp, "{key}");
    }
}

#[test]
fn disciples_spreads_the_founders_religion_around_the_victor_before_advancing() {
    let (_, i) = stock_rules();
    for disciples in [false, true] {
        let (mut sim, (monk, near, far, faith)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let near = found(w, B, 5);
            let far = found(w, B, 18);
            w.set_war(A, B, true);
            let faith = w.insert_religion(c6_sim::state::Religion {
                id: c6_core::ReligionId::NONE,
                founder: A,
                holy_city: home,
                founder_belief: i.belief_tithe,
                follower_belief: i.belief_work_ethic,
                worship: None,
                enhancer: None,
            });
            let monk = spawn(w, A, kind("warrior_monk"), 11);
            if disciples {
                learn(w, monk, "monk_disciples");
            }
            learn(w, monk, "monk_sweeping_wind");
            w.edit_unit(monk, |u| u.attacks_remaining = 2);
            let target = spawn(w, B, i.warrior, 12);
            w.edit_unit(target, |u| u.hp = 1);
            (monk, near, far, faith)
        });
        sim.execute(A, attack(monk, AttackMode::Melee, 12)).unwrap();
        let s = sim.state();
        let u = s.units().get(monk).unwrap();
        assert_eq!(u.plot, plot(12));
        assert_eq!(u.attacks_remaining, 1);
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_step(monk, plot(13))
        );
        assert_eq!(
            s.cities().get(near).unwrap().pressure_q8(faith),
            if disciples { 250 * 256 } else { 0 }
        );
        assert_eq!(s.cities().get(far).unwrap().pressure_q8(faith), 0);
    }
}

#[test]
fn twilight_veil_hides_a_monk_until_the_observer_gets_close() {
    let (_, i) = stock_rules();
    let (mut sim, (unit, monk)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.set_war(A, B, true);
        let monk = spawn(w, B, kind("warrior_monk"), 6);
        learn(w, monk, "monk_twilight_veil");
        (spawn(w, A, i.warrior, 4), monk)
    });
    let seen = |s: &Simulator| {
        PlayerView::from_simulator(s, A)
            .unwrap()
            .iter_visible_foreign_units()
            .any(|u| u.id == monk)
    };
    assert!(!seen(&sim));
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(5) }),
    )
    .unwrap();
    assert!(seen(&sim));
}
