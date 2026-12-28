use super::*;
use c6_ai::NpcDriver;

use c6_state::{ProductionItem, ProductionOrder};

const MINOR: &[PlayerKind] = &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState];

fn activate(w: &mut WorldMut<'_>, capacity: u8) {
    let i = stock_rules().1;
    w.set_active_player(C);
    w.set_met(A, C);
    w.set_met(B, C);
    let corridor: Vec<_> = (1..=22)
        .map(|x| {
            let p = plot(x);
            (
                p,
                c6_sim::visibility::snapshot_plot_for_player(stock_rules().0, w.state(), C, p),
            )
        })
        .collect();
    w.update_player_sight(C, |player, _, _| {
        for &(p, m) in &corridor {
            player.discovered.insert(p.index());
            player.remembered[p.index()] = m;
        }
    });
    let mut p = w.player_mut(C).unwrap();
    p.set_current_tech(Some(i.rocketry));
    p.insert_civic(i.c_foreign_trade);
    p.set_current_civic(Some(i.c_early_empire));
    p.set_trade_capacity(capacity);
}

fn choose(sim: &Simulator, ai: &mut NpcDriver) -> Command {
    let decision = ai.decide_from_view(&PlayerView::from_simulator(sim, C).unwrap());
    assert!(decision.draws().is_empty(), "{decision:?}");
    decision.command().clone()
}

fn edit(sim: &Simulator, elapsed: u32, update: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    let mut s = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = s.world_mut(&mut log);
    w.set_turn(sim.state().turn() + elapsed);
    update(&mut w);
    let mut rt = SimRuntime::rebuild(w.state());
    c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
    Simulator::from_snapshot(s).with_runtime_verification(true)
}

#[test]
fn trader_training_eligibility_counts_current_orders_only_and_excludes_free_cities() {
    use PlayerKind::*;
    let ids = stock_rules().1;
    let item = ProductionItem::Unit(ids.trader);
    for kind in [Major, CityState, FreeCities] {
        let (sim, (one, two)) = scenario(&[Major, Major, kind], |w| {
            found(w, A, 1);
            found(w, B, 22);
            let one = found(w, C, 7);
            let two = found(w, C, 15);
            activate(w, 1);
            w.edit_city(one, |c| {
                c.queue = vec![ProductionOrder {
                    item,
                    cost: 4000,
                    progress: 0,
                    fraction: 0,
                }]
            });
            (one, two)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(v.production_cost(one, item).is_some(), kind != FreeCities);
        assert!(v.production_cost(two, item).is_none());
        let sim = edit(&sim, 0, |w| {
            w.edit_city(one, |c| {
                c.queue.insert(
                    0,
                    ProductionOrder {
                        item: ProductionItem::Unit(ids.warrior),
                        cost: 4000,
                        progress: 0,
                        fraction: 0,
                    },
                )
            });
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(v.production_cost(two, item).is_some(), kind != FreeCities);
    }
}

#[test]
fn restored_trader_revalidates_capacity_before_second_dispatch() {
    let ids = stock_rules().1;
    let (mut sim, (a, b, east, west)) = scenario(MINOR, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let west = found(w, C, 9);
        let east = found(w, C, 15);
        activate(w, 2);
        spawn(w, C, ids.warrior, 3);
        spawn(w, C, ids.warrior, 20);
        (
            spawn(w, C, ids.trader, 9),
            spawn(w, C, ids.trader, 15),
            east,
            west,
        )
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    // Both domestic endpoints yield two weighted points. The missing road triples that bid, beating an international origin with no post.
    assert_eq!(
        cmd,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader: a,
            destination: east
        })
    );
    sim.execute(C, cmd).unwrap();
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
    );
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader: b,
            destination: west
        })
    );
    let limited = edit(&sim, 0, |w| w.player_mut(C).unwrap().set_trade_capacity(1));
    assert!(!matches!(
        choose(&limited, &mut restored),
        Command::Unit(UnitOrder::EstablishTradeRoute { .. })
    ));
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().trade_routes().iter().count(), 2);
}
#[test]
fn last_seen_city_can_be_targeted_but_its_hidden_successor_cannot() {
    let ids = stock_rules().1;
    let (sim, (city, scout, trader)) = scenario(MINOR, |w| {
        let city = found(w, A, 2);
        found(w, B, 21);
        found(w, C, 9);
        activate(w, 0);
        (
            city,
            spawn(w, C, ids.warrior, 3),
            spawn(w, C, ids.trader, 9),
        )
    });
    let mut ai = NpcDriver::new();
    let _ = choose(&sim, &mut ai);
    let hidden = edit(&sim, 1, |w| {
        w.remove_unit(scout);
        w.player_mut(C).unwrap().set_trade_capacity(1);
    });
    let mut live = ai.clone();
    assert_eq!(
        choose(&hidden, &mut live),
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: city
        })
    );
    for raze in [false, true] {
        let changed = edit(&hidden, 0, |w| {
            if raze {
                w.remove_city(city);
            } else {
                w.transfer_city(city, B);
            }
        });
        let v = PlayerView::from_simulator(&changed, C).unwrap();
        assert!(!v.is_visible(plot(2)));
        assert!(!v.legal_trade_destinations(trader).contains(&city));
        assert!(!v.can_send_trader_to(trader, city, A, plot(2), &[]));
        assert!(!v.can_send_trader_to(trader, city, B, plot(2), &[]));
        assert!(!matches!(
            choose(&changed, &mut ai.clone()),
            Command::Unit(UnitOrder::EstablishTradeRoute { .. })
        ));
    }
}

fn counts(ai: &NpcDriver) -> (usize, usize) {
    let record = serde_json::to_value(&ai.state().seats[C.index()].savings).unwrap();
    let row = &record["trade"]["origins"][0];
    (
        row["paths"].as_array().unwrap().len(),
        row["failed"].as_array().unwrap().len(),
    )
}
#[test]
fn initial_sweep_checks_all_then_adds_two_and_clears_failed_paths_on_an_idle_pass() {
    let ids = stock_rules().1;
    let (sim, ()) = scenario(MINOR, |w| {
        found(w, C, 2);
        for x in [6, 10, 14] {
            found(w, A, x);
        }
        for x in [18, 22] {
            found(w, B, x);
        }
        activate(w, 0);
        spawn(w, C, ids.warrior, 7);
    });
    let mut ai = NpcDriver::new();
    let _ = choose(&sim, &mut ai);
    assert_eq!(counts(&ai), (1, 0));
    let all = edit(&sim, 1, |w| {
        for x in [10, 14, 18, 22] {
            spawn(w, C, ids.warrior, x + 1);
        }
    });
    let mut first = NpcDriver::new();
    let _ = choose(&all, &mut first);
    assert_eq!(counts(&first), (3, 0));
    for (delta, expected) in [(0, (3, 0)), (1, (3, 2)), (2, (3, 0)), (3, (3, 2))] {
        let current = edit(&all, delta, |_| {});
        let _ = choose(&current, &mut ai);
        assert_eq!(counts(&ai), expected);
    }
}

#[test]
fn unrevealed_corridor_blocks_planning_and_hidden_improvements_do_not_change_its_quote() {
    let i = stock_rules().1;
    let (sim, (origin, destination, trader)) = scenario(MINOR, |w| {
        let destination = found(w, A, 2);
        found(w, B, 21);
        let origin = found(w, C, 13);
        w.set_active_player(C);
        w.set_met(A, C);
        w.player_mut(C).unwrap().set_trade_capacity(1);
        spawn(w, C, i.warrior, 3);
        (origin, destination, spawn(w, C, i.trader, 13))
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.is_visible(plot(2)));
    assert!(!v.is_discovered(plot(8)));
    assert!(v.trade_offer(origin, destination, &[]).is_none());
    assert!(!v.legal_trade_destinations(trader).contains(&destination));
    // The native minor command itself does not require a revealed path.
    sim.validate(
        C,
        &Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination,
        }),
    )
    .unwrap();
    let known = edit(&sim, 0, |w| activate(w, 1));
    let quote = |sim: &Simulator| {
        PlayerView::from_simulator(sim, C)
            .unwrap()
            .trade_offer(origin, destination, &[])
            .unwrap()
            .dispatched
    };
    let changed = edit(&known, 0, |w| {
        w.set_route(plot(8), c6_core::RouteTier::Railroad)
    });
    assert_eq!(quote(&known), quote(&changed));
    let observed = edit(&changed, 0, |w| {
        spawn(w, C, i.warrior, 7);
    });
    let view = PlayerView::from_simulator(&observed, C).unwrap();
    assert!(view.is_visible(plot(8)));
    assert!(quote(&observed).gold > quote(&known).gold);
}

#[test]
fn sanction_blocks_a_new_minor_route_to_a_major() {
    use c6_state::congress::{Resolution, Target};
    let (sim, (trader, city)) = scenario(MINOR, |w| {
        let city = found(w, A, 2);
        found(w, B, 21);
        found(w, C, 8);
        activate(w, 1);
        spawn(w, C, stock_rules().1.warrior, 3);
        (spawn(w, C, stock_rules().1.trader, 8), city)
    });
    let restricted = edit(&sim, 0, |w| {
        w.edit_congress(|c| {
            c.resolutions.push(Resolution {
                target: Target::Trade(A),
                support: false,
            })
        })
    });
    let send = Command::Unit(UnitOrder::EstablishTradeRoute {
        trader,
        destination: city,
    });
    assert_eq!(choose(&sim, &mut NpcDriver::new()), send);
    assert_ne!(choose(&restricted, &mut NpcDriver::new()), send);
    assert!(restricted.validate(C, &send).is_err());
}

#[test]
fn stale_portal_keeps_the_observed_quote_but_dispatch_rechecks_the_live_leg() {
    let ids = stock_rules().1;
    let (mut sim, (origin, dest, t)) = scenario(MINOR, |w| {
        for i in 0..192 {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
        for x in (1..=5).chain(12..=22) {
            w.set_terrain(plot(x), Terrain::Grassland, false);
        }
        for x in [6, 11] {
            w.set_improvement(plot(x), ids.mountain_tunnel);
        }
        let dest = found(w, A, 16);
        found(w, B, 22);
        let origin = found(w, C, 2);
        spawn(w, C, ids.warrior, 15);
        let t = spawn(w, C, ids.trader, 2);
        activate(w, 1);
        (origin, dest, t)
    });
    let mut stale = edit(&sim, 0, |w| w.set_improvement_pillaged(plot(11), true));
    let quote = |s: &Simulator| {
        let v = PlayerView::from_simulator(s, C).unwrap();
        assert!(!v.is_visible(plot(11)));
        let o = v.trade_offer(origin, dest, &[]).unwrap();
        (o.forecast, o.dispatched, o.received, o.connected_by_road)
    };
    assert_eq!(quote(&sim), quote(&stale));
    let cmd = Command::Unit(UnitOrder::EstablishTradeRoute {
        trader: t,
        destination: dest,
    });
    let mut ai = NpcDriver::new();
    assert_eq!(choose(&sim, &mut ai), cmd);
    sim.execute(C, cmd.clone()).unwrap();
    assert_eq!(
        sim.state().trade_routes().iter().next().unwrap().1.path,
        [2, 3, 4, 5, 12, 13, 14, 15, 16].map(plot)
    );
    assert!(stale.validate(C, &cmd).is_err());
    let mut blocked = NpcDriver::new();
    for _ in 0..32 {
        let step = choose(&stale, &mut blocked);
        assert_ne!(step, cmd);
        stale.execute(C, step).unwrap();
        if stale.state().active_player() != C {
            return;
        }
    }
    panic!("unavailable trade route stalled the minor activation");
}

#[test]
fn fog_retains_the_installed_rail_tier_for_path_cost_only() {
    let ids = stock_rules().1;
    let (sim, (origin, dest)) = scenario(MINOR, |w| {
        let dest = found(w, A, 8);
        found(w, B, 22);
        let origin = found(w, C, 2);
        spawn(w, C, ids.warrior, 9);
        for x in 3..=8 {
            let p = plot(x + 24);
            w.set_route(p, c6_core::RouteTier::Railroad);
            w.set_route_pillaged(p, x != 3);
            let m = c6_sim::visibility::snapshot_plot_for_player(stock_rules().0, w.state(), C, p);
            w.remember_plot(C, p, m);
        }
        activate(w, 1);
        (origin, dest)
    });
    let bytes = serde_json::to_vec(&sim.snapshot()).unwrap();
    let reload = Simulator::from_snapshot(serde_json::from_slice(&bytes).unwrap());
    let repaired = edit(&reload, 0, |w| w.set_route_pillaged(plot(29), false));
    for s in [&sim, &reload, &repaired] {
        let v = PlayerView::from_simulator(s, C).unwrap();
        assert!(!v.is_visible(plot(29)));
        let m = v.remembered_plot(plot(29)).unwrap();
        assert_eq!(m.route, c6_core::RouteTier::None);
        assert_eq!(m.route_tier(), c6_core::RouteTier::Railroad);
        // The eight-plot detour has one usable rail for 2/8 more gold.
        let offer = v.trade_offer(origin, dest, &[]).unwrap();
        assert_eq!(offer.dispatched.gold - offer.forecast.gold, 75);
    }
}

#[test]
fn equal_foreign_offers_follow_observation_order_not_city_creation() {
    let ids = stock_rules().1;
    let (sim, (first, trader)) = scenario(MINOR, |w| {
        found(w, A, 21);
        let first = found(w, B, 3);
        found(w, C, 12);
        activate(w, 1);
        spawn(w, C, ids.warrior, 20);
        spawn(w, C, ids.warrior, 4);
        (first, spawn(w, C, ids.trader, 12))
    });
    assert_eq!(
        choose(&sim, &mut NpcDriver::new()),
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: first
        })
    );
}

#[test]
fn deferred_foreign_path_uses_saved_visible_terms_after_scout_leaves() {
    let ids = stock_rules().1;
    let (sim, (target, origin, trader)) = scenario(MINOR, |w| {
        // The rightmost city has the earliest ID, but is the third new
        // destination when all three are revealed together.
        let target = found(w, B, 21);
        let old = found(w, A, 7);
        found(w, A, 2);
        found(w, A, 17);
        let origin = found(w, C, 12);
        w.edit_city(old, |c| {
            c.trading_posts.insert(C.index());
        });
        activate(w, 0);
        spawn(w, C, ids.warrior, 6);
        (target, origin, spawn(w, C, ids.trader, 12))
    });
    let mut ai = NpcDriver::new();
    let _ = choose(&sim, &mut ai);
    assert_eq!(counts(&ai), (1, 0));
    let mut scout = UnitId::NONE;
    let visible = edit(&sim, 1, |w| {
        spawn(w, C, ids.warrior, 3);
        spawn(w, C, ids.warrior, 16);
        scout = spawn(w, C, ids.warrior, 22);
    });
    let _ = choose(&visible, &mut ai);
    assert_eq!(counts(&ai), (3, 0));
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
    );
    let hidden = edit(&visible, 1, |w| {
        w.remove_unit(scout);
        w.player_mut(C).unwrap().set_trade_capacity(1);
    });
    let v = PlayerView::from_simulator(&hidden, C).unwrap();
    assert!(v.foreign_market(origin, target).is_none());
    assert!(v.trade_offer(origin, target, &[]).is_none());
    let expected = Command::Unit(UnitOrder::EstablishTradeRoute {
        trader,
        destination: target,
    });
    // A concealed post changes the live market, but not the last quote.
    let changed = edit(&hidden, 0, |w| {
        w.edit_city(target, |c| {
            c.trading_posts.insert(C.index());
        })
    });
    assert_eq!(choose(&hidden, &mut ai), expected);
    assert_eq!(choose(&changed, &mut restored), expected);
    assert_eq!(counts(&ai), (4, 0));
    assert_eq!(counts(&restored), (4, 0));
}

#[test]
fn saved_forward_road_changes_domestic_priority_after_a_failed_observed_refresh() {
    use c6_core::RouteTier;
    let ids = stock_rules().1;
    let (sim, (origin, home, foreign, trader)) = scenario(MINOR, |w| {
        let foreign = found(w, A, 2);
        let origin = found(w, C, 9);
        let home = found(w, C, 21);
        for x in 9..=21 {
            w.set_route(plot(x), RouteTier::Ancient);
        }
        w.remember_itinerary(origin, home, (9..=21).map(plot).collect());
        activate(w, 0);
        spawn(w, C, ids.warrior, 3);
        (origin, home, foreign, spawn(w, C, ids.trader, 9))
    });
    let mut ai = NpcDriver::new();
    let _ = choose(&sim, &mut ai);
    let saved = serde_json::to_vec(ai.state()).unwrap();
    for gap in [false, true] {
        let blocked = edit(&sim, 1, |w| {
            for row in 0..8 {
                w.set_terrain(PlotId::new(row * 24 + 15), Terrain::Mountain, false);
            }
            if gap {
                w.set_route(plot(16), RouteTier::None);
            } else {
                w.set_route_pillaged(plot(16), true);
            }
            activate(w, 1);
        });
        let v = PlayerView::from_simulator(&blocked, C).unwrap();
        // A fresh route cannot cross, but the prior observed path is
        // still available. CheckRoadAlongPath uses the installed tier.
        assert!(v.trade_offer(origin, home, &[]).is_none());
        let mut restored = NpcDriver::from_state(serde_json::from_slice(&saved).unwrap());
        let command = choose(&blocked, &mut restored);
        assert_eq!(
            command,
            Command::Unit(UnitOrder::EstablishTradeRoute {
                trader,
                destination: if gap { home } else { foreign }
            })
        );
        blocked.validate(C, &command).unwrap();
    }
}

#[test]
fn replacement_trader_in_the_first_slot_dispatches_before_an_older_recruit() {
    let ids = stock_rules().1;
    let (sim, (first, second, dest)) = scenario(MINOR, |w| {
        let dest = found(w, A, 2);
        found(w, B, 21);
        found(w, C, 9);
        activate(w, 1);
        spawn(w, C, ids.warrior, 3);
        let retired = spawn(w, C, ids.trader, 9);
        let second = spawn(w, C, ids.trader, 9);
        w.remove_unit(retired);
        (spawn(w, C, ids.trader, 9), second, dest)
    });
    assert!(second < first);
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader: first,
            destination: dest
        })
    );
}

#[test]
fn trader_recruits_are_fixed_across_replacement_and_recheck_next_turn() {
    let ids = stock_rules().1;
    let (mut sim, (first, later)) = scenario(MINOR, |w| {
        found(w, A, 2);
        found(w, B, 21);
        found(w, C, 9);
        found(w, C, 15);
        activate(w, 2);
        (spawn(w, C, ids.trader, 9), spawn(w, C, ids.trader, 15))
    });
    let mut ai = NpcDriver::new();
    let start = choose(&sim, &mut ai);
    assert!(
        matches!(start,Command::Unit(UnitOrder::EstablishTradeRoute{trader,..}) if trader==first)
    );
    sim.execute(C, start).unwrap();
    let mut replacement = UnitId::NONE;
    let changed = edit(&sim, 0, |w| {
        w.remove_unit(later);
        replacement = spawn(w, C, ids.trader, 15);
    });
    let mut cold = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let command = choose(&changed, &mut ai);
    assert_eq!(command, choose(&changed, &mut cold));
    assert!(!matches!(
        command,
        Command::Unit(UnitOrder::EstablishTradeRoute { .. })
    ));
    let resumed = edit(&changed, 1, |_| {});
    assert!(
        matches!(choose(&resumed,&mut cold),Command::Unit(UnitOrder::EstablishTradeRoute{trader,..}) if trader==replacement)
    );
}

#[test]
fn recalled_minor_trader_waits_for_movement_and_reconnects_from_the_new_capital() {
    let ids = stock_rules().1;
    let (sim, (lost, home, target, trader)) = scenario(MINOR, |w| {
        found(w, A, 1);
        let target = found(w, B, 21);
        let lost = found(w, C, 8);
        let home = found(w, C, 14);
        activate(w, 1);
        spawn(w, C, ids.warrior, 20);
        let trader = spawn(w, C, ids.trader, 8);
        w.add_trade_route(c6_state::TradeRoute {
            owner: C,
            origin: lost,
            destination: home,
            trader_unit: trader,
            path: (8..=14).map(plot).collect(),
            started_turn: 1,
            turns_remaining: 20,
        });
        (lost, home, target, trader)
    });
    let mut ai = NpcDriver::new();
    let recalled = edit(&sim, 0, |w| {
        w.transfer_city(lost, A);
        w.set_war(C, A, true);
    });
    let v = PlayerView::from_simulator(&recalled, C).unwrap();
    assert_eq!(v.player().capital, home);
    assert_eq!(v.own_unit(trader).unwrap().plot, plot(14));
    assert!(v.idle_trader_origin(trader).is_none());
    assert!(!matches!(
        choose(&recalled, &mut ai),
        Command::Unit(UnitOrder::EstablishTradeRoute { .. })
    ));
    let mut cold = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let mut ready = edit(&recalled, 1, |w| {
        w.edit_unit(trader, |u| u.movement = u.movement_start)
    });
    let cmd = choose(&ready, &mut cold);
    assert_eq!(cmd, choose(&ready, &mut ai));
    assert_eq!(
        cmd,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination: target
        })
    );
    ready.execute(C, cmd).unwrap();
}

#[test]
fn off_center_idle_recruit_uses_the_city_it_reaches_before_dispatch() {
    let i = stock_rules().1;
    let (mut sim, (first, later, west)) = scenario(MINOR, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let west = found(w, C, 9);
        found(w, C, 15);
        activate(w, 2);
        (spawn(w, C, i.trader, 9), spawn(w, C, i.trader, 14), west)
    });
    let mut ai = NpcDriver::new();
    let start = choose(&sim, &mut ai);
    assert!(
        matches!(start,Command::Unit(UnitOrder::EstablishTradeRoute{trader,..}) if trader==first)
    );
    sim.execute(C, start).unwrap();
    let mut arrived = edit(&sim, 0, |w| w.move_unit(later, plot(15)));
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let cmd = choose(&arrived, &mut ai);
    assert_eq!(choose(&arrived, &mut restored), cmd);
    assert_eq!(
        cmd,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader: later,
            destination: west
        })
    );
    arrived.execute(C, cmd).unwrap();
}
