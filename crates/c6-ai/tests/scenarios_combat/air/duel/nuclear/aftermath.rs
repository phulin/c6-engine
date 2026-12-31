use super::*;
use c6_core::UnitKind;

#[test]
fn war_history_counts_all_existing_opponents_before_the_blast_starts_new_wars() {
    let (mut game, [strike, second]) = duel(|w, _, qin| {
        w.end_war(A, B, false);
        w.set_war(A, C, true);
        let target = Base::Center(qin).plot(w.state()).unwrap();
        let from = strip_site(w.state(), target, 5, 8);
        let bomber = spawn_at(w, A, UnitKind::Bomber, from);
        arm(w, target);
        let second = spawn_at(w, A, UnitKind::Bomber, from);
        [bomber, second].map(|unit| Strike {
            launcher: Launcher::Unit(unit),
            device: Device::Nuclear,
            target,
        })
    });
    assert!(
        c6_sim::combat::weapons::projected_targets(
            game.state(),
            view(&game).actor(),
            strike.launcher,
            strike.device
        )
        .any(|p| p == strike.target)
    );
    assert!(c6_sim::combat::weapons::project(game.state(), view(&game).actor(), strike).is_none());
    let mut replay = checkpoint(&game);
    for n in 1..=2 {
        for sim in [&mut game, &mut replay] {
            launch(sim, if n == 1 { strike } else { second }, false);
            let state = sim.state();
            assert_eq!(state.diplomacy().war_cause(A, B), Some(WarCause::Surprise));
            assert_eq!(view(sim).player().arsenal.city_hits, n);
            assert_eq!(state.diplomacy().get(C, A).wartime_detonations, n);
            assert_eq!(state.diplomacy().get(B, A).wartime_detonations, n - 1);
            assert_eq!(state.diplomacy().get(A, B).wartime_detonations, 0);
        }
        assert_eq!(game.state(), replay.state());
        replay = checkpoint(&game);
    }
    assert!(
        c6_sim::combat::weapons::projected_targets(
            game.state(),
            view(&game).actor(),
            strike.launcher,
            strike.device
        )
        .next()
        .is_none()
    );
    assert!(!game.submit_operation(A, Command::Launch(strike)).unwrap());
    let Launcher::Unit(unit) = strike.launcher else {
        unreachable!()
    };
    let mut expected = replay.snapshot();
    expected
        .world_mut(&mut SimRuntime::setup())
        .set_unit_orders(
            unit,
            UnitOrders::pending(c6_sim::state::UnitOperation::Strike {
                device: strike.device,
                plot: strike.target,
            }),
        );
    assert_eq!(game.state(), &expected);
}

#[test]
fn projection_accounts_for_patrol_lost_with_own_carrier_beyond_the_affected_tiles() {
    let (mut sim, (strike, ship, flight, patrol)) = duel(|w, rome, _| {
        let (target, _, _) = fleet::offshore(w.state(), rome);
        let from = strip_site(w.state(), target, 4, 9);
        let patrol = w
            .state()
            .board()
            .geometry()
            .in_radius(target, 3)
            .find(|&(p, d)| d >= 2 && w.state().board().owner(p).is_none())
            .unwrap()
            .0;
        let ship = spawn_at(w, A, UnitKind::AircraftCarrier, target);
        let flight = plane(w, A, UnitKind::Fighter, Base::Carrier(ship));
        w.patrol(flight, Some(patrol));
        let bomber = spawn_at(w, A, UnitKind::Bomber, from);
        arm(w, target);
        (
            Strike {
                launcher: Launcher::Unit(bomber),
                device: Device::Nuclear,
                target,
            },
            ship,
            flight,
            patrol,
        )
    });
    let mut replay = checkpoint(&sim);
    let preview =
        c6_sim::combat::weapons::project(sim.state(), view(&sim).actor(), strike).unwrap();
    assert_eq!(preview.losses, [ship, flight]);
    assert!(!preview.delivery.intercepted);
    assert_eq!(sim.state(), replay.state());
    for game in [&mut sim, &mut replay] {
        launch(game, strike, false);
        assert_eq!(game.state().fallout(patrol), 0);
        assert_eq!(view(game).player().arsenal.city_hits, 0);
        for &id in &preview.losses {
            assert!(game.state().units().get(id).is_none());
        }
        assert!(game.state().units_at(patrol).all(|id| id != flight));
    }
    assert_eq!(sim.state(), replay.state());
}

#[test]
fn intercepted_delivery_excludes_collateral_and_does_not_advance_history() {
    let (mut sim, (strike, patrol, guard)) = duel(|w, _, qin| {
        let target = Base::Center(qin).plot(w.state()).unwrap();
        let from = strip_site(w.state(), target, 4, 8);
        let bomber = spawn_at(w, A, UnitKind::Bomber, from);
        w.set_unit_hp(bomber, 50);
        let patrol = plane(w, B, UnitKind::Fighter, Base::Center(qin));
        w.patrol(patrol, Some(target));
        let guard = spawn_at(w, A, UnitKind::Scout, target);
        arm(w, target);
        (
            Strike {
                launcher: Launcher::Unit(bomber),
                device: Device::Nuclear,
                target,
            },
            patrol,
            guard,
        )
    });
    let mut replay = checkpoint(&sim);
    let preview =
        c6_sim::combat::weapons::project(sim.state(), view(&sim).actor(), strike).unwrap();
    assert_eq!(preview.defense.interceptor, Some(patrol));
    assert!(preview.interceptor_damage > 0);
    assert!(preview.delivery.intercepted);
    assert!(!preview.losses.contains(&guard));
    for game in [&mut sim, &mut replay] {
        launch(game, strike, true);
        assert_eq!(game.state().diplomacy().get(B, A).wartime_detonations, 0);
        assert_eq!(view(game).player().arsenal.city_hits, 0);
        assert!(!game.state().has_fallout());
    }
    assert_eq!(sim.state(), replay.state());
}

#[test]
fn surviving_escort_detaches_and_cleanup_removes_the_projected_end_turn_damage() {
    let r = stock_rules();
    let (mut sim, (strike, robot, worker)) = duel(|w, rome, _| {
        let origin = Base::Center(rome).plot(w.state()).unwrap();
        let target = strip_site(w.state(), origin, 4, 8);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Center(rome));
        let kind = r
            .units
            .iter()
            .find(|d| d.blast_resistance == 50 && d.fallout_resistance == 100)
            .unwrap()
            .kind;
        let robot = spawn_at(w, A, kind, target);
        let worker = spawn_at(w, A, UnitKind::Builder, target);
        w.link_escort(robot, worker);
        arm(w, target);
        (
            Strike {
                launcher: Launcher::Unit(bomber),
                device: Device::Nuclear,
                target,
            },
            robot,
            worker,
        )
    });
    assert_eq!(
        c6_sim::combat::weapons::project(sim.state(), view(&sim).actor(), strike)
            .unwrap()
            .losses,
        [worker]
    );
    launch(&mut sim, strike, false);
    let survivor = view(&sim).own_unit(robot).unwrap();
    assert_eq!(survivor.hp, 50);
    assert!(survivor.escort.is_none());

    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let cleaner = spawn_at(&mut w, A, UnitKind::Builder, strike.target);
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    let mut replay = checkpoint(&sim);
    let action = c6_sim::BuilderAction::CleanFallout;
    let clean = Command::Unit(c6_sim::UnitOrder::BuilderAction {
        builder: cleaner,
        action,
    });
    for game in [&mut sim, &mut replay] {
        assert!(view(game).builder_action_yields(cleaner, action).is_some());
        game.execute(A, clean.clone()).unwrap();
        assert!(view(game).builder_action_yields(cleaner, action).is_none());
        assert!(!game.submit_operation(A, clean.clone()).unwrap());
    }
    assert_eq!(sim.state(), replay.state());
}
