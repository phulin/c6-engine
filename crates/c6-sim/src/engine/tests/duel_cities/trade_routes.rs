//! Seed one wraps east from Rome across the sea to Qin's western shore.
//! Stage settlements, exploration and unlocks without replacing the terrain.
use super::*;
use crate::combat::occupation::Action as Occupation;
use crate::state::diplomacy::{Deal, Terms};
use crate::{CombatOrder, Command, DiplomacyOrder, UnitOrder, economy::trade};
use c6_core::UnitKind;
use c6_core::{PlotId, RouteTier, UnitId, Yields};
use c6_rules::{Alliance, Era};

fn row(x: u32) -> PlotId {
    PlotId::new(16 * 44 + x)
}

fn found(w: &mut WorldMut<'_>, owner: PlayerId, x: u32) -> CityId {
    let p = row(x);
    assert!(w.state().board().is_passable_land(p));
    let settler = spawn_unit(w, owner, UnitKind::Settler, p, None);
    lifecycle::apply_found_city(w, owner, settler, p, String::new())
}

fn survey(w: &mut WorldMut<'_>, plots: impl Iterator<Item = PlotId>) {
    for p in plots {
        let m = visibility::snapshot_plot_for_player(w.state(), ROME, p);
        w.set_plot_discovered(ROME, p, true);
        w.set_remembered_plot(ROME, p, m);
    }
}

fn crossing() -> (GameState, CityId, CityId, CityId, UnitId) {
    let mut state = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let origin = capital(w.state(), ROME);
    assert_eq!(w.state().cities().get(origin).unwrap().plot, row(37));
    let port = found(&mut w, CHINA, 10);
    let inland = found(&mut w, CHINA, 14);
    w.set_met(ROME, CHINA);
    w.claim_plot_for_city(port, row(7));
    let c = w.state().cities().get(port).unwrap();
    let mut d = *w.state().districts().get(c.districts[0]).unwrap();
    d.plot = row(7);
    d.kind = c6_core::DistrictKind::Harbor;
    w.insert_district(d);
    let trader = spawn_unit(&mut w, ROME, UnitKind::Trader, row(37), None);
    w.set_trade_capacity(ROME, 1);
    visibility::refresh_all(&mut w);
    survey(&mut w, (37..44).chain(0..=14).map(row));
    (state, origin, port, inland, trader)
}

fn unlock(w: &mut WorldMut<'_>) {
    w.grant_tech(ROME, stock_rules().trader_embark_tech.unwrap());
}

fn checkpoint(s: &GameState) -> Simulator {
    let saved = serde_json::to_vec(s).unwrap();
    let state: GameState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(s, &state);
    Simulator::from_snapshot(state)
}

fn send(sim: &mut Simulator, trader: UnitId, destination: CityId) {
    sim.execute(
        ROME,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination,
        }),
    )
    .unwrap();
}

#[test]
fn surveyed_destination_harbor_supplies_the_last_three_steps_after_reload() {
    let (mut s, origin, port, inland, trader) = crossing();
    assert!(!trade::Search::new(&s, ROME).connected(origin, port));
    assert!(trade::prepare_route(&s, ROME, trader, port).is_err());
    unlock(&mut s.world_mut(&mut crate::SimRuntime::setup()));
    let mut sim = checkpoint(&s);
    let s = sim.state();
    let p = s.players().get(ROME).unwrap();
    assert!(!p.visible.contains(row(7).index()));
    assert_eq!(p.remembered[row(7).index()].district_city, Some(port));
    assert!(trade::Search::new(s, ROME).connected(origin, port));
    assert!(!trade::Search::new(s, ROME).connected(origin, inland));
    assert!(trade::prepare_route(s, ROME, trader, inland).is_err());
    send(&mut sim, trader, port);
    let path: Vec<_> = (37..44).chain(0..=10).map(row).collect();
    assert_eq!(
        sim.state().trade_itinerary(origin, port),
        Some(path.as_slice())
    );
    assert!(sim.state().units().get(trader).unwrap().embarked);
    assert_eq!(sim.state().board().route(row(38)), RouteTier::None);
    // 17 steps out and back. Raising the world era before return adds
    // a second full trip without changing the original itinerary.
    let mut s = checkpoint(sim.state()).snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let start = w.state().turn();
    w.set_world_era(Era::Industrial);
    w.set_era(ROME, Era::Classical);
    for step in 2..=68 {
        w.set_turn(start + step - 1);
        trade::settle_routes(&mut w, ROME);
        let u = w.state().units().get(trader).unwrap();
        assert_eq!(u.plot, path[(17 - (step % 34).abs_diff(17)) as usize]);
        assert_eq!(u.embarked, w.state().board().terrain(u.plot).is_water());
        assert_eq!(
            w.state()
                .cities()
                .get(port)
                .unwrap()
                .trading_posts
                .contains(ROME.index()),
            step == 68
        );
        if step < 68 {
            assert_eq!(
                w.state()
                    .trade_routes()
                    .iter()
                    .next()
                    .unwrap()
                    .1
                    .turns_remaining,
                (68 - step) as u16
            );
        }
    }
    assert!(w.state().trade_routes().is_empty());
    assert_eq!(w.state().board().route(row(8)), RouteTier::Classical);
    assert_eq!(w.state().board().route(row(7)), RouteTier::None);
    assert!(trade::prepare_route(w.state(), ROME, trader, inland).is_err()); // spent
}

#[test]
fn harbor_refuels_from_the_live_post_whatever_is_in_sight() {
    let (mut s, origin, port, inland, trader) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    let reachable = |w: &WorldMut<'_>| {
        let connected = trade::Search::new(w.state(), ROME).connected(origin, inland);
        let sent = trade::prepare_route(w.state(), ROME, trader, inland).is_ok();
        assert_eq!(connected, sent);
        sent
    };
    assert!(!reachable(&w));
    w.set_city_trading_post(port, ROME, true);
    for visible in [false, true] {
        if visible {
            w.set_plot_visible(ROME, row(7), true);
        };
        assert!(reachable(&w));
    }
    w.set_war(ROME, CHINA, true);
    assert!(!reachable(&w));
}

#[test]
fn alliance_market_remembers_both_endpoints_and_war_recalls_embarked_trader() {
    let (mut s, origin, port, _, trader) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        terms: Terms {
            alliance: Some(Alliance::Economic),
            ..Terms::default()
        },
        active: true,
        expires: 30,
    });
    w.set_plot_visible(ROME, row(10), true);
    let market = trade::ForeignMarket::observe(w.state(), origin, port).unwrap();
    w.set_plot_visible(ROME, row(10), false);
    let offer = crate::economy::trade::Search::new(w.state(), ROME)
        .bid(origin, port, Some(&market))
        .unwrap();
    // Center and Harbor each supply three. The sea ratio caps at one.
    assert_eq!(offer.forecast_q8.hundredths().gold, 600);
    assert_eq!(offer.dispatched_q8.gold, 16 * 256);
    assert_eq!(
        offer.received_q8.hundredths(),
        Yields::whole(0, 0, 4, 0, 0, 0)
    );
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    for (id, amount) in [
        (origin, offer.dispatched_q8.hundredths()),
        (port, offer.received_q8.hundredths()),
    ] {
        assert_eq!(trade::city_trade_route_yields(sim.state(), id), amount);
    }
    let (mut s, origin, port, _, trader) = crossing();
    unlock(&mut s.world_mut(&mut context));
    let mut sim = checkpoint(&s);
    send(&mut sim, trader, port);
    sim.execute(
        ROME,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: CHINA }),
    )
    .unwrap();
    let u = sim.state().units().get(trader).unwrap();
    assert_eq!(u.plot, row(37));
    assert!(!u.embarked && u.movement.is_zero());
    assert_eq!(
        trade::city_trade_route_yields(sim.state(), origin),
        Yields::ZERO
    );
    assert_eq!(
        sim.state()
            .cities()
            .get(port)
            .unwrap()
            .foreign_routes_passing_through,
        0
    );
}

#[test]
fn roman_road_registers_a_directed_itinerary_and_capture_recovers_both_traders() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    survey(&mut w, (32..=37).map(row));
    let origin = found(&mut w, ROME, 32);
    let dest = capital(w.state(), ROME);
    let path = w.state().trade_itinerary(origin, dest).unwrap();
    assert_eq!(path, (32..=37).map(row).collect::<Vec<_>>());
    assert!(
        path.iter()
            .all(|&p| w.state().board().route(p) == RouteTier::Ancient)
    );
    assert!(w.state().trade_itinerary(dest, origin).is_none());
    let a = spawn_unit(&mut w, ROME, UnitKind::Trader, row(32), None);
    let b = spawn_unit(&mut w, ROME, UnitKind::Trader, row(32), None);
    w.set_trade_capacity(ROME, 2);
    visibility::refresh_all(&mut w);
    let mut sim = checkpoint(w.state());
    send(&mut sim, a, dest);
    assert_eq!(
        trade::city_trade_route_yields(sim.state(), origin).gold,
        100
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    lifecycle::ownership::transfer(&mut w, origin, CHINA, 50);
    for id in [a, b] {
        let u = w.state().units().get(id).unwrap();
        assert_eq!(u.plot, row(37));
        assert!(u.movement.is_zero());
    }
    assert!(w.state().trade_itinerary(origin, dest).is_none());
}

#[test]
fn land_plunder_pays_fractional_rail_income_and_clamps_only_the_balance() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let minor = PlayerId::new(2);
    let dest = capital(w.state(), minor);
    let origin = capital(w.state(), ROME);
    w.set_met(ROME, minor);
    visibility::survey_world(&mut w, ROME);
    w.set_trade_capacity(ROME, 1);
    let trader = spawn_unit(&mut w, ROME, UnitKind::Trader, row(37), None);
    let route = trade::prepare_route(w.state(), ROME, trader, dest).unwrap();
    let raid = route.path[1];
    w.set_route(raid, RouteTier::Railroad);
    w.set_city_trading_post(dest, ROME, true);
    w.add_envoys(ROME, minor, 3);
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "wisselbanken")
        .unwrap()
        .kind;
    w.add_active_policy(ROME, card);
    let unit = spawn_unit(&mut w, CHINA, UnitKind::Warrior, raid, None);
    w.set_war(ROME, CHINA, true);
    let limit = i64::from(i32::MAX) * 25;
    w.set_gold_precise(CHINA, limit - 1);
    visibility::refresh_all(&mut w);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, dest);
    let path = sim.state().trade_itinerary(origin, dest).unwrap();
    assert_eq!(path[1], raid);

    let mut s = sim.snapshot();
    s.world_mut(&mut context).set_active_player(CHINA);
    let mut sim = checkpoint(&s);
    sim.execute(
        CHINA,
        Command::Combat(CombatOrder::Occupy(unit, Occupation::Plunder)),
    )
    .unwrap();

    assert_eq!(
        sim.state().players().get(CHINA).unwrap().gold_precise(),
        limit
    );
    assert!(sim.state().units().get(trader).is_none());
    assert_eq!(
        trade::city_trade_route_yields(sim.state(), dest),
        Yields::ZERO
    );
}

#[test]
fn flooded_road_keeps_damage_at_equal_tier_but_an_upgrade_replaces_it() {
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let minor = PlayerId::new(2);
    let dest = capital(w.state(), minor);
    let origin = capital(w.state(), ROME);
    w.set_met(ROME, minor);
    visibility::survey_world(&mut w, ROME);
    w.set_trade_capacity(ROME, 1);
    let trader = spawn_unit(&mut w, ROME, UnitKind::Trader, row(37), None);
    // An earlier route to Mohenjo-Daro went north through the coastal
    // lowland beside Rome. Flood damage leaves this stored path intact.
    let low = PlotId::new(697);
    let path: Vec<_> = std::iter::once(row(37))
        .chain((32..=37).rev().map(|x| PlotId::new(15 * 44 + x)))
        .chain((11..15).rev().map(|y| PlotId::new(y * 44 + 32)))
        .collect();
    assert!(path.iter().all(|&p| w.state().board().is_passable_land(p)));
    w.remember_itinerary(origin, dest, path);
    w.set_route(low, RouteTier::Ancient);
    w.set_flooded(low, true);
    w.set_route_pillaged(low, true);
    visibility::refresh_all(&mut w);
    for (era, expected) in [
        (Era::Ancient, RouteTier::None),
        (Era::Classical, RouteTier::Classical),
    ] {
        w.set_era(ROME, era);
        let mut sim = checkpoint(w.state());
        send(&mut sim, trader, dest);
        assert_eq!(sim.state().units().get(trader).unwrap().plot, low);
        assert!(sim.state().board().is_flooded(low));
        assert_eq!(sim.state().board().route(low), expected);
    }
}

fn policy(w: &mut WorldMut<'_>, owner: PlayerId, key: &str) {
    let k = stock_rules()
        .policies
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind;
    w.add_active_policy(owner, k);
}

#[test]
fn minor_route_replays_real_activations_then_reports_the_post_at_home() {
    use crate::{CityOrder, ProgressionOrder};
    let mut s = duel();
    let minor = PlayerId::new(2);
    let origin = capital(&s, ROME);
    let dest = capital(&s, minor);
    let target = s.cities().get(dest).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_met(ROME, minor);
    visibility::survey_world(&mut w, ROME);
    w.set_trade_capacity(ROME, 1);
    let trader = spawn_unit(&mut w, ROME, UnitKind::Trader, row(37), None);
    visibility::refresh_all(&mut w);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, dest);
    let initial = sim.state().turn();
    let path = sim.state().trade_itinerary(origin, dest).unwrap().to_vec();
    let duration = sim
        .state()
        .trade_routes()
        .iter()
        .next()
        .unwrap()
        .1
        .turns_remaining
        + 1;
    assert!(duration > 20);
    for owner in [ROME, CHINA] {
        let city = capital(sim.state(), owner);
        sim.execute(
            owner,
            Command::City(CityOrder::Produce {
                placement: crate::state::QueuePlacement::Replace(0),
                city,
                item: ProductionItem::Unit(UnitKind::Scout),
            }),
        )
        .unwrap();
        sim.execute(
            owner,
            Command::Progression(ProgressionOrder::ChooseTech {
                tech: c6_core::TechKind::Pottery,
            }),
        )
        .unwrap();
        sim.execute(owner, Command::EndTurn).unwrap();
    }
    let mut restored = checkpoint(sim.state());
    for _ in 0..8 {
        let actor = sim.state().active_player();
        assert_eq!(
            sim.execute(actor, Command::EndTurn).unwrap(),
            restored.execute(actor, Command::EndTurn).unwrap()
        );
        assert_eq!(sim.state(), restored.state());
    }
    assert_eq!(sim.state().units().get(trader).unwrap().plot, path[2]);
    assert_eq!(
        trade::city_trade_route_yields(sim.state(), origin).gold,
        300
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    for step in 3..=duration {
        w.set_turn(initial + u32::from(step) - 1);
        trade::settle_routes(&mut w, ROME);
        let player = w.state().players().get(ROME).unwrap();
        assert!(!player.visible.contains(target.index()));
        assert_eq!(
            player.trading_post_reports.contains(&(dest, target)),
            step == duration
        );
    }
    let market = markets::observe(&mut w, origin, dest);
    let restored = checkpoint(w.state());
    let s = restored.state();
    assert!(s.trade_routes().is_empty());
    assert_eq!(trade::city_trade_route_yields(s, origin), Yields::ZERO);
    let offer = trade::Search::new(s, ROME)
        .bid(origin, dest, Some(&market))
        .unwrap();
    assert_eq!(offer.dispatched_q8.hundredths().gold, 400);
    assert_eq!(
        offer.dispatched_q8.hundredths(),
        trade::route_yields(s, origin, dest)
    );
}

#[test]
fn roman_post_and_half_domestic_yields_survive_growth_and_training() {
    let r = stock_rules();
    let mut s = duel();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    survey(&mut w, (32..=37).map(row));
    let origin = found(&mut w, ROME, 32);
    let dest = capital(w.state(), ROME);
    let trader = spawn_unit(&mut w, ROME, UnitKind::Trader, row(32), None);
    w.set_trade_capacity(ROME, 1);
    policy(&mut w, ROME, "letters_of_marque");
    policy(&mut w, ROME, "collectivization");
    visibility::refresh_all(&mut w);
    let mut sim = checkpoint(w.state());
    let offer = trade::Search::new(sim.state(), sim.state().cities().get(origin).unwrap().owner)
        .bid(origin, dest, None)
        .unwrap();
    assert_eq!(offer.dispatched_q8.food, 640);
    assert_eq!(offer.dispatched_q8.production, 384);
    assert_eq!(offer.dispatched_q8.gold, 128);
    assert_eq!(offer.received_q8.hundredths(), Yields::ZERO);
    send(&mut sim, trader, dest);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    economy::queue::place_request(
        &mut w,
        origin,
        ProductionOrder {
            item: ProductionItem::Unit(UnitKind::Scout),
            cost: r.unit(UnitKind::Scout).cost * 100,
            progress: 0,
            fraction: 0,
        },
        crate::state::QueuePlacement::Replace(0),
        None,
    );
    let growth = economy::city_food_change_q8(w.state(), origin).unwrap();
    let opening = economy::opening_yields(w.state(), origin);
    assert_eq!(opening.food_q8 % 256, 128);
    economy::settle_city_activation(&mut w, origin);
    let city = w.state().cities().get(origin).unwrap();
    let order = city.active_order().unwrap();
    assert_eq!(
        i64::from(order.progress) * 64 + i64::from(order.fraction),
        opening.production_q8 * 25
    );
    assert_eq!(
        i64::from(city.food_stored) * 64 + i64::from(city.food_fraction),
        growth * 25
    );
}

#[test]
fn hidden_port_reprices_sender_cards_and_alliance_without_refreshing_the_receiver() {
    let (mut s, origin, port, _, trader) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    policy(&mut w, CHINA, "letters_of_marque");
    w.set_plot_visible(ROME, row(10), true);
    let market = trade::ForeignMarket::observe(w.state(), origin, port).unwrap();
    w.set_plot_visible(ROME, row(10), false);
    policy(&mut w, ROME, "wisselbanken");
    policy(&mut w, ROME, "letters_of_marque");
    policy(&mut w, ROME, "trade_confederation");
    w.add_deal(Deal {
        from: ROME,
        to: CHINA,
        terms: Terms {
            alliance: Some(Alliance::Research),
            ..Default::default()
        },
        active: true,
        expires: 30,
    });
    let offer = crate::economy::trade::Search::new(w.state(), ROME)
        .bid(origin, port, Some(&market))
        .unwrap();
    assert_eq!(offer.forecast_q8.hundredths().science, 50);
    assert_eq!(offer.dispatched_q8.science, 384);
    assert_eq!(offer.dispatched_q8.culture, 128);
    assert_eq!(
        offer.received_q8.hundredths(),
        Yields::whole(1, 1, 0, 1, 0, 0)
    );
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    assert_eq!(
        trade::city_trade_route_yields(sim.state(), origin),
        offer.dispatched_q8.hundredths()
    );
    assert_eq!(
        trade::city_trade_route_yields(sim.state(), port),
        offer.received_q8.hundredths()
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.clear_active_policies(CHINA);
    assert_eq!(
        crate::economy::trade::Search::new(w.state(), ROME)
            .bid(origin, port, Some(&market))
            .unwrap()
            .received_q8
            .hundredths(),
        offer.received_q8.hundredths()
    );
    assert_eq!(
        trade::city_trade_route_yields(w.state(), port),
        offer.received_q8.hundredths() + offer.received_q8.hundredths()
    );
    w.remove_deal(0);
    let revised = crate::economy::trade::Search::new(w.state(), ROME)
        .bid(origin, port, Some(&market))
        .unwrap();
    assert_eq!(revised.received_q8.hundredths(), Yields::ZERO);
    assert_eq!(revised.dispatched_q8.science, 128);
    assert_eq!(
        revised.dispatched_q8.hundredths(),
        trade::city_trade_route_yields(w.state(), origin)
    );
}

#[test]
fn incoming_connection_and_visiting_rights_stack_once_for_online_communities() {
    use crate::progression::culture::trade_tourism_q8;
    let (mut s, _, port, _, trader) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    let city = capital(w.state(), CHINA);
    super::tourism::writer(&mut w, city);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    // Qin receives the route, and the Great Work supplies two tourism.
    assert_eq!(trade_tourism_q8(w.state(), CHINA), [640]);
    w.set_open_borders(CHINA, ROME, true);
    assert_eq!(trade_tourism_q8(w.state(), CHINA), [640]);
    w.set_open_borders(ROME, CHINA, true);
    assert_eq!(trade_tourism_q8(w.state(), CHINA), [768]);
    policy(&mut w, CHINA, "online_communities");
    assert_eq!(
        trade_tourism_q8(checkpoint(w.state()).state(), CHINA),
        [1024]
    );
    trade::cancel_routes_between(&mut w, ROME, CHINA);
    assert!(trade_tourism_q8(w.state(), CHINA).is_empty());
}

mod insolvency;
mod markets;
mod removals;
mod settlements;

#[test]
fn opinion_samples_a_route_in_both_directions_only_on_owner_activation() {
    use c6_rules::modifier::opinion::Opinion::Trade;
    let (mut s, _, port, _, trader) = crossing();
    unlock(&mut s.world_mut(&mut crate::SimRuntime::setup()));
    let mut sim = checkpoint(&s);
    send(&mut sim, trader, port);
    let mut s = sim.snapshot();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let scores = |w: &WorldMut<'_>| {
        [
            w.state().diplomacy().opinion(ROME, CHINA, Trade).value,
            w.state().diplomacy().opinion(CHINA, ROME, Trade).value,
        ]
    };
    assert_eq!(scores(&w), [0, 0]);
    diplomacy::opinion::start(&mut w, CHINA);
    assert_eq!(scores(&w), [0, 2]);
    diplomacy::opinion::start(&mut w, ROME);
    assert_eq!(scores(&w), [2, 2]);
    let mut s = checkpoint(w.state()).snapshot();
    let mut w = s.world_mut(&mut context);
    let id = w.state().trade_routes().iter().next().unwrap().0;
    w.cancel_trade_route(id);
    assert_eq!(scores(&w), [2, 2]);
    diplomacy::opinion::start(&mut w, ROME);
    assert_eq!(scores(&w), [0, 2]);
}
mod cultural_victory;

#[test]
fn wilhelmina_counts_inbound_routes_but_spares_a_trader_waiting_to_renew() {
    use c6_rules::modifier::opinion::Opinion::Billionaire;
    let (mut s, _, port, _, trader) = crossing();
    let mut ctx = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut ctx);
    unlock(&mut w);
    let home = found(&mut w, ROME, 32);
    survey(&mut w, (32..=37).map(row));
    let second = spawn_unit(&mut w, ROME, UnitKind::Trader, row(37), None);
    w.set_trade_capacity(ROME, 2);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    send(&mut sim, second, home);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut ctx);
    w.set_turn(w.state().turn() + 30);
    w.set_leader(CHINA, Some(Leader::Wilhelmina));
    let sample = |w: &mut WorldMut<'_>| {
        diplomacy::opinion::start(w, CHINA);
        w.state()
            .diplomacy()
            .opinion(CHINA, ROME, Billionaire)
            .value
    };
    assert_eq!(sample(&mut w), 3);
    let id = w
        .state()
        .trade_routes()
        .iter()
        .find(|(_, r)| r.trader_unit == trader)
        .unwrap()
        .0;
    w.cancel_trade_route(id);
    let mut s = checkpoint(w.state()).snapshot();
    let mut w = s.world_mut(&mut ctx);
    assert_eq!(sample(&mut w), 0);
    w.remove_unit(trader);
    assert_eq!(sample(&mut w), -12);
}

#[test]
fn reyna_receives_foreign_traffic_income_as_soon_as_a_route_opens() {
    use c6_rules::GovernorKind::Reyna;
    let (mut s, _, port, _, trader) = crossing();
    let mut context = crate::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    unlock(&mut w);
    w.appoint_governor(CHINA, Reyna);
    w.set_governor_assignment(CHINA, Reyna, port);
    w.add_governor_site(CHINA, Reyna, port, Reyna.turns_to_establish());
    let mut sim = checkpoint(&s);
    let income = |sim: &Simulator| crate::economy::city_yields(sim.state(), port).gold;
    let before = income(&sim);
    send(&mut sim, trader, port);
    assert!(income(&sim) > before);
    assert_eq!(income(&sim), income(&checkpoint(sim.state())));
    let route = sim.state().trade_routes().iter().next().unwrap().0;
    sim.world_mut().remove_trade_route(route);
    assert_eq!(income(&sim), before);
}
