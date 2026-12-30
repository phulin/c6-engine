use super::*;
use c6_core::UnitKind;
use c6_rules::{CityState, CityState::*, CityStateCategory};
use c6_sim::MovementOrder;
use c6_sim::{CityStatePool, CityStateSelection, CityStateSelectionError as Error, MatchConfig};

fn setup(count: u8, selection: CityStateSelection<'_>) -> Result<GameState, Error> {
    c6_sim::world::generate(
        MatchConfig {
            seed: 77,
            map_seed: 123,
            city_states: count,
            ..Default::default()
        },
        c6_sim::StockSetup {
            minors: selection,
            ..Default::default()
        },
    )
    .map_err(|e| match e {
        c6_sim::TeamMatchError::CityStates(e) => e,
        _ => unreachable!(),
    })
}

fn check_research_after_shuffle(s: &GameState, count: usize, shuffles: usize) -> u32 {
    let r = stock_rules();
    let mut control = GameState::new(
        77,
        123,
        150,
        Board::new(8, 6, false, Terrain::Grassland),
        r.wonders.len(),
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = control.world_mut(&mut context);
    for _ in 0..shuffles {
        for i in (1..=count).rev() {
            w.gameplay_rng().below(i as u32);
        }
    }
    let seed = w.gameplay_rng().seed();
    c6_sim::progression::research::initialize(&mut w);
    w.initialize_first_impressions(2 + seats(s).len());
    assert_eq!(control.research(), s.research());
    assert_eq!(control.rng().gameplay, s.rng().gameplay);
    seed
}

fn seats(s: &GameState) -> Vec<CityState> {
    s.players()
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::CityState)
        .map(|(_, p)| {
            let identity = p.city_state.unwrap();
            assert_eq!(p.name, identity.name());
            identity
        })
        .collect()
}

#[test]
fn expansion_and_dlc_pools_use_civilization_order_and_consume_every_shuffle_draw() {
    for (pool, n, seed, expected) in [
        (
            CityStatePool::EXPANSIONS,
            30,
            387832273,
            [Cahokia, Kandy, LaVenta, Geneva, NanMadol, Brussels],
        ),
        (
            CityStatePool {
                vikings: false,
                ..Default::default()
            },
            42,
            1013804921,
            [Lahore, Kabul, Vilnius, BuenosAires, Kandy, LaVenta],
        ),
        (
            CityStatePool::default(),
            48,
            1017170669,
            [MexicoCity, Bologna, Mitla, Venice, Brussels, Mogadishu],
        ),
    ] {
        let cities = pool.identities().collect::<Vec<_>>();
        assert_eq!(cities.len(), n);
        for &category in &CityStateCategory::ALL {
            assert_eq!(
                cities.iter().filter(|c| c.category() == category).count(),
                n / 6
            );
        }
        let s = setup(
            6,
            CityStateSelection {
                pool,
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(seats(&s), expected);
        assert_eq!(check_research_after_shuffle(&s, n, 2), seed);
        let all = setup(
            48,
            CityStateSelection {
                pool,
                ..Default::default()
            },
        )
        .unwrap();
        let active = seats(&all);
        assert_eq!(active.len(), n);
        assert!(cities.iter().all(|city| active.contains(city)));
        assert_eq!(&active[..6], &expected);
    }
}

#[test]
fn fixed_seats_preserve_starts_and_exclusions_only_affect_random_seats() {
    let random = setup(3, Default::default()).unwrap();
    let selection = CityStateSelection {
        seats: &[Some(Akkad), None, Some(Kabul)],
        excluded: &[Wolin, Akkad],
        ..Default::default()
    };
    let explicit = setup(3, selection).unwrap();
    assert_eq!(explicit, setup(3, selection).unwrap());
    let picked = seats(&explicit);
    assert_eq!(picked[0], Akkad);
    assert_eq!(picked[2], Kabul);
    assert!(![Akkad, Kabul, Wolin].contains(&picked[1]));
    check_research_after_shuffle(&explicit, 45, 1);
    assert_eq!(explicit.rng().map, random.rng().map);
    assert_eq!(explicit.rng().policy, random.rng().policy);
    for (id, p) in explicit.players().iter() {
        assert_eq!(p.start_plot, random.players().get(id).unwrap().start_plot);
        if p.kind == PlayerKind::CityState {
            let start = p.start_plot.unwrap();
            assert_eq!(p.units.len(), 3);
            let settler = explicit.units().get(p.units[0]).unwrap();
            assert_eq!((settler.kind, settler.plot), (UnitKind::Settler, start));
            for &id in &p.units[1..] {
                let warrior = explicit.units().get(id).unwrap();
                assert_eq!(warrior.kind, UnitKind::Warrior);
                assert_eq!(explicit.board().geometry().distance(warrior.plot, start), 1);
            }
            assert_ne!(
                explicit.units().get(p.units[1]).unwrap().plot,
                explicit.units().get(p.units[2]).unwrap().plot
            );
        } else {
            assert_eq!(p.city_state, None);
        }
    }
}

#[test]
fn validation_handles_empty_exhausted_duplicate_and_unavailable_seats() {
    let none = setup(0, Default::default()).unwrap();
    assert!(seats(&none).is_empty());
    check_research_after_shuffle(&none, 48, 1);
    let fixed = CityStateSelection {
        seats: &[None, Some(Kabul)],
        excluded: &CityState::ALL,
        ..Default::default()
    };
    let s = setup(3, fixed).unwrap();
    check_research_after_shuffle(&s, 0, 1);
    assert_eq!(seats(&s), [Kabul]);
    assert_eq!(setup(1, fixed), Err(Error::TooManySeats));
    assert_eq!(
        setup(
            2,
            CityStateSelection {
                seats: &[Some(Kabul), Some(Kabul)],
                ..Default::default()
            }
        ),
        Err(Error::Duplicate(Kabul))
    );
    assert_eq!(
        setup(
            1,
            CityStateSelection {
                seats: &[Some(Wolin)],
                pool: CityStatePool::EXPANSIONS,
                ..Default::default()
            }
        ),
        Err(Error::Unavailable(Wolin))
    );
}

#[test]
fn identity_is_revealed_at_contact_and_survives_reload() {
    let config = MatchConfig {
        city_states: 1,
        ..Default::default()
    };
    let sim = Simulator::new_stock_with_setup(
        config,
        c6_sim::StockSetup {
            minors: CityStateSelection {
                seats: &[Some(Wolin)],
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    let mut state = sim.snapshot();
    let minor = state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .city_state(minor),
        None
    );
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_met(A, minor);
    let resumed = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    let view = PlayerView::from_simulator(&resumed, A).unwrap();
    assert_eq!(view.city_state(minor), Some(Wolin));
    assert_eq!(view.city_state(B), None);
}

#[test]
fn first_contact_move_reveals_remote_capital_and_private_quest_with_navigation_parity() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 14);
            found(w, C, 21);
            spawn(w, C, UnitKind::Warrior, 9);
            spawn(w, A, UnitKind::Warrior, 6)
        },
    );
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!view.has_met(C));
    assert_eq!(view.city_state_quest(C), None);
    assert!(!view.is_discovered(plot(21)));
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(7) }),
    )
    .unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let quest = view.city_state_quest(C).unwrap();
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .city_state_quest(C),
        None
    );
    for p in sim.state().board().geometry().neighborhood(plot(21), 1) {
        assert!(view.is_discovered(p));
        assert!(!view.is_visible(p));
    }
    assert!(!view.is_discovered(plot(19)));
    assert_eq!(sim.state().effective_envoys(A, C), 1);
    sim.runtime().verify_navigation(r, sim.state()).unwrap();
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
    let resumed = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    );
    let cold = PlayerView::from_simulator(&resumed, A).unwrap();
    assert_eq!(cold.city_state_quest(C), Some(quest));
    assert_eq!(cold.legal_step_moves(unit), view.legal_step_moves(unit));
}
