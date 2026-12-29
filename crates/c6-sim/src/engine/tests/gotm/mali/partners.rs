//! Isolate the declarations with seat 3, without inferring other deal items.
use super::*;
use crate::diplomacy::{
    deals::{self, Order},
    intelligence::gossip,
};
use c6_state::{
    WorldMut,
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
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
                c6_state::TradeRoute {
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
    let (id, route) = w.state().trade_routes().iter().next().unwrap();
    let trader = route.trader_unit;
    assert_eq!(
        w.state().units().get(trader).unwrap().plot,
        PlotId::new(3830)
    );
    assert_eq!(route.turns_remaining, 20);
    // The archive retains the outbound cursor and the live Trader at
    // Niani. Supply a cancellation here solely to check its consequences.
    w.cancel_trade_route(id);
    assert_eq!(
        w.state().units().get(trader).unwrap().plot,
        PlotId::new(3059)
    );
    assert!(
        !w.state()
            .cities()
            .get(destination)
            .unwrap()
            .trading_posts
            .contains(mali.index())
    );
}
