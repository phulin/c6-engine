use super::*;
use c6_core::UnitKind;
use c6_sim::CombatOrder;
use c6_sim::combat::strikes::Site as StrikeSite;
use c6_sim::combat::strikes::Site;
use c6_sim::state::ProductionItem;

#[test]
fn city_and_encampment_have_independent_origins_and_cooldowns() {
    let (mut sim, (city, district, near, far)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        economy::complete_item(
            w,
            city,
            ProductionItem::Building(c6_core::BuildingKind::AncientWalls),
        );
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: c6_core::DistrictKind::Encampment,
                plot: plot(3),
            },
        );
        w.set_war(A, B, true);
        let district = w.state().board().district(plot(3)).unwrap();
        spawn(w, A, UnitKind::Scout, 6);
        let near = spawn(w, B, UnitKind::Warrior, 4);
        let far = spawn(w, B, UnitKind::Warrior, 5);
        (city, district, near, far)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        v.iter_site_strikes(StrikeSite::City(city))
            .collect::<Vec<_>>(),
        [near]
    );
    assert!(v.forecast_strike(Site::City(city), far).is_none());
    assert!(v.forecast_strike(Site::District(district), far).is_some());
    let shot = Command::Combat(CombatOrder::Strike(StrikeSite::District(district), far));
    sim.execute(A, shot.clone()).unwrap();
    assert!(sim.state().units().get(far).unwrap().hp < 100);
    let mut state = sim.snapshot();
    assert!(sim.execute(A, shot.clone()).is_err());
    assert_eq!(sim.state(), &state);
    sim.execute(
        A,
        Command::Combat(CombatOrder::Strike(StrikeSite::City(city), near)),
    )
    .unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut world = state.world_mut(&mut context);
    world.set_turn(2);
    assert!(
        Simulator::from_snapshot(world.state().clone())
            .validate(A, &shot)
            .is_err()
    );
    economy::settle_city_activation(&mut world, city);
    assert!(
        Simulator::from_snapshot(world.state().clone())
            .validate(A, &shot)
            .is_ok()
    );
    world.edit_district(district, |d| d.pillaged = true);
    assert!(Simulator::from_snapshot(state).validate(A, &shot).is_err());
}
