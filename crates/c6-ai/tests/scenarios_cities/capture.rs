use super::*;

#[test]
fn capture_blocks_victory_and_other_orders_until_resolved_even_after_resume() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let city = found(w, B, 8);
        w.set_city_hp(city, 1);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let saved = sim.snapshot();
    assert_eq!(saved.victory(), None);
    assert_eq!(saved.cities().get(city).unwrap().loyalty, 50);
    let mut sim = Simulator::from_snapshot(
        serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap(),
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.iter_obligations().collect::<Vec<_>>(),
        sim.obligations(A)
    );
    assert_eq!(
        sim.execute(A, Command::EndTurn),
        Err(CommandError::PendingObligation(Obligation::ResolveCapture(
            city
        )))
    );
    // Even a protected capital accepts explicit Destroy directives.
    for disposition in [Choice::Raze, Choice::Liberate, Choice::LiberatePrevious] {
        let mut branch = Simulator::from_snapshot(saved.clone());
        branch
            .execute(
                A,
                Command::City(CityOrder::ResolveCapture { city, disposition }),
            )
            .unwrap();
        assert_eq!(
            branch.state().cities().get(city).map(|c| c.owner),
            (disposition != Choice::Raze).then_some(B)
        );
        assert!(branch.state().pending_capture().is_none());
    }
    assert_eq!(sim.state(), &saved);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().victory().unwrap().winner, A);
    assert!(!sim.state().players().get(B).unwrap().alive);
}

#[test]
fn raze_and_liberation_branch_from_one_capture() {
    let (mut sim, (city, unit)) = scenario(&[PlayerKind::Major; 3], |w| {
        found(w, A, 2);
        found(w, B, 14);
        let city = found(w, C, 8);
        w.transfer_city(city, B);
        w.set_alive(C, false);
        w.set_city_hp(city, 1);
        w.set_city_is_original_capital(city, false);
        w.set_war(A, B, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, unit, 8);
    let mut branch = Simulator::from_snapshot(sim.snapshot());
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Liberate,
        }),
    )
    .unwrap();
    let restored = sim.state().players().get(C).unwrap();
    assert!(restored.alive);
    assert_eq!(restored.capital, city);
    assert_eq!(sim.state().cities().get(city).unwrap().loyalty, 100);
    assert_ne!(sim.state().units().get(unit).unwrap().plot, plot(8));
    let territory = sim.state().cities().get(city).unwrap().territory.clone();
    branch
        .execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Raze,
            }),
        )
        .unwrap();
    assert!(branch.state().cities().get(city).is_none());
    for p in territory {
        assert_eq!(sim.state().board().owner(p), Some(C));
        assert_eq!(branch.state().board().owner(p), None);
        assert_eq!(branch.state().board().district(p), None);
    }
}

#[test]
fn rebellions_reuse_free_player_and_skip_eliminated_actor() {
    let (mut sim, cities) = scenario(
        &[
            PlayerKind::CityState,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::FreeCities,
        ],
        |w| {
            found(w, A, 21);
            let cities = [found(w, B, 6), found(w, B, 14)];
            let big = found(w, C, 10);
            w.set_met(B, C);
            found(w, PlayerId::new(3), 2);
            w.set_city_population(big, 30);
            for city in cities {
                w.set_city_loyalty(city, 1);
            }
            cities
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(sim.state().active_player(), C);
    let free = PlayerId::new(4);
    assert_eq!(sim.state().players().slot_count(), 5);
    let p = sim.state().players().get(free).unwrap();
    assert_eq!(p.kind, PlayerKind::FreeCities);
    assert_eq!(p.capital, CityId::NONE);
    assert_eq!(p.cities, cities);
    assert!(sim.state().is_at_war(free, C));
    assert_eq!(sim.state().starting_majors(), 3);
    for id in cities {
        let city = sim.state().cities().get(id).unwrap();
        assert_eq!(city.loyalty, 100);
        assert_eq!(city.original_owner, B);
        assert!(p.visible.contains(city.plot.index()));
    }
}

#[test]
fn loyalty_thresholds_scale_non_food_and_surplus_separately() {
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, B, 14);
        found(w, A, 2)
    });
    let base = economy::city_yields(sim.state(), city);
    assert_eq!(base.food, 400);
    for (level, pct, growth) in [
        (100, 0, 200),
        (76, 0, 200),
        (75, -25, 150),
        (51, -25, 150),
        (50, -50, 50),
        (26, -50, 50),
        (25, -100, 0),
        (0, -100, 0),
    ] {
        let mut state = sim.snapshot();
        let mut log = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut log);
        w.set_city_loyalty(city, level);
        let mut expected = base.scale_percent(pct);
        expected.food = base.food;
        // The Palace and one citizen produce 256 + 76 culture ticks.
        // At 75% that leaves 249 ticks, displayed as 0.97 culture.
        let culture_ticks = 332 * (100 + pct) / 100;
        expected.culture = culture_ticks * 100 / 256;
        assert_eq!(economy::city_yields(w.state(), city), expected);
        economy::settle_city_activation(&mut w, city);
        assert_eq!(w.state().cities().get(city).unwrap().food_stored, growth);
    }
}
