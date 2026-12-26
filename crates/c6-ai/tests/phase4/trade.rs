use super::*;
use c6_core::RouteTier;
use c6_state::{ProductionItem, ProductionOrder};

fn setup(w: &mut WorldMut<'_>, end: u32) -> (CityId, CityId, UnitId) {
    let (rules, ids) = stock_rules();
    let start = found(w, A, 2);
    let dest = found(w, B, end);
    w.set_met(A, B);
    for (owner, city) in [(A, start), (B, dest)] {
        w.update_player_sight(owner, |p, b, _| {
            for i in 0..b.plot_count() {
                p.discovered.insert(i);
            }
        });
        w.edit_city(city, |c| {
            c.queue.push(ProductionOrder {
                item: ProductionItem::Unit(ids.warrior),
                cost: 100_000,
                progress: 0,
            })
        });
        let mut p = w.player_mut(owner).unwrap();
        p.trade_capacity = 2;
        p.current_tech = Some(ids.rocketry);
        p.current_civic = Some(rules.civics.last().unwrap().kind);
    }
    (start, dest, spawn(w, A, ids.trader, 2))
}

fn send(sim: &mut Simulator, trader: UnitId, destination: CityId) {
    sim.execute(
        A,
        Command::EstablishTradeRoute {
            trader,
            destination,
        },
    )
    .unwrap();
}

#[test]
fn itinerary_survives_reload_and_expires_only_after_return_home() {
    let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 8));
    send(&mut sim, trader, dest);
    assert_eq!(sim.state().board().route(plot(3)), RouteTier::Ancient);
    assert_eq!(sim.state().board().route(plot(4)), RouteTier::None);
    assert!(
        sim.execute(
            A,
            Command::MoveTo {
                unit: trader,
                destination: plot(4)
            }
        )
        .is_err()
    );
    for step in 1..=24u32 {
        if step == 9 {
            let save = serde_json::to_vec(sim.state()).unwrap();
            sim = Simulator::from_snapshot(serde_json::from_slice(&save).unwrap())
                .with_runtime_verification(true);
        }
        let u = sim.state().units().get(trader).unwrap();
        assert_eq!(u.plot, plot(8 - 6u32.abs_diff(step % 12)), "step {step}");
        assert!(u.movement.is_zero());
        for city in [start, dest] {
            assert_eq!(
                sim.state()
                    .cities()
                    .get(city)
                    .unwrap()
                    .trading_posts
                    .contains(A.index()),
                step == 24
            );
        }
        if step == 24 {
            break;
        }
        let r = sim.state().trade_routes().iter().next().unwrap().1;
        assert_eq!(r.turns_remaining, 24 - step as u16);
        sim.execute(A, Command::EndTurn).unwrap();
        sim.execute(B, Command::EndTurn).unwrap();
    }
    assert!(sim.state().trade_routes().is_empty());
}

#[test]
fn war_recalls_the_trader_without_establishing_posts() {
    let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 8));
    send(&mut sim, trader, dest);
    sim.execute(A, Command::DeclareWar { target: B }).unwrap();
    assert_eq!(sim.state().units().get(trader).unwrap().plot, plot(2));
    assert!(sim.state().trade_routes().is_empty());
    for city in [start, dest] {
        assert!(
            !sim.state()
                .cities()
                .get(city)
                .unwrap()
                .trading_posts
                .contains(A.index())
        );
    }
}

fn allowed(sim: &Simulator, trader: UnitId, destination: CityId) -> bool {
    let v = PlayerView::new(sim.rules(), sim.stock_ids(), sim.state(), sim.runtime(), A).unwrap();
    let shown = v.legal_trade_destinations(trader).contains(&destination);
    assert_eq!(
        shown,
        economy::trade::can_establish_route(sim.rules(), sim.state(), A, trader, destination)
            .is_ok()
    );
    shown
}

#[test]
fn land_range_counts_traversed_tiles_and_refills_at_own_posts() {
    for (end, post, detour, ok) in [
        (17, None, false, true),
        (17, None, true, false),
        (18, None, false, false),
        (18, Some(B), false, false),
        (18, Some(A), false, true),
    ] {
        let (sim, (_, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, end);
            if detour {
                w.set_terrain(plot(9), Terrain::Mountain, false);
            }
            if let Some(owner) = post {
                let mid = found(w, B, 10);
                w.edit_city(mid, |c| {
                    c.trading_posts.insert(owner.index());
                });
            }
            t
        });
        assert_eq!(
            allowed(&sim, trader, dest),
            ok,
            "end {end}, detour {detour}, post {post:?}"
        );
    }
}

#[test]
fn sea_legs_require_trader_embark_and_never_build_water_roads() {
    for unlocked in [false, true] {
        let (mut sim, (_, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, 21);
            for x in 3..21 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            if unlocked {
                let (rules, ids) = stock_rules();
                let tech = rules.unit(ids.trader).early_embark.unwrap();
                assert_eq!(rules.tech(tech).key, "celestial_navigation");
                w.player_mut(A).unwrap().techs.insert(tech.index());
            }
            t
        });
        assert_eq!(allowed(&sim, trader, dest), unlocked);
        if unlocked {
            send(&mut sim, trader, dest);
            assert!(sim.state().units().get(trader).unwrap().embarked);
            assert_eq!(sim.state().board().route(plot(3)), RouteTier::None);
        }
    }
}

#[test]
fn duplicate_outgoing_route_is_blocked_and_rail_is_preserved() {
    let (mut sim, ((_, dest, trader), second)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 8);
        w.set_route(plot(3), RouteTier::Railroad);
        (t, spawn(w, A, stock_rules().1.trader, 2))
    });
    assert!(allowed(&sim, second, dest));
    send(&mut sim, trader, dest);
    assert_eq!(sim.state().board().route(plot(3)), RouteTier::Railroad);
    assert!(!allowed(&sim, second, dest));
}
