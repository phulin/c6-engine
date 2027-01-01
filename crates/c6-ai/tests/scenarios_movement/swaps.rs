use super::*;

#[test]
fn swap_is_atomic_and_charges_each_directed_cost() {
    let (mut sim, (first, second)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 14);
        w.set_feature(plot(4), c6_rules::Feature::Woods);
        (
            spawn(w, A, UnitKind::Warrior, 3),
            spawn(w, A, UnitKind::Warrior, 4),
        )
    });
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_swap_units(first, second)
    );
    sim.execute(
        A,
        Command::Movement(MovementOrder::SwapUnits {
            avoid_danger: false,
            unit: first,
            to: plot(4),
        }),
    )
    .unwrap();
    let units = sim.state().units();
    assert_eq!(units.get(first).unwrap().movement, MovementPoints::ZERO);
    assert_eq!(units.get(second).unwrap().movement, MovementPoints::ONE);
    assert_eq!(sim.state().units_at(plot(4)).next(), Some(first));
    let mut saved = sim.snapshot();
    assert!(
        !sim.submit_operation(
            A,
            Command::Movement(MovementOrder::SwapUnits {
                avoid_danger: false,
                unit: second,
                to: plot(4)
            })
        )
        .unwrap()
    );
    // The second unit has spent one point. Its blocked swap remains
    // pending, without reversing the first swap or paying again.
    saved.world_mut(&mut SimRuntime::setup()).set_unit_orders(
        second,
        UnitOrders::pending(c6_sim::state::UnitOperation::Swap {
            avoid_danger: false,
            to: plot(4),
        }),
    );
    assert_eq!(&saved, sim.state());
}
