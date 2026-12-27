use super::*;
use c6_sim::CombatOrder;
use c6_sim::combat::strikes::Site;
use c6_state::ProductionItem;

#[test]
fn city_and_encampment_have_independent_origins_and_cooldowns() {
    let (r, ids) = stock_rules();
    let (mut sim, (city, district, near, far)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        found(w, B, 18);
        let rt = SimRuntime::rebuild(w.state());
        economy::complete_item(r, w, &rt, city, ProductionItem::Building(ids.ancient_walls));
        economy::complete_item(
            r,
            w,
            &rt,
            city,
            ProductionItem::District {
                kind: ids.encampment,
                plot: plot(3),
            },
        );
        w.set_war(A, B, true);
        let district = w.state().board().district(plot(3)).unwrap();
        spawn(w, A, ids.scout, 6);
        let near = spawn(w, B, ids.warrior, 4);
        let far = spawn(w, B, ids.warrior, 5);
        (city, district, near, far)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.legal_city_strikes(city), [near]);
    assert!(v.forecast_strike(Site::City(city), far).is_none());
    assert!(v.forecast_strike(Site::District(district), far).is_some());
    let shot = Command::Combat(CombatOrder::DistrictStrike {
        district,
        target: far,
    });
    sim.execute(A, shot.clone()).unwrap();
    assert!(sim.state().units().get(far).unwrap().hp < 100);
    let mut state = sim.snapshot();
    assert!(sim.execute(A, shot.clone()).is_err());
    assert_eq!(sim.state(), &state);
    sim.execute(
        A,
        Command::Combat(CombatOrder::CityStrike { city, target: near }),
    )
    .unwrap();
    let mut log = DeltaLog::new();
    let mut world = state.world_mut(&mut log);
    world.set_turn(2);
    assert!(
        Simulator::from_snapshot(world.state().clone())
            .validate(A, &shot)
            .is_err()
    );
    economy::settle_city_activation(r, &mut world, sim.runtime(), city);
    assert!(
        Simulator::from_snapshot(world.state().clone())
            .validate(A, &shot)
            .is_ok()
    );
    world.edit_district(district, |d| d.pillaged = true);
    assert!(Simulator::from_snapshot(state).validate(A, &shot).is_err());
}
