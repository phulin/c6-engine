use super::duel_promotions::{duel, kind, veteran};
use super::land_promotions::strength;
use super::*;
use AttackMode::Bombard;
use c6_core::UnitKind;
use c6_sim::combat;
use c6_sim::state::diplomacy::{Deal, Terms};

fn view(s: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(s, A).unwrap()
}

fn fire(attacker: UnitId, plot: PlotId) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        mode: Bombard,
        plot,
    })
}

#[test]
fn duel_drone_moves_into_position_before_a_veteran_shot_and_replay() {
    let (mut sim, (gun, drone, enemy, middle, to)) = duel(|w, [from, middle, to]| {
        let gun = spawn_at(w, A, kind("artillery"), from);
        veteran(w, gun, &["grape_shot", "shrapnel", "expert_crew"]);
        w.edit_unit(gun, |u| u.xp = 149);
        let g = w.state().board().geometry();
        let start = g
            .in_radius(middle, 1)
            .map(|(p, _)| p)
            .find(|&p| {
                p != to && g.distance(from, p) == 2 && w.state().board().natural_wonder(p).is_none()
            })
            .unwrap();
        w.set_terrain(start, Terrain::Grassland, false);
        w.set_feature(start, c6_rules::Feature::None);
        let drone = spawn_at(w, A, kind("drone"), start);
        // Move from two hexes away to one, across the gun's field of fire.
        let enemy = spawn_at(w, B, kind("mechanized_infantry"), to);
        (gun, drone, enemy, middle, to)
    });
    let forecast = |s: &Simulator| {
        view(s)
            .iter_legal_attacks(gun)
            .find(|a| a.target_plot == to)
            .unwrap()
            .forecast
    };
    assert_eq!(view(&sim).attack_range(gun, Bombard), Some(2));
    let initial = forecast(&sim);
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: drone,
            to: middle,
        }),
    )
    .unwrap();
    let f = forecast(&sim);
    assert_eq!(view(&sim).attack_range(gun, Bombard), Some(3));
    assert_eq!(f.attacker_strength, initial.attacker_strength + 5);
    let mut rng = sim.state().rng().gameplay;
    let hit = combat::compute_damage(
        f.attacker_strength,
        f.defender_strength,
        rng.below(12) as i32,
        100,
    );
    let bytes = bincode::serialize(sim.state()).unwrap();
    let mut replay = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
    assert_eq!(
        sim.execute(A, fire(gun, to)).unwrap(),
        replay.execute(A, fire(gun, to)).unwrap()
    );
    assert_eq!(sim.state(), replay.state());
    assert_eq!(
        i32::from(sim.state().units().get(enemy).unwrap().hp),
        100 - hit
    );
    let u = sim.state().units().get(gun).unwrap();
    assert_eq!((u.level, u.xp, u.attacks_remaining), (3, 150, 0));
}

#[test]
fn observer_tags_apply_once_per_eligible_weapon() {
    let r = stock_rules();
    scenario(&[PlayerKind::Major; 2], |w| {
        let other = spawn(w, B, UnitKind::Warrior, 9);
        let gun = spawn(w, A, UnitKind::Catapult, 5);
        for key in [
            "catapult",
            "trebuchet",
            "bombard",
            "artillery",
            "rocket_artillery",
            "archer",
            "battleship",
        ] {
            let k = kind(key);
            let siege = r.unit(k).bombard > 0;
            let bonus = if matches!(key, "artillery" | "rocket_artillery") {
                5
            } else {
                0
            };
            let mode = if siege { Bombard } else { AttackMode::Ranged };
            let stats = |w: &WorldMut<'_>| {
                let s = w.state();
                (
                    combat::attack_range(
                        c6_sim::World::from_parts(r, s, &SimRuntime::rebuild(s)),
                        s.units().get(gun).unwrap(),
                        mode,
                    ),
                    strength(w, gun, other, true, mode),
                    strength(w, gun, other, false, AttackMode::Melee),
                )
            };
            w.edit_unit(gun, |u| u.kind = k);
            let (range, attack, defense) = stats(w);
            let balloon = spawn(w, A, kind("observation_balloon"), 5);
            let supported = range + u32::from(siege);
            assert_eq!(stats(w), (supported, attack, defense), "{key}");
            let drone = spawn(w, A, kind("drone"), 4);
            let expected = (supported, attack + bonus, defense + bonus);
            assert_eq!(stats(w), expected, "{key}");
            w.edit_unit(balloon, |u| u.kind = kind("drone"));
            assert_eq!(stats(w), expected, "{key}");
            w.delay_unit_death(drone);
            w.delay_unit_death(balloon);
        }
    });
}

#[test]
fn forward_observers_and_drone_combine_against_walls_at_four_hexes() {
    let (mut sim, (gun, city)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        let city = found(w, B, 9);
        w.set_war(A, B, true);
        w.edit_city(city, |c| {
            c.outer_max_hp = 200;
            c.outer_hp = 200;
        });
        let gun = spawn(w, A, kind("artillery"), 5);
        veteran(
            w,
            gun,
            &["crew_weapons", "shells", "expert_crew", "forward_observers"],
        );
        spawn(w, A, kind("drone"), 5);
        (gun, city)
    });
    assert_eq!(view(&sim).attack_range(gun, Bombard), Some(4));
    let f = view(&sim)
        .iter_legal_attacks(gun)
        .find(|a| a.target_plot == plot(9))
        .unwrap()
        .forecast;
    assert_eq!(f.attacker_strength, 95);
    assert_eq!(f.defender_damage, 1);
    let mut rng = sim.state().rng().gameplay;
    rng.below(12);
    let hit = combat::compute_damage(95, f.defender_strength, rng.below(12) as i32, 200);
    sim.execute(A, fire(gun, plot(9))).unwrap();
    assert_eq!(
        i32::from(sim.state().cities().get(city).unwrap().outer_hp),
        200 - hit
    );
}

#[test]
fn prospective_origins_gain_and_lose_assistance_and_carry_linked_observers() {
    for (support, escort, ready) in [(4, false, false), (7, false, true), (5, true, true)] {
        let (sim, gun) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 1);
            found(w, B, 16);
            w.set_war(A, B, true);
            let gun = spawn(w, A, kind("artillery"), 5);
            veteran(w, gun, &["crew_weapons", "shells", "expert_crew"]);
            let balloon = spawn(w, A, kind("observation_balloon"), support);
            if escort {
                w.link_escort(gun, balloon);
            }
            spawn(w, A, kind("scout"), 10);
            spawn(w, B, kind("infantry"), 9);
            gun
        });
        assert_eq!(
            view(&sim)
                .spatial_queries(Default::default())
                .attack_origins(gun, Bombard, plot(9), 1)
                .contains(&plot(6)),
            ready,
            "{support}"
        );
    }
}

#[test]
fn allies_and_subject_city_states_provide_observation_but_neutrals_do_not() {
    for (third, friendly) in [
        (PlayerKind::Major, true),
        (PlayerKind::CityState, true),
        (PlayerKind::Major, false),
    ] {
        let (sim, gun) = scenario(&[PlayerKind::Major, PlayerKind::Major, third], |w| {
            w.set_met(A, C);
            if third == PlayerKind::CityState {
                w.add_envoys(A, C, 3);
            } else if friendly {
                w.add_deal(Deal {
                    from: A,
                    to: C,
                    active: true,
                    expires: 20,
                    terms: Terms {
                        alliance: Some(c6_rules::Alliance::Economic),
                        ..Default::default()
                    },
                });
            }
            spawn(w, C, kind("drone"), 6);
            spawn(w, A, kind("artillery"), 5)
        });
        assert_eq!(
            view(&sim).attack_range(gun, Bombard),
            Some(if friendly { 3 } else { 2 })
        );
    }
}

#[test]
fn hidden_drones_do_not_extend_observed_threats_or_projected_counters() {
    for visible in [false, true] {
        let (sim, (gun, target)) = scenario(&[PlayerKind::Major; 2], |w| {
            w.set_war(A, B, true);
            let target = spawn(w, A, kind("warrior"), 5);
            let gun = spawn(w, B, kind("artillery"), 7);
            spawn(w, B, kind("drone"), if visible { 6 } else { 8 });
            (gun, target)
        });
        let v = view(&sim);
        assert!(v.is_visible(plot(7)));
        assert!(!v.is_visible(plot(8)));
        assert_eq!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .attack_range(gun, Bombard),
            Some(3)
        );
        assert_eq!(
            v.visible_threat(gun).unwrap().reach,
            Some(2 + u32::from(visible))
        );
        assert_eq!(
            v.own_unit(target)
                .and_then(|u| v.forecast_return_at(target, gun, u.plot))
                .unwrap()
                .attacker_strength,
            63 + 5 * i32::from(visible)
        );
        assert_eq!(
            v.spatial_queries(Default::default()).danger()[plot(4).index()],
            u16::from(visible)
        );
    }
}

#[test]
fn partial_placement_separates_the_observer_until_the_next_formation_move() {
    for key in ["observation_balloon", "drone"] {
        let (mut sim, (gun, observer, from, middle, target)) = duel(|w, [from, middle, target]| {
            let gun = spawn_at(w, A, kind("artillery"), target);
            veteran(w, gun, &["crew_weapons", "shells", "expert_crew"]);
            let observer = spawn_at(w, A, kind(key), target);
            w.link_escort(gun, observer);
            // The formation captain was accepted, but placement stopped
            // before its support member. Membership is retained.
            w.place_formation_prefix(gun, from, 1);
            let enemy = w
                .state()
                .board()
                .geometry()
                .in_radius(target, 1)
                .map(|(p, _)| p)
                .find(|&p| {
                    w.state().board().geometry().distance(from, p) == 3
                        && w.state().board().natural_wonder(p).is_none()
                })
                .unwrap();
            w.set_terrain(enemy, Terrain::Grassland, false);
            w.set_feature(enemy, c6_rules::Feature::None);
            spawn_at(w, B, kind("infantry"), enemy);
            (gun, observer, from, middle, enemy)
        });
        let v = view(&sim);
        assert_eq!(v.attack_range(gun, Bombard), Some(2));
        assert!(!v.can_attack(gun, Bombard, target));
        assert!(
            !v.spatial_queries(Default::default())
                .attack_origins(gun, Bombard, target, 1)
                .contains(&from)
        );
        let before = v
            .projected_attack(gun, Bombard, target)
            .unwrap()
            .forecast
            .attacker_strength;
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit {
                unit: gun,
                to: middle,
            }),
        )
        .unwrap();
        let v = view(&sim);
        assert_eq!(v.own_unit(observer).unwrap().plot, middle);
        assert_eq!(v.attack_range(gun, Bombard), Some(3));
        let after = v
            .iter_legal_attacks(gun)
            .find(|a| a.target_plot == target)
            .unwrap()
            .forecast;
        assert_eq!(
            after.attacker_strength,
            before + if key == "drone" { 5 } else { 0 }
        );
        sim.execute(A, fire(gun, target)).unwrap();
    }
}

#[test]
fn escort_changes_sample_live_allowances_and_preserve_the_original_groups_moved_flag() {
    use MovementOrder::{BreakEscort, Escort, MoveUnit};
    let (mut sim, (guard, charge, convoy)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 1);
        found(w, B, 14);
        w.set_terrain(plot(6), Terrain::Grassland, true);
        w.set_feature(plot(6), c6_rules::Feature::Woods);
        let gun = spawn(w, A, kind("artillery"), 5);
        let balloon = spawn(w, A, kind("observation_balloon"), 5);
        let convoy = spawn(w, A, kind("supply_convoy"), 3);
        (gun, balloon, convoy)
    });
    let step = |unit, x| Command::Movement(MoveUnit { unit, to: plot(x) });
    // Both units still have their original two points when the convoy arrives.
    sim.execute(A, step(convoy, 4)).unwrap();
    sim.execute(A, Command::Movement(Escort { guard, charge }))
        .unwrap();
    for id in [guard, charge] {
        assert!(sim.state().units().get(id).unwrap().has_moved);
        assert!(sim.validate(A, &step(id, 6)).is_err());
        assert!(
            !view(&sim)
                .spatial_queries(Default::default())
                .reach(id, 1)
                .iter()
                .any(|a| a.plot == plot(6))
        );
    }
    sim.execute(A, step(convoy, 3)).unwrap();
    let mut sim = Simulator::from_snapshot(sim.snapshot());
    // The old formation retains its flag. The departing balloon forms a
    // new one at full allowance and can take the expensive first step.
    sim.execute(A, Command::Movement(BreakEscort { unit: charge }))
        .unwrap();
    assert!(sim.validate(A, &step(guard, 6)).is_err());
    sim.execute(A, step(charge, 6)).unwrap();
    assert_eq!(
        sim.state().units().get(charge).unwrap().movement,
        MovementPoints::ZERO
    );
}
