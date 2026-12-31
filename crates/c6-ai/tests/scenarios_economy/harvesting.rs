use super::*;

#[test]
fn harvest_spends_one_charge_and_chop_completes_production_immediately() {
    use c6_sim::BuilderAction::*;
    use c6_sim::state::ProductionItem;
    let (mut sim, (city, chopper, farmer)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 14);
        w.grant_tech(A, TechKind::Mining);
        w.grant_tech(A, TechKind::Pottery);
        w.set_feature(plot(1), c6_rules::Feature::Woods);
        w.set_resource(plot(3), ResourceKind::Wheat);
        (
            city,
            spawn(w, A, UnitKind::Builder, 1),
            spawn(w, A, UnitKind::Builder, 3),
        )
    });
    let item = ProductionItem::Unit(UnitKind::Scout);
    sim.execute(
        A,
        Command::City(CityOrder::Produce {
            placement: c6_sim::state::QueuePlacement::Replace(0),
            city,
            item,
        }),
    )
    .unwrap();
    let command = |builder, action| Command::Unit(UnitOrder::BuilderAction { builder, action });
    let saved = sim.snapshot();
    assert!(
        !sim.submit_operation(A, command(chopper, HarvestResource))
            .unwrap()
    );
    assert_eq!(&saved, sim.state());
    let reward = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .builder_action_yields(chopper, RemoveFeature)
        .unwrap();
    sim.execute(A, command(chopper, RemoveFeature)).unwrap();
    let cost = sim.rules().unit(UnitKind::Scout).cost * 100;
    let c = sim.state().cities().get(city).unwrap();
    if reward.production >= cost {
        assert_eq!(c.production_overflow, reward.production - cost);
    } else {
        assert_eq!(c.active_order().unwrap().progress, reward.production);
    }
    assert_eq!(
        sim.state().board().feature(plot(1)),
        c6_rules::Feature::None
    );
    sim.execute(A, command(farmer, HarvestResource)).unwrap();
    assert_eq!(sim.state().cities().get(city).unwrap().population, 2);
    assert_eq!(sim.state().board().resource(plot(3)), None);
    for uid in [chopper, farmer] {
        let u = sim.state().units().get(uid).unwrap();
        assert_eq!(u.charges, sim.rules().unit(UnitKind::Builder).charges - 1);
        assert!(u.movement.is_zero());
    }
}
