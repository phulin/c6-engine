use super::*;
use c6_core::Yields;
use c6_core::{ResourceKind, UnitKind};
use c6_sim::state::diplomacy::{Deal, Terms};

fn policies(w: &mut WorldMut<'_>, owner: PlayerId, keys: &[&str]) {
    let rules = stock_rules();
    w.edit_player(owner, |p| {
        for key in keys {
            let kind = rules.policies.iter().find(|c| c.key == *key).unwrap().kind;
            p.active_policies_mut().push(kind);
        }
    })
}

#[test]
fn flat_and_domestic_cards_apply_to_the_correct_route_types() {
    for (card, domestic, international) in [
        (
            "caravansaries",
            Yields::whole(0, 0, 2, 0, 0, 0),
            Yields::whole(0, 0, 2, 0, 0, 0),
        ),
        (
            "trade_confederation",
            Yields::ZERO,
            Yields::whole(0, 0, 0, 1, 1, 0),
        ),
        (
            "collectivization",
            Yields::whole(4, 2, 0, 0, 0, 0),
            Yields::ZERO,
        ),
        (
            "triangular_trade",
            Yields::whole(0, 0, 4, 0, 0, 1),
            Yields::whole(0, 0, 4, 0, 0, 1),
        ),
        (
            "ecommerce",
            Yields::whole(0, 2, 5, 0, 0, 0),
            Yields::whole(0, 2, 5, 0, 0, 0),
        ),
        (
            "isolationism",
            Yields::whole(2, 2, 0, 0, 0, 0),
            Yields::ZERO,
        ),
    ] {
        let (sim, ((origin, abroad, _), home)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, 8);
            policies(w, A, &[card]);
            (t, found(w, A, 14))
        });
        let preview = |city| economy::trade::route_yields(sim.rules(), sim.state(), origin, city);
        assert_eq!(
            preview(home),
            domestic + Yields::whole(1, 1, 0, 0, 0, 0),
            "{card}"
        );
        assert_eq!(
            preview(abroad),
            international + Yields::whole(0, 0, 3, 0, 0, 0),
            "{card}"
        );
    }
}

#[test]
fn isolationism_disables_training_and_settling_with_existing_units() {
    for restricted in [false, true] {
        let (sim, (city, settler)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, 8);
            w.edit_city(t.0, |c| {
                c.population = 3;
                c.queue.clear();
            });
            if restricted {
                policies(w, A, &["isolationism"]);
            }
            (t.0, spawn(w, A, UnitKind::Settler, 16))
        });
        assert_eq!(
            lifecycle::can_found_city(sim.rules(), sim.state(), A, settler).is_err(),
            restricted
        );
        assert_eq!(
            economy::can_produce(
                sim.rules(),
                sim.state(),
                city,
                ProductionItem::Unit(UnitKind::Settler)
            )
            .is_err(),
            restricted
        );
    }
}

#[test]
fn market_economy_counts_local_resources_visible_to_the_destination() {
    for revealed in [false, true] {
        let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, 8);
            policies(w, A, &["market_economy"]);
            w.set_resource(plot(7), ResourceKind::Wine);
            w.set_resource(plot(9), ResourceKind::Iron);
            w.claim_plot_for_city(t.1, plot(12));
            w.set_resource(plot(12), ResourceKind::Silk);
            w.edit_player_facts(if revealed { B } else { A }, |facts| {
                facts.techs.insert(c6_core::TechKind::BronzeWorking.index())
            });
            t
        });
        send(&mut sim, trader, dest);
        assert_eq!(
            income(&sim, start),
            Yields::whole(0, 0, 4 + i32::from(revealed), 2, 2, 0)
        );
    }
}

#[test]
fn alliance_bonuses_follow_the_sender_and_each_endpoint_scales_its_own_income() {
    for (sender, receiver) in [(false, false), (true, false), (false, true)] {
        let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
            let t = setup(w, 8);
            w.add_deal(Deal {
                from: A,
                to: B,
                terms: Terms {
                    alliance: Some(c6_rules::Alliance::Economic),
                    ..Terms::default()
                },
                active: true,
                expires: 30,
            });
            policies(w, A, &["wisselbanken"]);
            w.edit_player(A, |player| {
                player.set_government(
                    stock_rules()
                        .governments
                        .iter()
                        .find(|g| g.key == "democracy")
                        .unwrap()
                        .kind,
                )
            });
            if sender {
                policies(w, A, &["letters_of_marque"]);
            }
            if receiver {
                policies(w, B, &["letters_of_marque"]);
            }
            t
        });
        send(&mut sim, trader, dest);
        assert_eq!(
            income(&sim, start),
            Yields::whole(6, 6, 7, 0, 0, 0).scale_percent(if sender { -50 } else { 0 })
        );
        assert_eq!(
            income(&sim, dest),
            Yields::whole(6, 6, 4, 0, 0, 0).scale_percent(if receiver { -50 } else { 0 })
        );
    }
}

#[test]
fn raj_targets_city_states_while_wisselbanken_requires_suzerainty() {
    for envoys in [2, 3] {
        let (mut sim, (start, dest, trader)) = scenario(
            &[PlayerKind::Major, PlayerKind::CityState, PlayerKind::Major],
            |w| {
                let t = setup(w, 8);
                found(w, C, 20);
                policies(w, A, &["raj", "wisselbanken"]);
                w.add_envoys(A, B, envoys);
                t
            },
        );
        send(&mut sim, trader, dest);
        let bonus = if envoys == 3 {
            Yields::whole(2, 2, 0, 0, 0, 0)
        } else {
            Yields::ZERO
        };
        assert_eq!(income(&sim, start), Yields::whole(0, 0, 5, 0, 0, 0) + bonus);
        assert_eq!(income(&sim, dest), bonus);
    }
}

#[test]
fn destination_can_reward_sender_and_both_players_benefit_from_trade_tourism() {
    use c6_sim::progression::culture::{player_tourism_per_turn, settle_tourism};
    let (mut sim, (origin, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 8);
        w.edit_player_facts(B, |facts| facts.leader = Some(c6_rules::Leader::Cleopatra));
        policies(w, B, &["online_communities"]);
        for (i, city, x) in [(0, t.0, 3), (1, t.0, 1), (2, t.1, 7), (3, t.1, 9)] {
            w.complete_wonder(stock_rules().wonders[i].kind, city, plot(x));
        }
        t
    });
    send(&mut sim, trader, dest);
    assert_eq!(income(&sim, origin), Yields::whole(2, 0, 3, 0, 0, 0));
    assert_eq!(income(&sim, dest), Yields::whole(0, 0, 2, 0, 0, 0));
    let mut state = sim.snapshot();
    for (actor, other, pct) in [(A, B, 125), (B, A, 175)] {
        let base = player_tourism_per_turn(sim.rules(), &state, actor);
        let view = PlayerView::from_simulator(&sim, actor).unwrap();
        assert_eq!(
            c6_sim::progression::culture::extra_trade_route_tourism_modifier(
                sim.rules(),
                sim.state(),
                actor,
            ),
            pct - 125
        );
        let ledger =
            c6_sim::progression::culture::international_tourism(sim.rules(), sim.state(), actor);
        assert_eq!(ledger.len(), 1);
        assert!(ledger[0].trading);
        assert_eq!(ledger[0].source, other);
        assert_eq!(ledger[0].rate_q8, i64::from(base * pct * 256 / 100));
        assert_eq!(view.trade_tourism_q8(), [ledger[0].rate_q8]);
        assert!(base >= 4);
        settle_tourism(
            &mut state.world_with_rules(sim.rules(), &mut c6_sim::SimRuntime::setup()),
            actor,
        );
        assert_eq!(
            state.players().get(actor).unwrap().cumulative_tourism[other.index()],
            i64::from(base * pct / 100)
        );
    }
}

#[test]
fn letters_of_marque_halves_transport_gold_before_converting_to_hundredths() {
    let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| {
        let t = setup(w, 10);
        policies(w, A, &["letters_of_marque"]);
        for x in 3..=6 {
            w.set_route(plot(x), RouteTier::Railroad);
        }
        t
    });
    send(&mut sim, trader, dest);
    // 8/9 in Q8 is 227. (3*256 + 3*227) / 2 truncates to 724, or 2.82.
    assert_eq!(income(&sim, start).gold, 282);
}

#[test]
fn dominance_pays_only_the_origin_of_routes_to_that_rival() {
    let (mut sim, (start, dest, trader)) = scenario(&[PlayerKind::Major; 2], |w| setup(w, 8));
    send(&mut sim, trader, dest);
    let old = (income(&sim, start), income(&sim, dest));
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_player(B, |player| player.set_lifetime_culture(10_000));
    w.edit_player(A, |player| player.cumulative_tourism[B.index()] = 400);
    // Before DoCulture the new visitor has not yet left B. At that
    // point one visitor would only tie B's domestic count.
    let view_sim = Simulator::from_snapshot(w.state().clone());
    let view = PlayerView::from_simulator(&view_sim, A).unwrap();
    assert_eq!(
        c6_sim::progression::culture::visiting_tourists(view_sim.state(), A),
        0
    );
    assert!(!view.player().tourism.dominant_over.contains(B.index()));
    c6_sim::progression::culture::settle_tourism(&mut w, A);
    let sim = Simulator::from_snapshot(s);
    assert_eq!(income(&sim, start), old.0 + Yields::whole(0, 0, 4, 0, 0, 0));
    assert_eq!(income(&sim, dest), old.1);
}
