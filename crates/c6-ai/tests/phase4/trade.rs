use super::*;
use c6_core::RouteTier;
use c6_core::{DistrictKind, ImprovementKind, TechKind, UnitKind};
use c6_sim::state::{ProductionItem, ProductionOrder};
use c6_sim::{DiplomacyOrder, MovementOrder, UnitOrder};

pub(super) fn setup(w: &mut WorldMut<'_>, end: u32) -> (CityId, CityId, UnitId) {
    let rules = stock_rules();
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
                item: ProductionItem::Unit(UnitKind::Warrior),
                cost: 100_000,
                progress: 0,
                fraction: 0,
            })
        });
        let mut p = w.player_mut(owner).unwrap();
        p.set_trade_capacity(2);
        p.set_current_tech(Some(TechKind::Rocketry));
        p.set_current_civic(Some(rules.civics.last().unwrap().kind));
    }
    (start, dest, spawn(w, A, UnitKind::Trader, 2))
}

pub(super) fn send(sim: &mut Simulator, trader: UnitId, destination: CityId) {
    sim.execute(
        A,
        Command::Unit(UnitOrder::EstablishTradeRoute {
            trader,
            destination,
        }),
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
            Command::Movement(MovementOrder::MoveTo {
                unit: trader,
                destination: plot(4)
            })
        )
        .is_err()
    );
    // Dispatch spends movement immediately. Subsequent steps wait for
    // the sender to close its turn, including the return that earns posts.
    for step in 1..=24u32 {
        if step > 1 {
            sim.execute(B, Command::EndTurn).unwrap();
            let u = sim.state().units().get(trader).unwrap();
            assert!(!u.movement.is_zero());
            assert_eq!(u.plot, plot(8 - 6u32.abs_diff((step - 1) % 12)));
            assert!(!allowed(&sim, trader, dest));
        }
        if step == 9 {
            let save = serde_json::to_vec(sim.state()).unwrap();
            sim = Simulator::from_snapshot(serde_json::from_slice(&save).unwrap())
                .with_runtime_verification(true);
        }
        let report = sim.execute(A, Command::EndTurn).unwrap();
        let posts = report
            .events
            .iter()
            .filter_map(|event| match event {
                c6_sim::GameEvent::TradingPostCreated(row) => {
                    Some((row.player, row.city, row.plot, row.immediate))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        if step == 24 {
            assert_eq!(
                posts,
                [(A, start, plot(2), false), (A, dest, plot(8), false)]
            );
        } else {
            assert!(posts.is_empty());
        }
        let u = sim.state().units().get(trader).unwrap();
        assert_eq!(
            sim.state()
                .cities()
                .get(dest)
                .unwrap()
                .foreign_routes_passing_through,
            u32::from(step != 24)
        );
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
    }
    assert!(sim.state().trade_routes().is_empty());
    assert!(sim.state().trade_itinerary(start, dest).is_some());
}

#[test]
fn war_recalls_the_trader_without_establishing_posts() {
    let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 8));
    send(&mut sim, trader, dest);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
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

pub(super) fn allowed(sim: &Simulator, trader: UnitId, destination: CityId) -> bool {
    let v = PlayerView::new(sim.world(), A).unwrap();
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
                let rules = stock_rules();
                let tech = rules.unit(UnitKind::Trader).early_embark.unwrap();
                assert_eq!(rules.tech(tech).key, "celestial_navigation");
                w.player_mut(A).unwrap().insert_tech(tech);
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
        (t, spawn(w, A, UnitKind::Trader, 2))
    });
    assert!(allowed(&sim, second, dest));
    send(&mut sim, trader, dest);
    assert_eq!(sim.state().board().route(plot(3)), RouteTier::Railroad);
    assert!(!allowed(&sim, second, dest));
}

fn income(sim: &Simulator, city: CityId) -> c6_core::Yields {
    economy::trade::city_trade_route_yields(sim.rules(), sim.state(), city)
}

#[test]
fn rail_ratio_uses_full_path_and_only_multiplies_district_gold() {
    let (mut sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 8);
        w.set_route(plot(2), RouteTier::Railroad);
        w.set_route(plot(3), RouteTier::Railroad);
        w.edit_city(t.1, |c| {
            c.trading_posts.insert(A.index());
        });
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::Cleopatra));
        t
    });
    // One rail tile after origin, seven total tiles. 2 / 7 = 73 / 256.
    // District 3, post 1, Cleopatra 4, and 3 * 73 / 256.
    let preview = economy::trade::route_yields(sim.rules(), sim.state(), origin, dest);
    assert_eq!(preview.gold, 885);
    send(&mut sim, trader, dest);
    assert_eq!(income(&sim, origin), preview);
}

#[test]
fn sea_and_portal_bonuses_are_capped_at_district_gold() {
    let rules = stock_rules();
    for water in [false, true] {
        let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, 12);
            for x in 3..12 {
                if water {
                    w.set_terrain(plot(x), Terrain::Coast, false);
                } else {
                    w.set_terrain(plot(x), Terrain::Mountain, false);
                }
            }
            if water {
                w.player_mut(A)
                    .unwrap()
                    .insert_tech(rules.unit(UnitKind::Trader).early_embark.unwrap());
            } else {
                for x in [3, 11] {
                    w.set_improvement(plot(x), ImprovementKind::MountainTunnel);
                }
            }
            t
        });
        send(&mut sim, trader, dest);
        if !water {
            assert_eq!(
                sim.state().trade_routes().iter().next().unwrap().1.path,
                [plot(2), plot(12)]
            );
        }
        assert_eq!(income(&sim, start).gold, 600);
    }
}

#[test]
fn completed_district_keeps_trade_yield_when_pillaged() {
    for (complete, expected) in [(false, 0), (true, 100)] {
        let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, 8);
            w.insert_district(c6_sim::state::District {
                id: c6_core::DistrictId::NONE,
                city: t.1,
                kind: DistrictKind::Campus,
                plot: plot(9),
                completed: complete,
                pillaged: true,
                hp: 0,
                max_hp: 0,
                outer_hp: 0,
                outer_max_hp: 0,
                construction_cost: 0,
                suspended_progress: 0,
                suspended_fraction: 0,
                repair_air_slots: 0,
                extra_regional_range: 0,
                extra_regional_production: 0,
                extra_regional_entertainment: 0,
                strikes_remaining: 0,
                last_damage_turn: None,
            });
            t
        });
        send(&mut sim, trader, dest);
        assert_eq!(income(&sim, start).science, expected);
    }
}

#[test]
fn roman_acquisition_builds_capital_road_and_pays_for_each_domestic_post_after_origin() {
    let (mut sim, ((start, dest, trader), mid)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::Trajan));
        let t = setup(w, 18);
        let mid = found(w, A, 10);
        (t, mid)
    });
    for city in [start, mid] {
        assert!(
            sim.state()
                .cities()
                .get(city)
                .unwrap()
                .trading_posts
                .contains(A.index())
        );
    }
    for x in 2..=10 {
        assert_eq!(sim.state().board().route(plot(x)), RouteTier::Ancient);
    }
    assert_eq!(sim.state().board().route(plot(11)), RouteTier::None);
    send(&mut sim, trader, dest);
    assert_eq!(income(&sim, start).gold, 400);
}

#[test]
fn mongolian_post_appears_on_dispatch_and_survives_recall() {
    let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::GenghisKhan));
        setup(w, 8)
    });
    let visibility = |sim: &Simulator| {
        PlayerView::from_simulator(sim, A)
            .unwrap()
            .diplomatic_visibility(B)
    };
    assert_eq!(visibility(&sim), Some(0));
    let report = sim
        .execute(
            A,
            Command::Unit(UnitOrder::EstablishTradeRoute {
                trader,
                destination: dest,
            }),
        )
        .unwrap();
    let mut posts = report.events.iter().filter_map(|event| match event {
        c6_sim::GameEvent::TradingPostCreated(row) => {
            Some((row.player, row.city, row.plot, row.immediate))
        }
        _ => None,
    });
    assert_eq!(posts.next(), Some((A, dest, plot(8), true)));
    assert_eq!(posts.next(), None);
    assert_eq!(income(&sim, start).gold, 400);
    assert_eq!(visibility(&sim), Some(2));
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    // War recalls the Trader but the inactive destination post still
    // supplies Mongolian intelligence.
    assert_eq!(visibility(&sim), Some(1));
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 5);
    assert!(
        sim.state()
            .cities()
            .get(dest)
            .unwrap()
            .trading_posts
            .contains(A.index())
    );
    assert!(
        !sim.state()
            .cities()
            .get(start)
            .unwrap()
            .trading_posts
            .contains(A.index())
    );
}

#[test]
fn cree_claims_only_unowned_tiles_in_range_and_counts_destination_improvements_for_each_endpoint() {
    let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        for owner in [A, B] {
            w.player_mut(owner)
                .unwrap()
                .set_leader(Some(c6_rules::Leader::Poundmaker));
        }
        let t = setup(w, 12);
        w.set_improvement(plot(11), ImprovementKind::Camp);
        w.set_improvement(plot(13), ImprovementKind::Pasture);
        w.claim_plot_for_city(t.1, plot(4));
        t
    });
    send(&mut sim, trader, dest);
    assert_eq!(income(&sim, start).food, 200);
    assert_eq!(income(&sim, dest).gold, 200);
    assert_eq!(sim.state().board().owner(plot(5)), None);
    for _ in 0..3 {
        sim.execute(A, Command::EndTurn).unwrap();
        sim.execute(B, Command::EndTurn).unwrap();
    }
    assert_eq!(sim.state().board().city_owner(plot(4)), Some(dest));
    assert_eq!(sim.state().board().city_owner(plot(5)), Some(start));
    assert_eq!(sim.state().board().owner(plot(6)), None);
}

#[test]
fn pottery_and_capital_grant_one_cree_trader_in_either_order() {
    let rules = stock_rules();
    for capital_first in [true, false] {
        let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
            w.player_mut(A)
                .unwrap()
                .set_leader(Some(c6_rules::Leader::Poundmaker));
            let first = capital_first.then(|| found(w, A, 2));
            w.player_mut(A)
                .unwrap()
                .set_current_tech(Some(TechKind::Pottery));
            assert_eq!(
                c6_sim::progression::credit_science(w, A, 10000),
                Some(TechKind::Pottery)
            );
            assert_eq!(
                economy::trade::trade_capacity(rules, w.state(), A),
                usize::from(capital_first)
            );
            let city = first.unwrap_or_else(|| found(w, A, 2));
            found(w, A, 8);
            city
        });
        let p = sim.state().players().get(A).unwrap();
        assert_eq!(p.capital, city);
        assert_eq!(economy::trade::trade_capacity(rules, sim.state(), A), 1);
        let plots: Vec<_> = sim
            .state()
            .units()
            .iter()
            .filter(|(_, u)| u.owner == A && u.kind == UnitKind::Trader)
            .map(|(_, u)| u.plot)
            .collect();
        assert_eq!(plots, [plot(2)]);
    }
}

#[test]
fn eurekas_and_inspirations_use_active_count_across_war_and_restart() {
    let (mut sim, (targets, traders)) = scenario(&[PlayerKind::Major; 3], |w| {
        let (_, foreign, first) = setup(w, 6);
        // The wartime detour around the enemy city exceeds the initial land range.
        let targets = [
            foreign,
            found(w, A, 9),
            found(w, A, 12),
            found(w, A, 15),
            found(w, A, 17),
        ];
        found(w, C, 22);
        w.edit_city(targets[1], |c| {
            c.trading_posts.insert(A.index());
        });
        w.player_mut(A).unwrap().set_trade_capacity(4);
        let traders: [_; 5] = std::array::from_fn(|i| {
            if i == 0 {
                first
            } else {
                spawn(w, A, UnitKind::Trader, 2)
            }
        });
        (targets, traders)
    });
    for (i, (trader, dest)) in traders.into_iter().zip(targets).enumerate() {
        send(&mut sim, trader, dest);
        let p = sim.state().players().get(A).unwrap();
        assert!(p.tech_boosts.contains(TechKind::Currency.index()));
        assert_eq!(
            p.civic_boosts
                .contains(c6_core::CivicKind::MedievalFaires.index()),
            i == 4
        );
        if i == 0 {
            sim.execute(
                A,
                Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
            )
            .unwrap();
        }
    }
}

#[path = "trade/policies.rs"]
mod policies;

#[test]
fn reform_the_coinage_separates_route_completion_from_golden_income_and_protection() {
    let r = stock_rules();
    let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 8);
        w.edit_age(A, |p| {
            p.dedications
                .insert(c6_rules::Dedication::ReformTheCoinage as usize);
        });
        economy::complete_item(
            w,
            t.1,
            ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: plot(9),
            },
        );
        t
    });
    send(&mut sim, trader, dest);
    let mut golden = sim.snapshot();
    golden
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_age(A, |p| p.age = c6_rules::Age::Golden);
    let golden = Simulator::from_snapshot(golden);
    assert_eq!(income(&golden, start).gold - income(&sim, start).gold, 300);
    assert!(c6_sim::modifiers::has_ability(
        r,
        golden.state(),
        golden.state().units().get(trader).unwrap(),
        c6_rules::RuleFlag::TradePlunderImmunity
    ));
    for _ in 0..24 {
        assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 0);
        sim.execute(A, Command::EndTurn).unwrap();
        sim.execute(B, Command::EndTurn).unwrap();
    }
    assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, 6); // Quest plus the first worldwide network of posts.
}

#[test]
fn trade_uses_both_target_coordinates_for_danger_and_keeps_impassable_wonders_blocked() {
    let r = stock_rules();
    for (name, row, x, expected) in [
        ("Bermuda Triangle", 3, 4, true),
        ("Bermuda Triangle", 4, 6, true),
        ("Bermuda Triangle", 4, 4, false),
        ("Galápagos Islands", 3, 4, false),
        ("Hạ Long Bay", 4, 4, true),
    ] {
        let (sim, (_, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let result = setup(w, 6);
            w.player_mut(A)
                .unwrap()
                .insert_tech(r.unit(UnitKind::Trader).early_embark.unwrap());
            for i in 0..192 {
                let p = PlotId::new(i);
                if p != plot(2) && p != plot(6) {
                    w.set_terrain(p, Terrain::Mountain, false);
                }
            }
            for col in 3..=if row == 4 { 6 } else { 5 } {
                w.set_terrain(PlotId::new(24 * row + col), Terrain::Coast, false);
            }
            let p = PlotId::new(24 * row + x);
            let k = r
                .natural_wonders
                .iter()
                .position(|d| d.name == name)
                .unwrap();
            if r.natural_wonders[k].site.danger > 0 {
                w.set_terrain(p, Terrain::Ocean, false);
            }
            w.set_natural_wonder(p, c6_core::NaturalWonderKind::new(k as u16));
            result
        });
        assert_eq!(
            allowed(&sim, trader, dest),
            expected,
            "{name} x{x} row{row}"
        );
    }
}

#[test]
fn passable_rough_wonder_terrain_affects_the_trade_itinerary_before_road_construction() {
    let r = stock_rules();
    for name in ["Pantanal", "Gobustan", "Chocolate Hills", "Ubsunur Hollow"] {
        let (mut sim, (_, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let result = setup(w, 6);
            let k = r
                .natural_wonders
                .iter()
                .position(|d| d.name == name)
                .unwrap();
            for x in 3..6 {
                w.set_natural_wonder(plot(x), c6_core::NaturalWonderKind::new(k as u16));
            }
            result
        });
        send(&mut sim, trader, dest);
        let path = &sim.state().trade_routes().iter().next().unwrap().1.path;
        assert_eq!(path.len(), 6, "{name}: {path:?}");
        assert!(
            path.iter()
                .all(|&p| sim.state().board().natural_wonder(p).is_none())
        );
    }
}

#[test]
fn pillaged_rail_guides_pathfinding_but_does_not_add_transport_income() {
    for pillaged in [false, true] {
        let (mut sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let result = setup(w, 6);
            for x in 3..=6 {
                let p = PlotId::new(24 * 4 + x);
                w.set_route(p, RouteTier::Railroad);
                w.set_route_pillaged(p, pillaged);
            }
            result
        });
        send(&mut sim, trader, dest);
        let first = PlotId::new(24 * 4 + 3);
        assert_eq!(sim.state().units().get(trader).unwrap().plot, first);
        assert_eq!(sim.state().board().is_route_pillaged(first), pillaged);
        assert_eq!(income(&sim, origin).gold, if pillaged { 300 } else { 600 });
    }
}

#[test]
fn speed_adjusts_route_base_and_era_extension_before_rounding_to_complete_circuits() {
    for (speed, remaining) in c6_rules::GameSpeed::ALL
        .into_iter()
        .zip([19, 19, 39, 49, 99])
    {
        let (mut sim, (_, dest, trader)) = scenario_at_speed(&[PlayerKind::Major; 2], speed, |w| {
            w.set_world_era(c6_rules::Era::Medieval);
            setup(w, 7)
        });
        send(&mut sim, trader, dest);
        let route = sim.state().trade_routes().iter().next().unwrap().1;
        assert_eq!(route.turns_remaining, remaining, "{speed:?}");
    }
}

#[path = "trade/fire.rs"]
mod fire;
#[path = "trade/leaders.rs"]
mod leader_trade;
#[path = "trade/portals.rs"]
mod portals;

#[path = "trade/lifecycle.rs"]
mod trade_lifecycle;

#[test]
fn restored_trader_moves_cannot_be_spent_on_a_detour() {
    let (mut sim, ((_, dest, trader), idle, spy)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 8);
        (
            t,
            spawn(w, A, UnitKind::Trader, 2),
            spawn(w, A, UnitKind::Spy, 2),
        )
    });
    send(&mut sim, trader, dest);
    for seat in [A, B] {
        sim.execute(seat, Command::EndTurn).unwrap();
    }
    let saved = sim.snapshot();
    for (unit, x) in [(trader, 4), (idle, 3), (spy, 3)] {
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(!sim.state().units().get(unit).unwrap().movement.is_zero());
        assert!(!v.can_queue_move_to(unit, plot(x)));
        assert!(v.legal_step_moves(unit).is_empty());
        let mut q = v.spatial_queries();
        assert_eq!(q.step_bound(unit, 2), 0);
        assert!(q.reach(unit, 2).is_empty());
        assert!(q.route(unit, plot(x)).is_none());
        assert!(
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) })
            )
            .is_err()
        );
    }
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_swap_units(idle, trader)
    );
    assert!(
        sim.execute(
            A,
            Command::Movement(MovementOrder::SwapUnits {
                first: idle,
                second: trader
            })
        )
        .is_err()
    );
    assert_eq!(sim.state(), &saved);
    sim.execute(A, Command::EndTurn).unwrap();
    assert_eq!(sim.state().units().get(trader).unwrap().plot, plot(4));
}

#[test]
fn disband_respects_an_uninterruptible_trade_operation() {
    let (mut sim, (_, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 8));
    let cmd = Command::Unit(UnitOrder::Delete { unit: trader });
    assert!(sim.validate(A, &cmd).is_ok());
    send(&mut sim, trader, dest);
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .can_delete(trader)
    );
    assert!(sim.execute(A, cmd).is_err());
}
#[path = "trade/recall.rs"]
mod recall;

#[test]
fn trade_capacity_notice_is_private_and_remembers_silent_changes_after_reload() {
    let (mut sim, (_, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let setup = setup(w, 8);
        w.player_mut(A).unwrap().set_trade_capacity(1);
        setup
    });
    send(&mut sim, trader, dest);
    let advance = |sim: &mut Simulator, actor| {
        let report = sim.execute(actor, Command::EndTurn).unwrap();
        assert!(
            !report
                .events
                .iter()
                .any(|e| matches!(e, GameEvent::TradeRouteAvailable { .. }))
        );
    };
    advance(&mut sim, A);
    assert_eq!(sim.state().players().get(B).unwrap().last_trade_capacity, 2);
    advance(&mut sim, B);
    assert_eq!(sim.state().players().get(A).unwrap().last_trade_capacity, 1);
    let saved = serde_json::to_vec(sim.state()).unwrap();
    let mut state: GameState = serde_json::from_slice(&saved).unwrap();
    assert_eq!(state.players().get(A).unwrap().last_trade_capacity, 1);
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .player_mut(A)
        .unwrap()
        .set_trade_capacity(0);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    advance(&mut sim, A);
    advance(&mut sim, B);
    assert_eq!(sim.state().players().get(A).unwrap().last_trade_capacity, 0);
    assert_eq!(economy::trade::active_route_count(sim.state(), A), 1);
}

#[test]
fn route_countdown_changes_at_the_era_boundary_before_the_next_move() {
    use c6_rules::Era;
    use c6_sim::progression::ages;
    let (mut sim, (_, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 7));
    send(&mut sim, trader, dest);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let at = w.state().units().get(trader).unwrap().plot;
    for (era, expected) in [
        (Era::Classical, 29),
        (Era::Medieval, 39),
        (Era::Renaissance, 39),
        (Era::Industrial, 49),
    ] {
        ages::advance(&mut w, era);
        let route = w.state().trade_routes().iter().next().unwrap().1;
        assert_eq!(route.turns_remaining, expected);
        assert_eq!(w.state().units().get(trader).unwrap().plot, at);
    }
}

#[test]
fn spent_trader_can_reach_the_minimum_one_circuit_earlier() {
    // Five steps each way. Normally the second return falls on day 19,
    // requiring a third circuit. One missed update moves it to day 20.
    let (mut sim, (_, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 7));
    send(&mut sim, trader, dest);
    sim.execute(A, Command::EndTurn).unwrap();
    sim.execute(B, Command::EndTurn).unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state
        .world_mut(&mut context)
        .edit_unit(trader, |u| u.movement = MovementPoints::ZERO);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    for day in 1..=20u32 {
        sim.execute(A, Command::EndTurn).unwrap();
        let s = sim.state();
        assert_eq!(
            s.units().get(trader).unwrap().plot,
            plot(7 - (day % 10).abs_diff(5))
        );
        if day == 20 {
            assert!(s.trade_routes().is_empty());
            assert!(
                s.cities()
                    .get(dest)
                    .unwrap()
                    .trading_posts
                    .contains(A.index())
            );
        } else {
            let route = s.trade_routes().iter().next().unwrap().1;
            assert_eq!(u32::from(route.turns_remaining), 20 - day);
            if day == 1 {
                assert_eq!(s.board().route(plot(4)), RouteTier::None);
                let mut alt = sim.snapshot();
                let mut w = alt.world_mut(&mut context);
                w.set_turn(w.state().turn() + 1);
                c6_sim::progression::ages::advance(&mut w, c6_rules::Era::Medieval);
                assert_eq!(
                    w.state()
                        .trade_routes()
                        .iter()
                        .next()
                        .unwrap()
                        .1
                        .turns_remaining,
                    29
                );
            }
            sim.execute(B, Command::EndTurn).unwrap();
        }
    }
}
