use super::*;
use c6_rules::{GovernorKind::Magnus, GovernorPromotion::SurplusLogistics};
use c6_state::congress::{Resolution, Target};

fn sovereignty(w: &mut WorldMut<'_>, support: bool) {
    w.edit_congress(|session| {
        session.resolutions.clear();
        session.resolutions.push(Resolution {
            target: Target::CityStates(CityState::MohenjoDaro.category()),
            support,
        });
    });
}

#[test]
fn sovereignty_applies_only_to_a_major_sending_to_the_selected_category() {
    let r = stock_rules().0;
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let destination = capital(w.state(), PlayerId::new(2));
    let minor = capital(w.state(), PlayerId::new(3));
    let major = capital(w.state(), ROME);
    let quote = |s: &GameState, origin| trade::route_yields(r, s, origin, destination);
    let before = quote(w.state(), minor);
    let base = quote(w.state(), major);
    sovereignty(&mut w, true);
    assert_eq!(quote(w.state(), minor), before);
    assert_eq!(
        quote(w.state(), major),
        base + Yields::whole(0, 0, 0, 0, 2, 0)
    );
}

#[test]
fn remembered_market_reprices_congress_but_keeps_last_survey_after_hidden_transfer() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let minor = PlayerId::new(2);
    let destination = capital(w.state(), minor);
    let plot = w.state().cities().get(destination).unwrap().plot;
    let origin = capital(w.state(), ROME);
    w.set_met(ROME, minor);
    w.player_mut(ROME).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, ROME, ids.trader, row(37), None);
    visibility::survey_world(r, &mut w, ROME);
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.insert(plot.index());
    });
    let market = trade::ForeignMarket::observe(r, w.state(), origin, destination).unwrap();
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    assert!(
        !w.state()
            .players()
            .get(ROME)
            .unwrap()
            .visible
            .contains(plot.index())
    );
    sovereignty(&mut w, true);
    policy(&mut w, ROME, "letters_of_marque");
    let quote = |s: &GameState| market.offer(r, s, ROME, &[]).unwrap();
    let offer = quote(w.state());
    assert_eq!(
        offer.forecast,
        Yields::whole(0, 0, 0, 0, 1, 0)
            + Yields {
                gold: 150,
                ..Yields::ZERO
            }
    );
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, destination);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    assert_eq!(
        trade::city_trade_route_yields(r, w.state(), origin),
        offer.dispatched
    );
    sovereignty(&mut w, false);
    assert_eq!(quote(w.state()).dispatched.culture, 0);
    assert_eq!(
        trade::city_trade_route_yields(r, w.state(), origin),
        quote(w.state()).dispatched
    );
    w.transfer_city(destination, CHINA);
    sovereignty(&mut w, true);
    assert_eq!(quote(w.state()).dispatched, offer.dispatched);
    assert!(w.state().trade_routes().is_empty());
    assert_eq!(w.state().units().get(trader).unwrap().plot, row(37));
}

#[test]
fn magnus_and_sankore_feed_the_sender_until_the_capital_is_transferred() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    survey(&mut w, (32..=37).map(row));
    let origin = found(&mut w, ROME, 32);
    let destination = capital(w.state(), ROME);
    w.edit_governors(ROME, |gov, posts| {
        posts[Magnus as usize] = destination;
        gov.earned[Magnus as usize] = 1 | SurplusLogistics.bit();
        gov.sites.push((Magnus, destination, 5));
    });
    let k = r
        .wonders
        .iter()
        .find(|x| x.key == "university_sankore")
        .unwrap()
        .kind;
    w.complete_wonder(k, destination, row(36));
    let trader = spawn_unit(r, &mut w, ROME, ids.trader, row(32), None);
    w.player_mut(ROME).unwrap().set_trade_capacity(1);
    policy(&mut w, ROME, "letters_of_marque");
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let offer = trade::offer(r, w.state(), origin, destination, &[]).unwrap();
    assert_eq!(
        offer.dispatched,
        Yields {
            food: 150,
            production: 50,
            gold: 50,
            science: 100,
            culture: 0,
            faith: 50
        }
    );
    assert_eq!(offer.received, Yields::ZERO);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, destination);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    assert_eq!(
        trade::city_trade_route_yields(r, w.state(), origin),
        offer.dispatched
    );
    assert_eq!(
        trade::city_trade_route_yields(r, w.state(), destination),
        offer.received
    );
    // The displayed city rate must reflect the Q8 queue credit even
    // when the route contributes only half a production point.
    for n in 0..=6 {
        w.set_treasury_precise(ROME, 0, n);
        let opening =
            economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), origin);
        assert_eq!(
            i64::from(opening.yields.production),
            opening.production_q8 * 100 / 256
        );
    }
    economy::treasury::settle(r, &mut w, ROME, -1000, 0, &mut vec![]);
    lifecycle::ownership::transfer(r, &mut w, destination, CHINA, 50);
    let sim = checkpoint(w.state());
    let s = sim.state();
    assert_eq!(capital(s, ROME), origin);
    assert_eq!(s.units().get(trader).unwrap().plot, row(32));
    assert!(s.units().get(trader).unwrap().movement.is_zero());
    assert_eq!(trade::city_trade_route_yields(r, s, origin), Yields::ZERO);
    assert!(s.trade_itinerary(origin, destination).is_none());
    assert!(
        !s.cities()
            .get(destination)
            .unwrap()
            .trading_posts
            .contains(ROME.index())
    );
}
