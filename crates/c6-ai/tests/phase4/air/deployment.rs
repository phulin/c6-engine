use super::*;
use c6_core::UnitKind;

#[test]
fn fighters_rebase_from_the_active_hex_using_twice_their_movement() {
    for (patrol, destination, valid) in [
        (None, 17, true),
        (None, 18, false),
        (Some(7), 23, true),
        (Some(6), 23, false),
    ] {
        let (mut sim, (plane, base)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 1);
            let plane = train(w, home, UnitKind::Fighter);
            if let Some(x) = patrol {
                w.patrol(plane, Some(plot(x)));
            }
            found(w, B, 12);
            (plane, Base::Center(found(w, A, destination)))
        });
        let order = Order::Rebase { unit: plane, base };
        assert_eq!(
            c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), A, order).is_some(),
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
    let (mut sim, (plane, home)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        found(w, B, 15);
        let plane = train(w, home, UnitKind::Fighter);
        spawn(w, A, UnitKind::Scout, 6);
        spawn(w, B, UnitKind::Trader, 5);
        spawn(w, B, UnitKind::Missionary, 6);
        spawn(w, B, UnitKind::Builder, 7);
        (plane, home)
    });
    let patrol = |x| Order::Patrol {
        unit: plane,
        plot: plot(x),
    };
    assert!(c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), A, patrol(5)).is_some());
    assert!(c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), A, patrol(6)).is_some());
    assert!(!c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), A, patrol(7)).is_some());
    let return_home = Order::Rebase {
        unit: plane,
        base: Base::Center(home),
    };
    assert!(
        !c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), A, return_home).is_some()
    );
    sim.execute(A, Command::Air(patrol(5))).unwrap();
    let mut s = sim.snapshot();
    {
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .reset_unit_movement(plane);
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_acted(plane, false);
    };
    let mut sim = Simulator::from_snapshot(s);
    assert!(
        c6_sim::combat::air::forecast_order(
            sim.rules(),
            sim.state(),
            A,
            Order::Return { unit: plane }
        )
        .is_some()
    );
    sim.execute(A, Command::Air(return_home)).unwrap();
    assert_eq!(sim.state().flight(plane).unwrap().patrol, None);
}

#[test]
fn war_occupation_of_an_aerodrome_prevents_rebasing() {
    let r = stock_rules();
    for (kind, open) in [(UnitKind::Warrior, false), (UnitKind::Builder, true)] {
        let (mut sim, (plane, base)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 2);
            let city = found(w, A, 10);
            found(w, B, 18);
            let plane = train(w, home, UnitKind::Fighter);
            let kind_of_site = r
                .districts
                .iter()
                .find(|d| d.role == c6_rules::DistrictRole::Aerodrome)
                .unwrap()
                .kind;
            economy::complete_item(
                w,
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
            c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), A, order).is_some(),
            open
        );
        assert_eq!(sim.execute(A, Command::Air(order)).is_ok(), open);
    }
}
