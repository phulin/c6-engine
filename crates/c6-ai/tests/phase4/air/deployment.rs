use super::*;

#[test]
fn fighters_rebase_from_the_active_hex_using_twice_their_movement() {
    let (_, ids) = stock_rules();
    for (patrol, destination, valid) in [
        (None, 17, true),
        (None, 18, false),
        (Some(7), 23, true),
        (Some(6), 23, false),
    ] {
        let (mut sim, (plane, base)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 1);
            let plane = train(w, home, ids.fighter);
            if let Some(x) = patrol {
                w.patrol(plane, Some(plot(x)));
            }
            found(w, B, 12);
            (plane, Base::Center(found(w, A, destination)))
        });
        let order = Order::Rebase { unit: plane, base };
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_order_aircraft(order),
            valid
        );
        assert_eq!(sim.execute(A, Command::Air(order)).is_ok(), valid);
        if valid {
            let f = sim.state().flight(plane).unwrap();
            assert_eq!((f.base, f.patrol), (base, None));
            let u = sim.state().units().get(plane).unwrap();
            assert!(u.movement.is_zero());
            assert_eq!(u.plot, plot(destination));
        }
    }
}

#[test]
fn patrol_can_return_to_its_own_reserved_slot_and_ignores_other_layers() {
    let (_, ids) = stock_rules();
    let (mut sim, (plane, home)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 15);
        let plane = train(w, home, ids.fighter);
        spawn(w, A, ids.scout, 6);
        spawn(w, B, ids.trader, 5);
        spawn(w, B, ids.missionary, 6);
        spawn(w, B, ids.builder, 7);
        (plane, home)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    let patrol = |x| Order::Patrol {
        unit: plane,
        plot: plot(x),
    };
    assert!(v.can_order_aircraft(patrol(5)));
    assert!(v.can_order_aircraft(patrol(6)));
    assert!(!v.can_order_aircraft(patrol(7)));
    let return_home = Order::Rebase {
        unit: plane,
        base: Base::Center(home),
    };
    assert!(!v.can_order_aircraft(return_home));
    sim.execute(A, Command::Air(patrol(5))).unwrap();
    let mut s = sim.snapshot();
    s.world_mut(&mut DeltaLog::new()).edit_unit(plane, |u| {
        u.movement = u.movement_start;
        u.acted_this_turn = false;
    });
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_order_aircraft(Order::Return { unit: plane })
    );
    sim.execute(A, Command::Air(return_home)).unwrap();
    assert_eq!(sim.state().flight(plane).unwrap().patrol, None);
}

#[test]
fn war_occupation_of_an_aerodrome_prevents_rebasing() {
    let (r, ids) = stock_rules();
    for (kind, open) in [(ids.warrior, false), (ids.builder, true)] {
        let (mut sim, (plane, base)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let city = found(w, A, 10);
            found(w, B, 18);
            let plane = train(w, home, ids.fighter);
            let rt = SimRuntime::rebuild(w.state());
            let kind_of_site = r
                .districts
                .iter()
                .find(|d| d.role == c6_rules::DistrictRole::Aerodrome)
                .unwrap()
                .kind;
            economy::complete_item(
                r,
                w,
                &rt,
                city,
                ProductionItem::District {
                    kind: kind_of_site,
                    plot: plot(9),
                },
            );
            spawn(w, B, kind, 9);
            w.set_war(A, B, true);
            (
                plane,
                Base::Aerodrome(w.state().board().district(plot(9)).unwrap()),
            )
        });
        let order = Order::Rebase { unit: plane, base };
        assert_eq!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .can_order_aircraft(order),
            open
        );
        assert_eq!(sim.execute(A, Command::Air(order)).is_ok(), open);
    }
}
