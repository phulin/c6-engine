use super::*;
use c6_core::UnitKind;
use c6_sim::combat::{self, weapons::forecast};
use c6_sim::state::{
    air::Base,
    diplomacy::{Deal, Terms, WarCause},
};

#[test]
fn silo_strikes_revealed_targets_repeatedly_and_declares_surprise_war_only_on_impact() {
    let (mut sim, (strike, city, battery)) = scenario(&[PlayerKind::Major; 2], |w| {
        let strike = silo(w);
        let city = found(w, B, 10);
        w.set_met(A, B);
        let battery = spawn(w, B, kind("mobile_sam"), 11);
        w.set_unit_embarked(battery, true);
        (strike, city, battery)
    });
    assert!(
        !sim.state()
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(plot(10).index())
    );
    // The minimum ranged record is three, so AA draws a damage roll even before training a ranged unit.
    let mut rng = sim.state().rng().gameplay;
    rng.below(12);
    let preview = forecast(sim.state(), A, strike).unwrap();
    assert_eq!(preview.damage, 100);
    assert!(preview.intercepted);
    launch(&mut sim, strike, true);
    assert_eq!(sim.state().rng().gameplay, rng);
    assert!(!sim.state().has_fallout());
    assert!(!sim.state().is_at_war(A, B));
    assert_eq!(sim.state().units().get(battery).unwrap().hp, 100);
    assert_eq!(sim.state().cities().get(city).unwrap().hp, 200);
    launch(
        &mut sim,
        Strike {
            target: plot(9),
            ..strike
        },
        false,
    );
    assert!(sim.state().is_at_war(A, B));
    assert_eq!(
        sim.state().diplomacy().war_cause(A, B),
        Some(WarCause::Surprise)
    );
    assert_eq!(
        sim.state().players().get(A).unwrap().arsenal.weapons,
        [0, 1]
    );
}

#[test]
fn bomber_exchanges_fire_before_the_delivery_threshold_is_checked() {
    let (mut sim, (strike, plane, fighter)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let enemy = found(w, B, 10);
        arm(w);
        w.set_met(A, B);
        let plane = spawn(w, A, UnitKind::Bomber, 3);
        w.base_aircraft(plane, Base::Center(home));
        let fighter = spawn(w, B, kind("biplane"), 10);
        w.base_aircraft(fighter, Base::Center(enemy));
        w.patrol(fighter, Some(plot(6)));
        spawn(w, B, UnitKind::AntiairGun, 7);
        (
            Strike {
                device: Device::Nuclear,
                launcher: Launcher::Unit(plane),
                target: plot(6),
            },
            plane,
            fighter,
        )
    });
    let mut rng = sim.state().rng().gameplay;
    let average = forecast(sim.state(), A, strike).unwrap();
    assert_eq!(average.damage, 25 + 36);
    assert!(average.intercepted && !average.launcher_destroyed);
    assert_eq!(
        c6_sim::combat::weapons::project(sim.state(), A, strike).map(|x| x.delivery),
        Some(average)
    );
    let mut roll = || rng.below(12) as i32;
    let first = combat::compute_damage(80, 85, roll(), 100);
    let counter = combat::compute_damage(85, 80, roll(), 100);
    let second = combat::compute_damage(90, 85, roll(), 100);
    launch(&mut sim, strike, true);
    let plane = sim.state().units().get(plane).unwrap();
    assert_eq!(i32::from(plane.hp), 100 - first - second);
    assert!(plane.hp < 50 && plane.movement.is_zero());
    assert_eq!(plane.attacks_remaining, 0);
    assert_eq!(plane.xp, 4);
    let fighter = sim.state().units().get(fighter).unwrap();
    assert_eq!(i32::from(fighter.hp), 100 - counter);
    assert_eq!(fighter.xp, 4);
    assert_eq!(sim.state().rng().gameplay, rng);
    assert!(!sim.state().has_fallout());
    assert!(!sim.state().is_at_war(A, B));
    assert!(sim.validate(A, &Command::Launch(strike)).is_err());
}

#[test]
fn submarine_ignores_patrol_and_loses_only_payload_to_air_defense() {
    for defended in [false, true] {
        let (mut sim, (strike, sub, patrol)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            arm(w);
            let enemy = found(w, B, 14);
            w.set_met(A, B);
            w.set_terrain(plot(4), Terrain::Coast, false);
            let sub = spawn(w, A, kind("nuclear_submarine"), 4);
            w.set_unit_hp(sub, 50);
            let patrol = spawn(w, B, kind("jet_fighter"), 14);
            w.base_aircraft(patrol, Base::Center(enemy));
            w.patrol(patrol, Some(plot(10)));
            if defended {
                spawn(w, B, kind("mobile_sam"), 11);
            }
            (
                Strike {
                    device: Device::Nuclear,
                    launcher: Launcher::Unit(sub),
                    target: plot(10),
                },
                sub,
                patrol,
            )
        });
        let preview = forecast(sim.state(), A, strike).unwrap();
        assert_eq!(preview.intercepted, defended);
        assert_eq!(preview.damage > 0, defended);
        assert!(!preview.launcher_destroyed);
        launch(&mut sim, strike, defended);
        let unit = sim.state().units().get(sub).unwrap();
        assert_eq!(unit.hp, 50);
        assert!(unit.movement.is_zero());
        assert_eq!(sim.state().units().get(patrol).is_some(), defended);
        assert_eq!(sim.state().has_fallout(), !defended);
    }
}

#[test]
fn launch_health_range_and_diplomatic_perimeter_are_checked_before_spending() {
    let rules = stock_rules();
    for advanced in [false, true] {
        let (mut sim, strike) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 3);
            found(w, B, 20);
            arm(w);
            w.set_gold(A, 200_000);
            w.set_strategic_stock(A, c6_core::ResourceKind::Aluminum, 40);
            w.set_met(A, B);
            w.add_deal(Deal {
                from: A,
                to: B,
                terms: Terms {
                    friendship: true,
                    ..Default::default()
                },
                expires: 21,
                active: true,
            });
            let plane = spawn(w, A, UnitKind::Bomber, 3);
            w.base_aircraft(plane, Base::Center(home));
            w.set_unit_hp(plane, 1);
            w.set_unit_attacks_remaining(plane, 0);
            w.set_unit_movement(plane, MovementPoints::ZERO);
            if advanced {
                w.grant_unit_promotion(
                    plane,
                    rules
                        .promotions
                        .iter()
                        .position(|p| p.key == "superfortress")
                        .unwrap(),
                );
            };
            spawn(w, B, UnitKind::Warrior, 11);
            Strike {
                device: Device::Thermonuclear,
                launcher: Launcher::Unit(plane),
                target: plot(10),
            }
        });
        let Launcher::Unit(plane) = strike.launcher else {
            unreachable!()
        };
        let mut expected = sim.snapshot();
        for x in [5, 9, 11, 13, 14] {
            assert!(
                !sim.submit_operation(
                    A,
                    Command::Launch(Strike {
                        target: plot(x),
                        ..strike
                    })
                )
                .unwrap()
            );
            // With no moves left, each request replaces the previous
            // target. No war begins and no device is spent.
            expected
                .world_mut(&mut SimRuntime::setup())
                .set_unit_orders(
                    plane,
                    UnitOrders::pending(c6_sim::state::UnitOperation::Strike {
                        device: strike.device,
                        plot: plot(x),
                    }),
                );
            assert_eq!(sim.state(), &expected);
        }
        assert_eq!(sim.validate(A, &Command::Launch(strike)).is_ok(), advanced);
        if advanced {
            sim.execute(A, Command::Launch(strike)).unwrap();

            assert_eq!(sim.state().fallout(plot(11)), 0);
            assert_eq!(
                sim.state().players().get(A).unwrap().arsenal.weapons,
                [2, 1]
            );
            sim.execute(A, Command::ForceEndTurn).unwrap();
            sim.execute(B, Command::ForceEndTurn).unwrap();

            assert!(!sim.state().is_at_war(A, B));
            assert_eq!(sim.state().fallout(plot(11)), 20);
        }
    }
}

#[test]
fn hidden_protected_occupant_vetoes_the_target_picker_and_launch() {
    let (mut sim, strike) = scenario(&[PlayerKind::Major; 2], |w| {
        let strike = silo(w);
        found(w, B, 18);
        w.set_met(A, B);
        w.add_deal(Deal {
            from: A,
            to: B,
            terms: Terms {
                friendship: true,
                ..Default::default()
            },
            expires: 30,
            active: true,
        });
        spawn(w, B, UnitKind::Warrior, 11);
        strike
    });
    let before = sim.snapshot();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!view.is_visible(plot(11)));
    let targets: Vec<_> =
        c6_sim::combat::weapons::projected_targets(sim.state(), A, strike.launcher, strike.device)
            .collect();
    assert!(!targets.contains(&strike.target));
    assert!(!targets.contains(&plot(5)));
    assert!(c6_sim::combat::weapons::project(sim.state(), A, strike).is_none());
    assert!(sim.execute(A, Command::Launch(strike)).is_err());
    assert_eq!(sim.state(), &before);
}
