use super::*;
use c6_core::UnitKind;
use c6_rules::{CityState, CityState::*, CityStateCategory, Content};
use c6_sim::MovementOrder;
use c6_sim::{CityStateSelection, CityStateSelectionError as Error, MatchConfig};

fn setup(
    content: Content,
    count: u8,
    selection: CityStateSelection<'_>,
) -> Result<GameState, Error> {
    c6_sim::world::generate(c6_sim::MatchConfig {
        game: c6_sim::GameSettings {
            content,
            seed: 77,
            map_seed: 123,
            ..Default::default()
        },
        roster: c6_sim::Roster {
            city_states: count,
            minors: selection,
            ..Default::default()
        },
        ..Default::default()
    })
    .map_err(|e| match e {
        c6_sim::TeamMatchError::CityStates(e) => e,
        _ => unreachable!(),
    })
}

fn check_research_after_shuffle(s: &GameState, count: usize, shuffles: usize) -> u32 {
    let mut control = GameState::new(
        Board::new(8, 6, false, Terrain::Grassland),
        c6_sim::GameSettings {
            seed: 77,
            map_seed: 123,
            turn_limit: 150,
            content: s.rules().content,
            ..Default::default()
        },
    );
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = control.world_mut(&mut context);
    for _ in 0..shuffles {
        for i in (1..=count).rev() {
            w.draw_gameplay(i as u32);
        }
    }
    let seed = w.state().rng().gameplay.seed();
    c6_sim::progression::research::initialize(&mut w);
    w.initialize_first_impressions(2 + seats(s).len());
    // Each successful geographic naming during initial sight consumes one
    // gameplay draw after first impressions, even for leaderless majors.
    let hazards = &s.climate().disasters;
    let names = hazards.rivers.iter().filter(|r| r.name.is_named()).count()
        + hazards
            .volcanoes
            .iter()
            .filter(|v| v.name.is_named())
            .count()
        + s.board()
            .territories()
            .iter()
            .filter(|t| t.name.is_some())
            .count();
    for _ in 0..names {
        w.advance_gameplay();
    }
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
            Content::NO_EXTRA_PACKS,
            30,
            387832273,
            [Cahokia, Kandy, LaVenta, Geneva, NanMadol, Brussels],
        ),
        (
            Content {
                vikings: false,
                ..Content::INSTALLED
            },
            42,
            1013804921,
            [Lahore, Kabul, Vilnius, BuenosAires, Kandy, LaVenta],
        ),
        (
            Content::INSTALLED,
            48,
            1017170669,
            [MexicoCity, Bologna, Mitla, Venice, Brussels, Mogadishu],
        ),
    ] {
        let cities = pool.city_states().collect::<Vec<_>>();
        assert_eq!(cities.len(), n);
        for &category in &CityStateCategory::ALL {
            assert_eq!(
                cities.iter().filter(|c| c.category() == category).count(),
                n / 6
            );
        }
        let s = setup(pool, 6, Default::default()).unwrap();
        assert_eq!(seats(&s), expected);
        assert_eq!(check_research_after_shuffle(&s, n, 2), seed);
        let all = setup(pool, 48, Default::default()).unwrap();
        let active = seats(&all);
        assert_eq!(active.len(), n);
        assert!(cities.iter().all(|city| active.contains(city)));
        assert_eq!(&active[..6], &expected);
    }
}

#[test]
fn fixed_seats_preserve_starts_and_exclusions_only_affect_random_seats() {
    let random = setup(Content::INSTALLED, 3, Default::default()).unwrap();
    let selection = CityStateSelection {
        seats: &[Some(Akkad), None, Some(Kabul)],
        excluded: &[Wolin, Akkad],
        ..Default::default()
    };
    let explicit = setup(Content::INSTALLED, 3, selection).unwrap();
    assert_eq!(explicit, setup(Content::INSTALLED, 3, selection).unwrap());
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
    let none = setup(Content::INSTALLED, 0, Default::default()).unwrap();
    assert!(seats(&none).is_empty());
    check_research_after_shuffle(&none, 48, 1);
    let fixed = CityStateSelection {
        seats: &[None, Some(Kabul)],
        excluded: &CityState::ALL,
        ..Default::default()
    };
    let s = setup(Content::INSTALLED, 3, fixed).unwrap();
    check_research_after_shuffle(&s, 0, 1);
    assert_eq!(seats(&s), [Kabul]);
    assert_eq!(
        setup(Content::INSTALLED, 1, fixed),
        Err(Error::TooManySeats)
    );
    assert_eq!(
        setup(
            Content::INSTALLED,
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
            Content::NO_EXTRA_PACKS,
            1,
            CityStateSelection {
                seats: &[Some(Wolin)],
                ..Default::default()
            }
        ),
        Err(Error::Unavailable(Wolin))
    );
}

#[test]
fn identity_is_revealed_at_contact_and_survives_reload() {
    let config = MatchConfig {
        roster: c6_sim::Roster {
            city_states: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    let sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            minors: CityStateSelection {
                seats: &[Some(Wolin)],
                ..Default::default()
            },
            ..config.roster
        },
        ..config
    })
    .unwrap();
    let mut state = sim.snapshot();
    let minor = state
        .players()
        .iter()
        .find(|(_, p)| p.kind == PlayerKind::CityState)
        .unwrap()
        .0;
    assert_eq!(
        sim.state()
            .players()
            .get(minor)
            .filter(|_| minor == A || PlayerView::from_simulator(&sim, A).unwrap().has_met(minor))
            .and_then(|p| p.city_state),
        None
    );
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_met(A, minor);
    let resumed = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
    );
    let view = PlayerView::from_simulator(&resumed, A).unwrap();
    assert_eq!(
        resumed
            .state()
            .players()
            .get(minor)
            .filter(|_| minor == A || view.has_met(minor))
            .and_then(|p| p.city_state),
        Some(Wolin)
    );
    assert_eq!(
        resumed
            .state()
            .players()
            .get(B)
            .filter(|_| B == A || view.has_met(B))
            .and_then(|p| p.city_state),
        None
    );
}

#[test]
fn first_contact_move_reveals_remote_capital_and_private_quest_with_navigation_parity() {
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
    assert_eq!(
        view.has_met(C).then(|| sim.state().quest(A, C)).flatten(),
        None
    );
    assert!(!view.is_discovered(plot(21)));
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(7) }),
    )
    .unwrap();
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let quest = view
        .has_met(C)
        .then(|| sim.state().quest(A, C))
        .flatten()
        .unwrap();
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .has_met(C)
            .then(|| sim.state().quest(B, C))
            .flatten(),
        None
    );
    for p in sim.state().board().geometry().neighborhood(plot(21), 1) {
        assert!(view.is_discovered(p));
        assert!(!view.is_visible(p));
    }
    assert!(!view.is_discovered(plot(19)));
    assert_eq!(sim.state().effective_envoys(A, C), 1);
    let resumed = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    );
    let cold = PlayerView::from_simulator(&resumed, A).unwrap();
    assert_eq!(
        cold.has_met(C)
            .then(|| resumed.state().quest(A, C))
            .flatten(),
        Some(quest)
    );
    assert_eq!(
        cold.iter_legal_step_moves(unit).collect::<Vec<_>>(),
        view.iter_legal_step_moves(unit).collect::<Vec<_>>()
    );
}
