//! Seed one wraps east from Rome across the sea to Qin's western shore.
//! Stage settlements, exploration and unlocks without replacing the terrain.
use super::*;
use crate::{CombatOrder, Command, DiplomacyOrder, GameEvent, UnitOrder, economy::trade};
use c6_core::{PlotId, RouteTier, UnitId, Yields};
use c6_rules::{Alliance, Era};
use c6_state::diplomacy::{Deal, Terms};

fn row(x: u32) -> PlotId {
    PlotId::new(16 * 44 + x)
}

fn found(w: &mut WorldMut<'_>, owner: PlayerId, x: u32) -> CityId {
    let (r, ids) = stock_rules();
    let p = row(x);
    assert!(w.state().board().is_passable_land(p));
    let settler = spawn_unit(r, w, owner, ids.settler, p, None);
    lifecycle::apply_found_city(r, ids, w, owner, settler, p, String::new())
}

fn survey(w: &mut WorldMut<'_>, plots: impl Iterator<Item = PlotId>) {
    for p in plots {
        let m = visibility::snapshot_plot_for_player(stock_rules().0, w.state(), ROME, p);
        w.update_player_sight(ROME, |s, _, _| {
            s.discovered.insert(p.index());
            s.remembered[p.index()] = m;
        });
    }
}

fn crossing() -> (GameState, CityId, CityId, CityId, UnitId) {
    let (r, ids) = stock_rules();
    let mut state = duel();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    let origin = capital(w.state(), ROME);
    assert_eq!(w.state().cities().get(origin).unwrap().plot, row(37));
    let port = found(&mut w, CHINA, 10);
    let inland = found(&mut w, CHINA, 14);
    w.set_met(ROME, CHINA);
    w.claim_plot_for_city(port, row(7));
    let c = w.state().cities().get(port).unwrap();
    let mut d = *w.state().districts().get(c.districts[0]).unwrap();
    d.plot = row(7);
    d.kind = ids.harbor;
    w.insert_district(d);
    let trader = spawn_unit(r, &mut w, ROME, ids.trader, row(37), None);
    w.player_mut(ROME).unwrap().set_trade_capacity(1);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    survey(&mut w, (37..44).chain(0..=14).map(row));
    (state, origin, port, inland, trader)
}

fn unlock(w: &mut WorldMut<'_>) {
    w.player_mut(ROME)
        .unwrap()
        .insert_tech(stock_rules().0.trader_embark_tech.unwrap());
}

fn checkpoint(s: &GameState) -> Simulator {
    let saved = serde_json::to_vec(s).unwrap();
    let state: GameState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(s, &state);
    Simulator::from_snapshot(state).with_runtime_verification(true)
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
    let r = stock_rules().0;
    let (mut s, origin, port, inland, trader) = crossing();
    assert!(!trade::observed_path(r, &s, origin, port, &[]));
    assert!(trade::prepare_route(r, &s, ROME, trader, port).is_err());
    unlock(&mut s.world_mut(&mut DeltaLog::new()));
    let mut sim = checkpoint(&s);
    let s = sim.state();
    let p = s.players().get(ROME).unwrap();
    assert!(!p.visible.contains(row(7).index()));
    assert_eq!(p.remembered[row(7).index()].district_city, Some(port));
    assert!(trade::observed_path(r, s, origin, port, &[]));
    assert!(!trade::observed_path(r, s, origin, inland, &[]));
    assert!(trade::prepare_route(r, s, ROME, trader, inland).is_err());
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
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let start = w.state().turn();
    w.set_world_era(Era::Industrial);
    w.player_mut(ROME).unwrap().set_era(Era::Classical);
    for step in 2..=68 {
        w.set_turn(start + step - 1);
        trade::settle_routes(r, &mut w, ROME);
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
    assert!(trade::prepare_route(r, w.state(), ROME, trader, inland).is_err()); // spent
}

#[test]
fn harbor_uses_center_reports_even_with_different_sight_and_a_hidden_transfer() {
    let (mut s, origin, port, inland, trader) = crossing();
    let r = stock_rules().0;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    unlock(&mut w);
    w.edit_city(port, |c| {
        c.trading_posts.insert(ROME.index());
    });
    let reported = [row(10)];
    for visible in [false, true] {
        if visible {
            w.update_player_sight(ROME, |p, _, _| {
                p.visible.insert(row(7).index());
            });
        }
        assert!(!trade::observed_path(r, w.state(), origin, inland, &[]));
        assert!(trade::observed_path(
            r,
            w.state(),
            origin,
            inland,
            &reported
        ));
        assert!(trade::prepare_route(r, w.state(), ROME, trader, inland).is_ok());
    }
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.remove(row(7).index());
    });
    w.transfer_city(port, PlayerId::new(2));
    assert!(trade::observed_path(
        r,
        w.state(),
        origin,
        inland,
        &reported
    ));
    assert!(trade::prepare_route(r, w.state(), ROME, trader, inland).is_err());
    w.set_war(ROME, CHINA, true);
    assert!(!trade::observed_path(
        r,
        w.state(),
        origin,
        inland,
        &reported
    ));
}

#[test]
fn alliance_market_remembers_both_endpoints_and_war_recalls_embarked_trader() {
    let (mut s, origin, port, _, trader) = crossing();
    let r = stock_rules().0;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.insert(row(10).index());
    });
    let market = trade::ForeignMarket::observe(r, w.state(), origin, port).unwrap();
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.remove(row(10).index());
    });
    let offer = market.offer(r, w.state(), ROME, &[]).unwrap();
    // Center and Harbor each supply three. The sea ratio caps at one.
    assert_eq!(offer.forecast.gold, 600);
    assert_eq!(offer.dispatched_gold_q8, 16 * 256);
    assert_eq!(offer.received, Yields::whole(0, 0, 4, 0, 0, 0));
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    for (id, amount) in [(origin, offer.dispatched), (port, offer.received)] {
        assert_eq!(trade::city_trade_route_yields(r, sim.state(), id), amount);
    }
    let (mut s, origin, port, _, trader) = crossing();
    unlock(&mut s.world_mut(&mut log));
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
        trade::city_trade_route_yields(r, sim.state(), origin),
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
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    let a = spawn_unit(r, &mut w, ROME, ids.trader, row(32), None);
    let b = spawn_unit(r, &mut w, ROME, ids.trader, row(32), None);
    w.player_mut(ROME).unwrap().set_trade_capacity(2);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let mut sim = checkpoint(w.state());
    send(&mut sim, a, dest);
    assert_eq!(
        trade::city_trade_route_yields(r, sim.state(), origin).gold,
        100
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    lifecycle::ownership::transfer(r, &mut w, origin, CHINA, 50);
    for id in [a, b] {
        let u = w.state().units().get(id).unwrap();
        assert_eq!(u.plot, row(37));
        assert!(u.movement.is_zero());
    }
    assert!(w.state().trade_itinerary(origin, dest).is_none());
}

#[test]
fn land_plunder_pays_fractional_rail_income_and_clamps_only_the_balance() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let minor = PlayerId::new(2);
    let dest = capital(w.state(), minor);
    let origin = capital(w.state(), ROME);
    w.set_met(ROME, minor);
    visibility::survey_world(r, &mut w, ROME);
    w.player_mut(ROME).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, ROME, ids.trader, row(37), None);
    let route = trade::prepare_route(r, w.state(), ROME, trader, dest).unwrap();
    let raid = route.path[1];
    w.set_route(raid, RouteTier::Railroad);
    w.edit_city(dest, |c| {
        c.trading_posts.insert(ROME.index());
    });
    w.add_envoys(ROME, minor, 3);
    let card = r
        .policies
        .iter()
        .find(|p| p.key == "wisselbanken")
        .unwrap()
        .kind;
    w.player_mut(ROME).unwrap().active_policies_mut().push(card);
    let unit = spawn_unit(r, &mut w, CHINA, ids.warrior, raid, None);
    w.set_war(ROME, CHINA, true);
    let limit = i64::from(i32::MAX) * 25;
    w.player_mut(CHINA).unwrap().set_gold_precise(limit - 1);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, dest);
    let path = sim.state().trade_itinerary(origin, dest).unwrap();
    assert_eq!(path[1], raid);
    let gold = ((20 * 256 + 3 * (512 / path.len() as i32)) * 10) / 256;
    let mut s = sim.snapshot();
    s.world_mut(&mut log).set_active_player(CHINA);
    let mut sim = checkpoint(&s);
    let report = sim
        .execute(
            CHINA,
            Command::Combat(CombatOrder::PlunderTradeRoute { unit }),
        )
        .unwrap();
    assert!(
        report
            .events
            .contains(&GameEvent::TraderPlundered { unit, trader, gold })
    );
    assert_eq!(
        sim.state().players().get(CHINA).unwrap().gold_precise(),
        limit
    );
    assert!(sim.state().units().get(trader).is_none());
    assert_eq!(
        trade::city_trade_route_yields(r, sim.state(), dest),
        Yields::ZERO
    );
}

#[test]
fn flooded_road_keeps_damage_at_equal_tier_but_an_upgrade_replaces_it() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    let minor = PlayerId::new(2);
    let dest = capital(w.state(), minor);
    let origin = capital(w.state(), ROME);
    w.set_met(ROME, minor);
    visibility::survey_world(r, &mut w, ROME);
    w.player_mut(ROME).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, ROME, ids.trader, row(37), None);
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
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    for (era, expected) in [
        (Era::Ancient, RouteTier::None),
        (Era::Classical, RouteTier::Classical),
    ] {
        w.player_mut(ROME).unwrap().set_era(era);
        let mut sim = checkpoint(w.state());
        send(&mut sim, trader, dest);
        assert_eq!(sim.state().units().get(trader).unwrap().plot, low);
        assert!(sim.state().board().is_flooded(low));
        assert_eq!(sim.state().board().route(low), expected);
    }
}

fn policy(w: &mut WorldMut<'_>, owner: PlayerId, key: &str) {
    let k = stock_rules()
        .0
        .policies
        .iter()
        .find(|p| p.key == key)
        .unwrap()
        .kind;
    w.player_mut(owner).unwrap().active_policies_mut().push(k);
}

#[test]
fn minor_route_replays_real_activations_then_reports_the_post_at_home() {
    use crate::{CityOrder, ProgressionOrder};
    let (r, ids) = stock_rules();
    let mut s = duel();
    let minor = PlayerId::new(2);
    let origin = capital(&s, ROME);
    let dest = capital(&s, minor);
    let target = s.cities().get(dest).unwrap().plot;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_met(ROME, minor);
    visibility::survey_world(r, &mut w, ROME);
    w.player_mut(ROME).unwrap().set_trade_capacity(1);
    let trader = spawn_unit(r, &mut w, ROME, ids.trader, row(37), None);
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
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
            Command::City(CityOrder::SetProduction {
                city,
                item: ProductionItem::Unit(ids.scout),
            }),
        )
        .unwrap();
        sim.execute(
            owner,
            Command::Progression(ProgressionOrder::ChooseTech { tech: ids.pottery }),
        )
        .unwrap();
        sim.execute(owner, Command::EndTurn).unwrap();
    }
    let mut restored = checkpoint(sim.state());
    for _ in 0..8 {
        let actor = sim.state().active_player();
        assert_eq!(
            sim.execute(actor, Command::EndTurn).unwrap().events,
            restored.execute(actor, Command::EndTurn).unwrap().events
        );
        assert_eq!(sim.state(), restored.state());
    }
    assert_eq!(sim.state().units().get(trader).unwrap().plot, path[2]);
    assert_eq!(
        trade::city_trade_route_yields(r, sim.state(), origin).gold,
        300
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    for step in 3..=duration {
        w.set_turn(initial + u32::from(step) - 1);
        trade::settle_routes(r, &mut w, ROME);
        let player = w.state().players().get(ROME).unwrap();
        assert!(!player.visible.contains(target.index()));
        assert_eq!(
            player.trading_post_reports.contains(&(dest, target)),
            step == duration
        );
    }
    let restored = checkpoint(w.state());
    let s = restored.state();
    assert!(s.trade_routes().is_empty());
    assert_eq!(trade::city_trade_route_yields(r, s, origin), Yields::ZERO);
    let offer = trade::offer(r, s, origin, dest, &[]).unwrap();
    assert_eq!(offer.dispatched.gold, 400);
    assert_eq!(offer.dispatched, trade::route_yields(r, s, origin, dest));
}

#[test]
fn roman_post_and_half_domestic_yields_survive_growth_and_training() {
    let (r, ids) = stock_rules();
    let mut s = duel();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    survey(&mut w, (32..=37).map(row));
    let origin = found(&mut w, ROME, 32);
    let dest = capital(w.state(), ROME);
    let trader = spawn_unit(r, &mut w, ROME, ids.trader, row(32), None);
    w.player_mut(ROME).unwrap().set_trade_capacity(1);
    policy(&mut w, ROME, "letters_of_marque");
    policy(&mut w, ROME, "collectivization");
    let mut rt = SimRuntime::rebuild(w.state());
    visibility::refresh_all(r, &mut w, &mut rt);
    let mut sim = checkpoint(w.state());
    let offer = trade::offer(r, sim.state(), origin, dest, &[]).unwrap();
    assert_eq!(offer.dispatched_q8.food, 640);
    assert_eq!(offer.dispatched_q8.production, 384);
    assert_eq!(offer.dispatched_q8.gold, 128);
    assert_eq!(offer.received, Yields::ZERO);
    send(&mut sim, trader, dest);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    economy::queue::place_order(
        r,
        &mut w,
        origin,
        ProductionOrder {
            item: ProductionItem::Unit(ids.scout),
            cost: r.unit(ids.scout).cost * 100,
            progress: 0,
            fraction: 0,
        },
        false,
    );
    let growth = economy::growth_forecast(r, w.state(), origin).unwrap();
    let opening =
        economy::opening_yields(&mut crate::modifiers::YieldBatch::new(r, w.state()), origin);
    assert_eq!(opening.food_q8 % 256, 128);
    let rt = SimRuntime::rebuild(w.state());
    economy::settle_city_activation(r, &mut w, &rt, origin);
    let city = w.state().cities().get(origin).unwrap();
    let order = city.active_order().unwrap();
    assert_eq!(
        i64::from(order.progress) * 64 + i64::from(order.fraction),
        opening.production_q8 * 25
    );
    assert_eq!(
        i64::from(city.food_stored) * 64 + i64::from(city.food_fraction),
        growth.change_q8 * 25
    );
}

#[test]
fn hidden_port_reprices_sender_cards_and_alliance_without_refreshing_the_receiver() {
    let (mut s, origin, port, _, trader) = crossing();
    let r = stock_rules().0;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    unlock(&mut w);
    policy(&mut w, CHINA, "letters_of_marque");
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.insert(row(10).index());
    });
    let market = trade::ForeignMarket::observe(r, w.state(), origin, port).unwrap();
    w.update_player_sight(ROME, |p, _, _| {
        p.visible.remove(row(10).index());
    });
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
    let offer = market.offer(r, w.state(), ROME, &[]).unwrap();
    assert_eq!(offer.forecast.science, 50);
    assert_eq!(offer.dispatched_q8.science, 384);
    assert_eq!(offer.dispatched_q8.culture, 128);
    assert_eq!(offer.received, Yields::whole(1, 1, 0, 1, 0, 0));
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    assert_eq!(
        trade::city_trade_route_yields(r, sim.state(), origin),
        offer.dispatched
    );
    assert_eq!(
        trade::city_trade_route_yields(r, sim.state(), port),
        offer.received
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    w.player_mut(CHINA).unwrap().active_policies_mut().clear();
    assert_eq!(
        market.offer(r, w.state(), ROME, &[]).unwrap().received,
        offer.received
    );
    assert_eq!(
        trade::city_trade_route_yields(r, w.state(), port),
        offer.received + offer.received
    );
    w.remove_deal(0);
    let revised = market.offer(r, w.state(), ROME, &[]).unwrap();
    assert_eq!(revised.received, Yields::ZERO);
    assert_eq!(revised.dispatched_q8.science, 128);
    assert_eq!(
        revised.dispatched,
        trade::city_trade_route_yields(r, w.state(), origin)
    );
}

#[test]
fn incoming_connection_and_visiting_rights_stack_once_for_online_communities() {
    use crate::progression::culture::trade_tourism_q8;
    let (mut s, _, port, _, trader) = crossing();
    let r = stock_rules().0;
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    unlock(&mut w);
    let city = capital(w.state(), CHINA);
    super::tourism::writer(&mut w, city);
    let mut sim = checkpoint(w.state());
    send(&mut sim, trader, port);
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut log);
    // Qin receives the route, and the Great Work supplies two tourism.
    assert_eq!(trade_tourism_q8(r, w.state(), CHINA), [640]);
    w.set_open_borders(CHINA, ROME, true);
    assert_eq!(trade_tourism_q8(r, w.state(), CHINA), [640]);
    w.set_open_borders(ROME, CHINA, true);
    assert_eq!(trade_tourism_q8(r, w.state(), CHINA), [768]);
    policy(&mut w, CHINA, "online_communities");
    assert_eq!(
        trade_tourism_q8(r, checkpoint(w.state()).state(), CHINA),
        [1024]
    );
    trade::cancel_routes_between(&mut w, ROME, CHINA);
    assert!(trade_tourism_q8(r, w.state(), CHINA).is_empty());
}

mod insolvency;
mod markets;
mod removals;
mod settlements;

#[test]
fn opinion_samples_a_route_in_both_directions_only_on_owner_activation() {
    use c6_rules::modifier::opinion::Opinion::Trade;
    let (mut s, _, port, _, trader) = crossing();
    unlock(&mut s.world_mut(&mut DeltaLog::new()));
    let mut sim = checkpoint(&s);
    send(&mut sim, trader, port);
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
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
    let mut w = s.world_mut(&mut log);
    let id = w.state().trade_routes().iter().next().unwrap().0;
    w.cancel_trade_route(id);
    assert_eq!(scores(&w), [2, 2]);
    diplomacy::opinion::start(&mut w, ROME);
    assert_eq!(scores(&w), [0, 2]);
}
mod cultural_victory;

#[cfg(feature = "native-replay")]
#[test]
fn recorded_trader_arrival_precedes_the_rest_of_deactivation() {
    use c6_core::MovementPoints;

    let (mut state, _, port, _, trader) = crossing();
    unlock(&mut state.world_mut(&mut DeltaLog::new()));
    let mut sim = checkpoint(&state);
    send(&mut sim, trader, port);
    let mut state = sim.snapshot();
    let turn = state.turn();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    w.set_turn(turn + 1);
    let balance = MovementPoints::from_whole(2);
    w.edit_unit(trader, |u| u.movement = balance);

    let mut recorded = checkpoint(&state);
    recorded.external_ai = true;
    let mut uninterrupted = checkpoint(&state);
    uninterrupted.external_ai = true;
    assert_eq!(recorded.next_recorded_trader(), Some((trader, balance)));
    let u = recorded.state().units().get(trader).unwrap();
    assert_eq!((u.plot, u.movement), (row(39), MovementPoints::ZERO));
    recorded.finish_recorded_orders();
    uninterrupted.finish_recorded_orders();
    assert_eq!(recorded.state(), uninterrupted.state());
    recorded.finish_activation(ROME, &mut Vec::new());
    uninterrupted.finish_activation(ROME, &mut Vec::new());
    assert_eq!(recorded.state(), uninterrupted.state());
}

#[cfg(feature = "native-replay")]
#[test]
fn final_trader_arrival_keeps_the_route_until_finish_moves_returns() {
    use c6_core::MovementPoints;

    let (mut state, _, port, _, trader) = crossing();
    unlock(&mut state.world_mut(&mut DeltaLog::new()));
    let mut sim = checkpoint(&state);
    send(&mut sim, trader, port);
    let mut state = sim.snapshot();
    let turn = state.turn();
    let mut log = DeltaLog::new();
    let mut w = state.world_mut(&mut log);
    // Dispatch has taken the first of 34 steps. Stop one tile from home.
    for elapsed in 1..33 {
        w.set_turn(turn + elapsed);
        trade::settle_routes(sim.rules(), &mut w, ROME);
    }
    w.set_turn(turn + 33);
    let balance = MovementPoints::from_whole(2);
    w.edit_unit(trader, |u| u.movement = balance);

    let mut recorded = checkpoint(&state);
    recorded.external_ai = true;
    let mut uninterrupted = checkpoint(&state);
    uninterrupted.external_ai = true;
    assert_eq!(recorded.next_recorded_trader(), Some((trader, balance)));
    let s = recorded.state();
    let u = s.units().get(trader).unwrap();
    assert_eq!((u.plot, u.movement), (row(37), MovementPoints::ZERO));
    assert!(trade::is_active_trader(s, trader));
    assert!(
        !s.cities()
            .get(port)
            .unwrap()
            .trading_posts
            .contains(ROME.index())
    );
    recorded.finish_recorded_orders();
    uninterrupted.finish_recorded_orders();
    assert_eq!(recorded.state(), uninterrupted.state());
    assert!(recorded.state().trade_routes().is_empty());
    assert!(
        recorded
            .state()
            .cities()
            .get(port)
            .unwrap()
            .trading_posts
            .contains(ROME.index())
    );
}
