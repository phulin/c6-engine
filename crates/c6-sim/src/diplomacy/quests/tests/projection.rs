//! Fully observed city-state catchments, including same-pass relays.
use super::*;
use crate::{diplomacy, progression::religion};
use c6_rules::CityState;

fn observe(w: &mut WorldMut<'_>) {
    w.update_player_sight(A, |p, b, _| {
        for i in 0..b.plot_count() {
            p.visible.insert(i);
            p.discovered.insert(i);
        }
    });
}

fn unity(w: &mut WorldMut<'_>) -> ReligionId {
    let (r, ids) = stock_rules();
    w.player_mut(M)
        .unwrap()
        .set_city_state(Some(CityState::MohenjoDaro));
    w.set_met(A, M);
    let faith = w.insert_religion(Religion {
        id: ReligionId::NONE,
        founder: A,
        holy_city: home(w, A),
        founder_belief: r
            .beliefs
            .iter()
            .find(|b| b.key == "religious_unity")
            .unwrap()
            .id,
        follower_belief: ids.belief_work_ethic,
        worship: None,
        enhancer: None,
    });
    w.edit_city(home(w, M), |c| c.add_religion_pressure(faith, 46));
    faith
}

#[test]
fn conversion_pays_unity_then_quest_and_relays_in_order() {
    let (r, ids) = stock_rules();
    let mut s = setup(1);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let faith = unity(&mut w);
    let city = home(&w, A);
    let host = home(&w, M);
    let before = w.state().cities().get(city).unwrap().pressure_q8(faith);
    assign(&mut w, A, Quest::ConvertCapital(faith));
    w.set_met(B, M);
    // Three previous envoys have already annexed the available entitlement.
    diplomacy::influence::grant(&mut w, B, M, 3);
    w.remove_envoys(B, M, 3);
    w.add_envoys(A, M, 1);
    *w.player_mut(M).unwrap().free_luxuries_mut() = vec![(ids.toys, 1), (ids.jeans, 1)];
    observe(&mut w);
    let mut projected = w.state().clone();
    let mut context = crate::SimRuntime::setup();
    religion::project_pressure(&mut projected.world_with_rules(r, &mut context), A).unwrap();
    let prediction = economy::power::forecast(
        crate::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
        ids,
        A,
        None,
    )
    .unwrap();
    religion::settle_pressure(&mut w, A);
    assert_eq!(w.state(), &projected);
    assert_eq!(
        w.state().cities().get(host).unwrap().majority_religion(),
        Some(faith)
    );
    assert_eq!(
        w.state().cities().get(city).unwrap().pressure_q8(faith),
        before + 256
    );
    assert_eq!(w.state().diplomacy().get(A, M).envoys_sent, 3);
    assert_eq!(w.state().quest(A, M), None);
    assert_eq!(w.state().cities().get(city).unwrap().luxury_amenities, 2);
    assert_eq!(
        prediction.activation[0].before_production.amenities,
        economy::city_net_amenities(r, w.state(), city)
    );
    assert_eq!(
        prediction.activation[0].housing,
        economy::city_housing(r, w.state(), city)
    );
}

#[test]
fn a_single_unseen_outer_tile_hides_the_entire_relay_even_if_the_source_is_visible() {
    let (r, ids) = stock_rules();
    let mut s = setup(7);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let faith = unity(&mut w);
    observe(&mut w);
    // x=19 lies outside our radius, inside the prospective relay's.
    w.update_player_sight(A, |p, _, _| {
        p.visible.remove(119);
    });
    for extra in [0, 400] {
        w.edit_city(home(&w, M), |c| c.add_religion_pressure(faith, extra));
        assert!(
            economy::power::forecast(
                crate::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
                ids,
                A,
                None
            )
            .is_none()
        );
    }
}

#[test]
fn newly_converted_major_cannot_disclose_its_private_project_or_governor() {
    let (r, ids) = stock_rules();
    let mut s = setup(3);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let faith = unity(&mut w);
    observe(&mut w);
    let rival = home(&w, B);
    w.edit_city(rival, |c| c.add_religion_pressure(faith, 46));
    for posted in [false, true] {
        if posted {
            w.assign_governor(B, c6_rules::GovernorKind::Moksha, rival);
            for _ in 0..5 {
                w.advance_governors(B);
            }
        }
        assert!(
            economy::power::forecast(
                crate::World::from_parts(r, w.state(), &SimRuntime::rebuild(w.state())),
                ids,
                A,
                None
            )
            .is_none()
        );
    }
}

#[test]
fn conversion_tie_returns_the_levy_and_makes_peace_before_the_signal_finishes() {
    let (r, ids) = stock_rules();
    let mut s = setup(5);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    unity(&mut w);
    w.set_met(B, M);
    w.set_met(A, B);
    w.add_envoys(A, M, 2);
    w.add_envoys(B, M, 3);
    spawn_unit(&mut w, M, ids.warrior, CAPITAL, None);
    let cost = diplomacy::levy::cost(r, w.state(), B, M).unwrap();
    diplomacy::levy::apply(&mut w, B, M, cost);
    w.set_war(A, B, true);
    diplomacy::war::align_minors(&mut w, &mut vec![]);
    assert!(w.state().is_at_war(A, M));
    assert_eq!(w.state().diplomacy().levies().len(), 1);
    religion::settle_pressure(&mut w, A);
    assert_eq!(w.state().effective_envoys(A, M), 3);
    assert_eq!(w.state().suzerain(M), None);
    assert!(w.state().diplomacy().levies().is_empty());
    assert!(!w.state().is_at_war(A, M));
    assert_eq!(
        w.take_progress()
            .filter(|d| matches!(
                d,
                crate::state::Report::PatronageWar {
                    a: M,
                    b: A,
                    declared: false
                }
            ))
            .count(),
        1
    );
    let mut events = vec![];
    diplomacy::war::align_minors(&mut w, &mut events);
    assert!(events.is_empty());
}

#[test]
fn trade_links_cross_the_border_in_both_directions_in_the_projected_pass() {
    let (r, ids) = stock_rules();
    let mut s = setup(6);
    let mut log = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut log);
    let faith = unity(&mut w);
    observe(&mut w);
    let src = home(&w, A);
    let dest = home(&w, M);
    let before = w.state().cities().get(src).unwrap().pressure_q8(faith);
    let trader = spawn_unit(&mut w, A, ids.trader, HOME, None);
    w.add_trade_route(crate::state::TradeRoute {
        origin: src,
        destination: dest,
        path: (103..=112).map(PlotId::new).collect(),
        owner: A,
        started_turn: 0,
        turns_remaining: 24,
        trader_unit: trader,
    });
    let mut expected = w.state().clone();
    religion::settle_pressure(
        &mut expected.world_with_rules(r, &mut crate::SimRuntime::setup()),
        A,
    );
    religion::project_pressure(&mut w, A).unwrap();
    assert_eq!(w.state(), &expected);
    assert_eq!(
        w.state().cities().get(dest).unwrap().pressure_q8(faith),
        51 * 256
    );
    assert_eq!(
        w.state().cities().get(src).unwrap().pressure_q8(faith),
        before + 384
    );
}
