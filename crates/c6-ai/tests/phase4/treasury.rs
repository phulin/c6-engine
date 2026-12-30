use super::*;

#[test]
fn deficits_apply_amenity_loss_and_disband_unpromoted_paid_units_first() {
    let (sim, (city, free, veteran, rookie)) = scenario(&[PlayerKind::Major; 2], |w| {
        let ids = stock_rules().1;
        let city = found(w, A, 3);
        found(w, B, 16);
        let free = spawn(w, A, ids.warrior, 4);
        let veteran = spawn(w, A, ids.knight, 5);
        w.edit_unit(veteran, |u| {
            u.promotions.insert(0);
        });
        let rookie = spawn(w, A, ids.swordsman, 6);
        (city, free, veteran, rookie)
    });
    let rules = sim.rules();
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let base = economy::city_net_amenities(rules, w.state(), city);
    let mut events = vec![];
    for (net, loss) in [(-900, 1), (-901, 2), (100, 0)] {
        economy::treasury::settle(rules, &mut w, A, net, 0, &mut events);
        assert_eq!(
            economy::city_net_amenities(rules, w.state(), city),
            base - loss
        );
        assert!(w.state().units().get(free).is_some() && w.state().units().get(veteran).is_some());
        assert_eq!(w.state().units().get(rookie).is_none(), net != -900);
    }
    assert_eq!(s.players().get(A).unwrap().gold, 100);
    let mut runtime = SimRuntime::rebuild(sim.state());
    runtime.sync_spatial(rules, &s, &mut log);
    runtime.verify_matches_rebuild(&s).unwrap();
}
