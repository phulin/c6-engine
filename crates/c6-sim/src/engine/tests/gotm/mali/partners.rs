//! Isolate the declarations with seat 3, without inferring other deal items.
use super::*;
use crate::WorldMut;
use crate::diplomacy::{
    deals::{self, Order},
    intelligence::gossip,
};
use crate::state::{
    diplomacy::Terms,
    intelligence::{Contact, Gossip, Occurrence, Source},
};

fn accept(w: &mut WorldMut<'_>, from: PlayerId, to: PlayerId, terms: Terms) {
    let (r, i) = stock_rules();
    for (actor, order) in [
        (from, Order::Offer { to, terms }),
        (to, Order::Accept { from }),
    ] {
        let plan = deals::prepare(r, i, w.state(), actor, order).unwrap();
        deals::apply(r, i, w, plan, &mut vec![]);
    }
}

#[test]
#[ignore = "requires GOTM 226 C6_GOTM_JSON"]
fn gotm_226_egypt_declarations_and_route_115() {
    let pair: Value = serde_json::from_reader(
        std::fs::File::open(std::env::var_os("C6_GOTM_JSON").unwrap()).unwrap(),
    )
    .unwrap();
    let mut s = opening(&pair, Leader::MansaMusa);
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let (r, i) = stock_rules();
    let [mali, egypt, observer] = [0, 3, 6].map(PlayerId::new);
    let origin = shows::found(&mut w, mali, 3059);
    let destination = shows::found(&mut w, egypt, 3830);
    w.set_met(mali, egypt);
    // Controlled third party with distinct sources for both partners.
    for (player, source) in [(mali, Source::Mission), (egypt, Source::Trader)] {
        w.set_met(observer, player);
        w.edit_intelligence(|intel| {
            intel.record(
                observer,
                player,
                Contact {
                    level: 1,
                    source: Some(source),
                    since: 44,
                    citizen: None,
                },
            )
        });
    }
    let mut expected = vec![];
    for turn in 44..=243 {
        w.set_turn(turn);
        if turn == 243 {
            // The submission places Egyptian Trader 917512 at 3830. Supply
            // that placement just before expiration and a surveyed exit.
            let mut occupied = w.state().clone();
            let mut changes = crate::SimRuntime::setup();
            let mut branch = occupied.world_mut(&mut changes);
            let capital = PlotId::new(3830);
            let visitor = branch
                .state()
                .trade_routes()
                .iter()
                .next()
                .unwrap()
                .1
                .trader_unit;
            let host = crate::world::spawn_unit(r, &mut branch, egypt, i.trader, capital, None);
            branch.update_player_sight(mali, |s, _, _| {
                s.discovered.insert(3829);
            });
            assert_eq!(branch.state().units().get(visitor).unwrap().plot, capital);
            assert_eq!(branch.state().units().get(host).unwrap().plot, capital);
            deals::start_round(r, i, &mut branch, &mut vec![]);
            let state = branch.state();
            assert!(state.trade_routes().is_empty());
            let (record, _) = state.trade_history().next().unwrap();
            assert_eq!((record.started_turn, record.trader), (183, visitor));
            assert_eq!((record.index, record.outward), (20, true));
            assert_eq!(
                (record.starts, record.removals, record.retired),
                (1, 1, false)
            );
            let recalled = state.units().get(visitor).unwrap();
            assert_eq!(recalled.plot, PlotId::new(3059));
            assert!(recalled.movement.is_zero());
            assert_eq!(state.units().get(host).unwrap().plot, capital);
            assert_eq!(
                state.trade_itinerary(origin, destination).unwrap().len(),
                21
            );
            let city = state.cities().get(destination).unwrap();
            assert_eq!(city.foreign_routes_passing_through, 0);
            assert!(!city.trading_posts.contains(mali.index()));
            assert_eq!(
                economy::trade::city_trade_route_yields(r, state, origin),
                c6_core::Yields::ZERO
            );
        }
        deals::start_round(r, i, &mut w, &mut vec![]);
        if [44, 75, 108, 150, 181, 212].contains(&turn) {
            accept(
                &mut w,
                mali,
                egypt,
                Terms {
                    friendship: true,
                    ..Default::default()
                },
            );
            expected.extend([
                (turn, Gossip::Friendship, mali, egypt),
                (turn, Gossip::Friendship, egypt, mali),
            ]);
        }
        if [119, 150, 181, 212].contains(&turn) {
            for player in [mali, egypt] {
                w.player_mut(player)
                    .unwrap()
                    .insert_civic(i.c_civil_service);
            }
            // The alliance event omits the type. Supply Economic, consistent
            // with the saved +4/+2 Gold vectors on five expired routes.
            accept(
                &mut w,
                mali,
                egypt,
                Terms {
                    alliance: Some(c6_rules::Alliance::Economic),
                    ..Default::default()
                },
            );
            expected.extend([
                (turn, Gossip::Alliance, egypt, mali),
                (turn, Gossip::Deal, mali, egypt),
            ]);
            let news = w.state().intelligence().reports(observer).last().unwrap();
            assert_eq!(
                (news.kind, news.subject, news.contact.source),
                (Gossip::Alliance, Some(egypt), Some(Source::Trader))
            );
        }
        gossip::flush(&mut w);
        if turn == 183 {
            // Conditional uninterrupted branch using the surviving path.
            w.set_world_era(c6_rules::Era::Industrial);
            let trader_unit =
                crate::world::spawn_unit(r, &mut w, mali, i.trader, PlotId::new(3059), None);
            let path = [
                3059, 3060, 3144, 3229, 3230, 3231, 3232, 3316, 3401, 3485, 3570, 3654, 3739, 3823,
                3824, 3825, 3826, 3827, 3828, 3829, 3830,
            ]
            .map(PlotId::new)
            .to_vec();
            economy::trade::apply_establish_route(
                r,
                i,
                &mut w,
                crate::state::TradeRoute {
                    owner: mali,
                    origin,
                    destination,
                    trader_unit,
                    path,
                    started_turn: turn,
                    turns_remaining: 0,
                },
            );
        } else if (184..=242).contains(&turn) {
            economy::trade::settle_routes(r, &mut w, mali);
        }
    }
    let actual: Vec<_> = w
        .state()
        .intelligence()
        .occurrences()
        .iter()
        .filter_map(|event| {
            let Occurrence::Incident(x) = event else {
                return None;
            };
            matches!(x.kind, Gossip::Friendship | Gossip::Alliance | Gossip::Deal)
                .then_some((x.turn, x.kind, x.subject, x.other?))
        })
        .collect();
    assert_eq!(actual, expected);
    assert!(!w.state().diplomacy().get(mali, egypt).alliance);
    let (_, route) = w.state().trade_routes().iter().next().unwrap();
    let trader = route.trader_unit;
    assert_eq!(
        w.state().units().get(trader).unwrap().plot,
        PlotId::new(3830)
    );
    assert_eq!(route.turns_remaining, 20);
    assert_eq!(
        w.state()
            .cities()
            .get(destination)
            .unwrap()
            .foreign_routes_passing_through,
        1
    );
}

#[test]
fn gotm_226_only_the_displaced_trader_loses_its_route() {
    let (r, i) = stock_rules();
    let (mut s, origin) = synthetic_capital();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let mali = PlayerId::new(0);
    let host = w.add_player(Player::new(
        PlayerId::NONE,
        String::new(),
        PlayerKind::Major,
        100,
        r.techs.len(),
        r.civics.len(),
        r.units.len(),
        r.resources.len(),
        i.chiefdom,
    ));
    let destination = shows::found(&mut w, host, 59);
    let home = PlotId::new(55);
    let visitor = crate::world::spawn_unit(r, &mut w, mali, i.trader, home, None);
    let path = (55..=59).map(PlotId::new).collect();
    let started_turn = w.state().turn();
    economy::trade::apply_establish_route(
        r,
        i,
        &mut w,
        crate::state::TradeRoute {
            owner: mali,
            origin,
            destination,
            trader_unit: visitor,
            path,
            started_turn,
            turns_remaining: 0,
        },
    );
    for turn in 1..=3 {
        w.set_turn(started_turn + turn);
        economy::trade::settle_routes(r, &mut w, mali);
    }
    let border = PlotId::new(59);
    w.update_player_sight(mali, |s, _, _| {
        s.discovered.insert(58);
    });
    crate::world::spawn_unit(r, &mut w, host, i.warrior, border, None);
    crate::movement::borders::closed(r, &mut w, host, mali);
    assert!(economy::trade::is_active_trader(w.state(), visitor));
    assert!(!crate::movement::orders::can_cancel(
        w.state(),
        mali,
        visitor
    ));
    crate::world::spawn_unit(r, &mut w, host, i.trader, border, None);
    crate::movement::borders::closed(r, &mut w, host, mali);
    assert!(!economy::trade::is_active_trader(w.state(), visitor));
    assert_eq!(w.state().units().get(visitor).unwrap().plot, home);
}
