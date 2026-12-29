use super::*;
use c6_core::NaturalWonderKind;

fn refresh(w: &mut WorldMut<'_>) {
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(stock_rules().0, w, &mut rt);
}

#[test]
fn simultaneous_duel_contacts_share_world_first_and_skip_minor_contacts() {
    let (_, ids) = stock_rules();
    for kind in [PlayerKind::Major, PlayerKind::CityState] {
        let (sim, ()) = scenario(&[PlayerKind::Major, kind], |w| {
            spawn(w, A, ids.scout, 2);
            spawn(w, B, ids.scout, 3);
        });
        let points = if kind == PlayerKind::Major { 5 } else { 0 };
        assert!(sim.state().diplomacy().has_met(A, B));
        assert_eq!(score(sim.state(), A), points);
        assert_eq!(score(sim.state(), B), points);
    }
}

#[test]
fn final_contact_replaces_ordinary_contact_and_counts_other_living_majors() {
    let (_, ids) = stock_rules();
    let (sim, (a, b)) = scenario(&[PlayerKind::Major; 3], |w| {
        let a = spawn(w, A, ids.scout, 2);
        let b = spawn(w, B, ids.scout, 3);
        spawn(w, C, ids.scout, 20);
        (a, b)
    });
    let mut state = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let scores = |s: &GameState| [A, B, C].map(|id| score(s, id));
    assert_eq!(scores(w.state()), [1, 1, 0]);
    w.move_unit(a, plot(19));
    refresh(&mut w);
    assert_eq!(scores(w.state()), [6, 1, 1]);
    w.move_unit(b, plot(18));
    refresh(&mut w);
    refresh(&mut w);
    assert_eq!(scores(w.state()), [6, 4, 4]);
}

#[test]
fn discoveries_track_wonder_kinds_and_continents_across_reload_and_elimination() {
    let (_, ids) = stock_rules();
    let wonder = NaturalWonderKind::new(0);
    let (sim, b) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_met(A, B);
        for x in [3, 4] {
            w.set_natural_wonder(plot(x), wonder);
        }
        w.set_continent(plot(2), 1);
        w.set_continent(plot(20), 2);
        spawn(w, A, ids.scout, 2);
        let b = spawn(w, B, ids.scout, 20);
        refresh(w);
        assert_eq!(score(w.state(), A), 3);
        assert_eq!(score(w.state(), B), 0);
        w.set_continent(plot(12), 255);
        spawn(w, A, ids.scout, 12);
        b
    });
    assert_eq!(score(sim.state(), A), 7);
    let json = serde_json::to_vec(sim.state()).unwrap();
    let mut state: GameState = serde_json::from_slice(&json).unwrap();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.player_mut(A).unwrap().set_alive(false);
    for x in [12, 2, 20, 2] {
        w.move_unit(b, plot(x));
        refresh(&mut w);
    }
    assert_eq!(score(w.state(), B), 1);
    assert!(
        w.state()
            .history()
            .contains(&(B, MomentKey::DiscoveredContinent(255)))
    );
    assert!(
        w.state()
            .history()
            .contains(&(B, MomentKey::DiscoveredWonder(wonder)))
    );
}

#[test]
fn circumnavigation_checks_visible_first_reveals_against_all_known_columns() {
    let (_, ids) = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_met(A, B);
        for (id, points) in [(A, 5), (B, 3)] {
            w.update_player_sight(id, |p, _, _| {
                for x in 0..23 {
                    p.discovered.insert(x);
                }
            });
            let scout = spawn(w, id, ids.scout, 5);
            refresh(w);
            assert_eq!(score(w.state(), id), 0);
            w.move_unit(scout, plot(22));
            refresh(w);
            assert_eq!(score(w.state(), id), points);
            w.remove_unit(scout);
        }
    });
    assert_eq!(score(sim.state(), A), 5);
    assert_eq!(score(sim.state(), B), 3);
}

#[test]
fn first_trading_post_per_empire_and_complete_network_are_exclusive() {
    let (_, ids) = stock_rules();
    let (mut sim, (b, c, trader, second)) = scenario(&[PlayerKind::Major; 3], |w| {
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::GenghisKhan));
        let (_, b, trader) = super::super::trade::setup(w, 7);
        let c = found(w, C, 12);
        w.set_met(A, C);
        w.set_met(B, C);
        (b, c, trader, spawn(w, A, ids.trader, 2))
    });
    super::super::trade::send(&mut sim, trader, b);
    assert_eq!(score(sim.state(), A), 1);
    assert!(
        sim.state()
            .history()
            .contains(&(A, MomentKey::ForeignPost(B)))
    );
    super::super::trade::send(&mut sim, second, c);
    assert_eq!(score(sim.state(), A), 6);
    assert!(
        !sim.state()
            .history()
            .contains(&(A, MomentKey::ForeignPost(C)))
    );
    assert!(
        sim.state()
            .history()
            .contains(&(A, MomentKey::PostInEveryEmpire))
    );
}

#[test]
fn circumnavigation_first_goes_to_the_direct_observer_before_an_earlier_seat() {
    use c6_state::diplomacy::{Deal, Terms};
    let (_, ids) = stock_rules();
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_met(A, B);
        w.add_deal(Deal {
            from: A,
            to: B,
            active: true,
            expires: 20,
            terms: Terms {
                alliance: Some(c6_rules::Alliance::Military),
                ..Default::default()
            },
        });
        w.set_alliance_points(A, B, 320);
        for id in [A, B] {
            w.update_player_sight(id, |p, _, _| {
                for x in 0..23 {
                    p.discovered.insert(x);
                }
            });
        }
        spawn(w, B, ids.scout, 22);
        refresh(w);
    });
    assert_eq!([B, A].map(|id| score(sim.state(), id)), [5, 3]);
}
