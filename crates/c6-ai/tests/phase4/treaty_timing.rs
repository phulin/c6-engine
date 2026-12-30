use super::*;
use c6_core::{CivicKind, ResourceKind, UnitKind};
use c6_rules::{Alliance::Military, Leader};
use c6_sim::state::diplomacy::Exchange;

fn partners<T>(setup: impl FnOnce(&mut WorldMut<'_>) -> T) -> (Simulator, T) {
    scenario(&[PlayerKind::Major; 2], |w| {
        for (id, x, leader) in [(A, 3, Leader::Trajan), (B, 18, Leader::QinShiHuang)] {
            w.edit_player_facts(id, |facts| facts.leader = Some(leader));
            found(w, id, x);
            w.edit_player_facts(id, |p| {
                p.civics.insert(CivicKind::EarlyEmpire.index());
                p.civics.insert(CivicKind::CivilService.index());
            });
            w.edit_player(id, |p| {
                p.set_gold(10000);
                p.diplomatic_favor = 10;
            });
        }
        w.set_met(A, B);
        setup(w)
    })
}

fn offer_order(terms: Terms) -> Command {
    Command::Deal(Offer { to: B, terms })
}

fn negotiate(sim: &mut Simulator, terms: Terms) {
    let turn = sim.state().turn();
    replay(sim, A, offer_order(terms));
    *sim = reload(sim, B, turn);
    let proposal = incoming(sim, B);
    replay(sim, B, Command::Deal(AcceptOffer { proposal }));
}

#[test]
fn reciprocal_gold_clamps_each_credit_in_the_selected_order() {
    let cap = i64::from(i32::MAX) * c6_sim::state::income::TICK;
    for (order, loss) in [
        (vec![GiveGold, RequestGold], 6400),
        (vec![RequestGold, GiveGold], 0),
    ] {
        let (mut sim, ()) = partners(|w| w.edit_player(B, |player| player.set_gold_precise(cap)));
        let payment = Payment {
            gold: 1,
            ..Default::default()
        };
        let terms = Terms {
            give: payment.clone(),
            request: payment,
            exchange_order: order,
            ..Default::default()
        };
        for bad in [
            vec![GiveGold],
            vec![RequestGold, RequestGold],
            vec![GiveGold, GiveOpenBorders],
        ] {
            reject(
                &mut sim,
                A,
                offer_order(Terms {
                    exchange_order: bad,
                    ..terms.clone()
                }),
            );
        }
        negotiate(&mut sim, terms);
        assert_eq!(
            sim.state().players().get(B).unwrap().gold_precise(),
            cap - loss
        );
        assert_eq!(sim.state().players().get(A).unwrap().gold, 10000);
        assert!(sim.state().diplomacy().deals().is_empty());
    }
}

fn friends(w: &mut WorldMut<'_>) {
    w.add_deal(Deal {
        from: A,
        to: B,
        active: true,
        expires: 31,
        terms: Terms {
            friendship: true,
            ..Default::default()
        },
    });
}

#[test]
fn access_is_checked_when_the_city_changes_hands_and_closes_after_tax() {
    for early in [true, false] {
        let (mut sim, (city, unit)) = partners(|w| {
            friends(w);
            let city = found(w, A, 10);
            w.edit_player(A, |player| {
                player.free_luxuries.push((ResourceKind::Silk, 1))
            });
            w.edit_player(B, |player| {
                player.strategic_stock[ResourceKind::Iron.index()] = 6
            });
            (city, spawn(w, A, UnitKind::Warrior, 11))
        });
        let mut order = vec![
            GiveGoldPerTurn,
            RequestOpenBorders,
            GiveCity,
            RequestResource,
            GiveResource,
            RequestFavor,
        ];
        if !early {
            order.swap(1, 2);
        }
        negotiate(
            &mut sim,
            Terms {
                give: Payment {
                    gold_per_turn: 1,
                    cities: vec![city],
                    resources: vec![(ResourceKind::Silk, 1)],
                    ..Default::default()
                },
                request: Payment {
                    favor: 5,
                    open_borders: true,
                    resources: vec![(ResourceKind::Iron, 6)],
                    ..Default::default()
                },
                exchange_order: order,
                ..Default::default()
            },
        );
        let s = sim.state();
        assert_eq!(s.cities().get(city).unwrap().owner, B);
        assert_eq!(s.units().get(unit).unwrap().plot == plot(11), early);
        assert_eq!(s.players().get(A).unwrap().diplomatic_favor, 15);
        assert_eq!(
            s.players()
                .get(A)
                .unwrap()
                .strategic_amount(ResourceKind::Iron),
            6
        );
        assert!(s.diplomacy().has_open_borders(B, A));
        assert_eq!(s.diplomacy().deals().len(), 2);
        let view = PlayerView::from_simulator(&sim, B).unwrap();
        assert_eq!(view.luxury_supply(ResourceKind::Silk).unwrap().imported, 1);
        let mut sim = reload(&sim, B, 30);
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let expected = v.player().gold
            + c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), A).net();
        replay(&mut sim, B, Command::ForceEndTurn);
        let s = sim.state();
        assert_eq!(s.turn(), 31);
        assert_eq!(s.players().get(A).unwrap().gold, expected);
        assert!(s.diplomacy().get(A, B).friendship);
        assert!(!s.diplomacy().has_open_borders(B, A));
        assert_ne!(s.board().owner(s.units().get(unit).unwrap().plot), Some(B));
        assert_eq!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .luxury_supply(ResourceKind::Silk)
                .unwrap()
                .imported,
            0
        );
    }
}

#[test]
fn alliance_grants_access_and_sight_at_its_item_and_renewal_only_moves_the_clock() {
    for early in [true, false] {
        let (mut sim, (city, unit)) = partners(|w| {
            friends(w);
            w.set_alliance_points(A, B, 320);
            let city = found(w, A, 10);
            (city, spawn(w, A, UnitKind::Warrior, 11))
        });
        let mut order = vec![GiveGoldPerTurn, Alliance, GiveCity, RequestGoldPerTurn];
        if !early {
            order.swap(1, 2);
        }
        negotiate(
            &mut sim,
            Terms {
                alliance: Some(Military),
                give: Payment {
                    gold_per_turn: 1,
                    cities: vec![city],
                    ..Default::default()
                },
                request: Payment {
                    gold_per_turn: 1,
                    ..Default::default()
                },
                exchange_order: order,
                ..Default::default()
            },
        );
        assert_eq!(
            sim.state().units().get(unit).unwrap().plot == plot(11),
            early
        );
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(v.is_visible(plot(18)));
        assert!(!c6_sim::diplomacy::deals::can_trade_borders(
            sim.state(),
            B,
            A
        ));
        reject(
            &mut sim,
            B,
            propose(
                A,
                Payment {
                    open_borders: true,
                    ..Default::default()
                },
            ),
        );
        let mut sim = reload(&sim, B, 26);
        replay(
            &mut sim,
            B,
            Command::Deal(Offer {
                to: A,
                terms: Terms {
                    alliance: Some(Military),
                    ..Default::default()
                },
            }),
        );
        let mut sim = reload(&sim, A, 26);
        replay(&mut sim, A, accept(B));
        let dates: Vec<_> = sim
            .state()
            .diplomacy()
            .deals()
            .iter()
            .map(|d| (d.from, d.expires))
            .collect();
        assert_eq!(dates, [(A, 31), (A, 56)]);
        let mut sim = reload(&sim, B, 30);
        replay(&mut sim, B, Command::ForceEndTurn);
        assert_eq!(sim.state().diplomacy().deals().len(), 1);
        assert!(sim.state().diplomacy().has_open_borders(B, A));
        let mut sim = reload(&sim, B, 56);
        replay(&mut sim, B, Command::ForceEndTurn);
        assert!(sim.state().diplomacy().deals().is_empty());
        assert!(
            !PlayerView::from_simulator(&sim, A)
                .unwrap()
                .is_visible(plot(18))
        );
        assert_ne!(
            sim.state()
                .board()
                .owner(sim.state().units().get(unit).unwrap().plot),
            Some(B)
        );
    }
}

#[test]
fn denouncement_invalidates_pending_access_before_any_item_moves() {
    let (mut sim, ()) = partners(|_| {});
    replay(
        &mut sim,
        A,
        propose(
            B,
            Payment {
                open_borders: true,
                gold: 1,
                ..Default::default()
            },
        ),
    );
    let mut sim = reload(&sim, B, 1);
    replay(
        &mut sim,
        B,
        Command::Diplomacy(c6_sim::DiplomacyOrder::Denounce { target: A }),
    );
    assert!(!c6_sim::diplomacy::deals::can_trade_borders(
        sim.state(),
        A,
        B
    ));
    reject(&mut sim, B, accept(A));
    assert_eq!(sim.state().players().get(A).unwrap().gold, 10000);
}

#[test]
fn elimination_defers_only_the_relationship_sweep_until_both_are_alive() {
    let (mut sim, ()) = partners(friends);
    negotiate(
        &mut sim,
        Terms {
            alliance: Some(Military),
            give: Payment {
                gold_per_turn: 1,
                ..Default::default()
            },
            exchange_order: vec![Exchange::Alliance, GiveGoldPerTurn],
            ..Default::default()
        },
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.mark_defeated(A);
    w.mark_defeated(B);
    w.set_turn(32);
    deals::settle(&mut w);
    w.revive(B);
    assert_eq!(w.state().ally_at_level(B, Military, 1), None);
    assert_eq!(w.state().diplomacy().deals().len(), 1);
    assert_eq!(w.state().diplomacy().get(A, B).alliance_points, 0);
    w.revive(A);
    assert_eq!(w.state().ally_at_level(B, Military, 1), Some(A));
    w.set_turn(33);
    deals::settle(&mut w);
    assert!(w.state().diplomacy().deals().is_empty());
    assert_eq!(w.state().diplomacy().get(A, B).alliance_points, 4);
}

#[test]
fn peace_settles_suzerains_before_payments_and_both_treasuries_replay_to_expiry() {
    let minor = PlayerId::new(3);
    let major = PlayerKind::Major;
    let city_state = PlayerKind::CityState;
    let (mut sim, ()) = scenario(&[major, major, city_state, city_state], |w| {
        for (id, x) in [(A, 2), (B, 9), (C, 15), (minor, 21)] {
            found(w, id, x);
            w.edit_player(id, |player| player.set_gold(20000));
        }
        w.set_met(A, B);
        w.set_met(A, C);
        w.set_met(B, minor);
        w.add_envoys(A, C, 3);
        w.add_envoys(B, minor, 3);
        w.edit_player_facts(A, |facts| {
            facts.civics.insert(CivicKind::EarlyEmpire.index())
        });
        w.edit_player(A, |player| {
            player.free_luxuries.push((ResourceKind::Silk, 1))
        });
        w.edit_player(B, |player| {
            player.strategic_stock[ResourceKind::Iron.index()] = 6
        });
    });
    replay(
        &mut sim,
        A,
        Command::Diplomacy(c6_sim::DiplomacyOrder::DeclareWar { target: B }),
    );
    let mut sim = reload(&sim, A, 11);
    let mut terms = c6_sim::diplomacy::conquest::peace_terms(sim.state(), A, B).unwrap();
    terms.give = Payment {
        open_borders: true,
        gold_per_turn: 1,
        resources: vec![(ResourceKind::Silk, 1)],
        ..Default::default()
    };
    terms.request = Payment {
        gold: 5,
        resources: vec![(ResourceKind::Iron, 4)],
        ..Default::default()
    };
    reject(&mut sim, A, offer_order(terms.clone()));
    terms.give.open_borders = false;
    terms.exchange_order = vec![RequestGold, GiveResource, RequestResource, GiveGoldPerTurn];
    negotiate(&mut sim, terms);
    for id in [A, B, C, minor] {
        assert!(sim.state().diplomacy().war_mask(id).is_empty());
    }
    assert_eq!(sim.state().players().get(B).unwrap().gold, 19500);
    assert_eq!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Iron),
        4
    );
    assert_eq!(sim.state().diplomacy().get(A, B).peace_until, 21);
    for turn in 11..41 {
        for actor in [B, C, minor, A] {
            assert_eq!(sim.state().active_player(), actor);
            let payer = PlayerView::from_simulator(&sim, A).unwrap();
            let expected = payer.player().gold
                + c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), A).net();
            replay(&mut sim, actor, Command::ForceEndTurn);
            if actor == minor {
                assert_eq!(sim.state().turn(), turn + 1);
                assert_eq!(sim.state().players().get(A).unwrap().gold, expected);
                let recipient = PlayerView::from_simulator(&sim, B).unwrap();
                assert_eq!(
                    recipient
                        .luxury_supply(ResourceKind::Silk)
                        .unwrap()
                        .imported,
                    i32::from(turn < 40)
                );
            }
        }
    }
    assert!(sim.state().diplomacy().deals().is_empty());
}

#[test]
fn locked_stock_moves_in_city_item_order_even_when_the_direct_payments_are_empty() {
    let rules = stock_rules();
    let rate = rules.resource(ResourceKind::Iron).extraction;
    for first in [A, B] {
        let (mut sim, (a, b)) = partners(|w| {
            let a = found(w, A, 8);
            let b = found(w, B, 13);
            for (owner, x) in [(A, 8), (B, 13)] {
                w.set_resource(plot(x), ResourceKind::Iron);
                w.edit_player_facts(owner, |facts| {
                    facts.techs.insert(c6_core::TechKind::BronzeWorking.index())
                });
            }
            (a, b)
        });
        let cities = if first == A { [a, b] } else { [b, a] };
        let order = Offer {
            to: B,
            terms: Terms {
                give: city_payment(a),
                request: city_payment(b),
                exchange_order: if first == A {
                    vec![GiveCity, RequestCity]
                } else {
                    vec![RequestCity, GiveCity]
                },
                ..Default::default()
            },
        };
        let preview =
            c6_sim::diplomacy::deals::proposal(sim.rules(), sim.state(), A, order.clone()).unwrap();
        assert_eq!(
            preview
                .terms
                .attachments
                .iter()
                .filter_map(|a| match a {
                    Attachment::Resource { city, .. } => Some(*city),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            cities
        );
        assert_eq!(
            sim.state()
                .diplomacy()
                .deals()
                .iter()
                .filter(|d| d.partner(A).is_some()
                    && !(d.active && sim.state().is_at_war(d.from, d.to)))
                .count(),
            0
        );
        replay(&mut sim, A, Command::Deal(order));
        assert_eq!(*incoming(&sim, B), preview);
        replay(
            &mut sim,
            B,
            Command::Deal(AcceptOffer {
                proposal: Box::new(preview),
            }),
        );
        // Each debit clamps at zero. The first recipient can fund
        // the second shipment using stock just delivered by the first.
        for id in [A, B] {
            assert_eq!(
                sim.state()
                    .players()
                    .get(id)
                    .unwrap()
                    .strategic_amount(ResourceKind::Iron),
                if first == id { rate } else { 0 }
            );
        }
        assert_eq!(sim.state().cities().get(a).unwrap().owner, B);
        assert_eq!(sim.state().cities().get(b).unwrap().owner, A);
    }
}

#[test]
fn default_cession_visits_initiator_then_recipient_in_local_acquisition_order() {
    let (sim, cities) = partners(|w| {
        let b = found(w, A, 7);
        let last = found(w, B, 11);
        let first = found(w, B, 15);
        w.set_war(A, B, true);
        for (id, owner, previous) in [(b, B, A), (first, A, B), (last, A, B)] {
            w.transfer_city(id, owner);
            w.edit_city(id, |c| {
                c.occupied = true;
                c.owner_before_occupation = Some(previous);
                c.occupation_grievances = vec![(previous, 20)];
            });
        }
        [first, last, b]
    });
    let mut sim = reload(&sim, A, 11);
    let terms = c6_sim::diplomacy::conquest::peace_terms(sim.state(), A, B).unwrap();
    let items = terms.peace.as_ref().unwrap();
    assert_eq!(items.iter().map(|i| i.city).collect::<Vec<_>>(), cities);
    let mut invalid = terms.clone();
    invalid.peace.as_mut().unwrap().pop();
    assert!(
        c6_sim::diplomacy::deals::proposal(
            sim.rules(),
            sim.state(),
            A,
            Offer {
                to: B,
                terms: invalid
            }
        )
        .is_none()
    );
    let expected =
        c6_sim::diplomacy::deals::proposal(sim.rules(), sim.state(), A, Offer { to: B, terms })
            .unwrap();
    replay(
        &mut sim,
        A,
        Command::Diplomacy(c6_sim::DiplomacyOrder::MakePeace { target: B }),
    );
    assert_eq!(expected, *incoming(&sim, B));
    replay(&mut sim, B, accept(A));
    for id in cities {
        assert!(!sim.state().cities().get(id).unwrap().occupied);
    }
    assert_eq!(sim.state().diplomacy().get(A, B).peace_until, 21);
}

#[test]
fn cancellation_keeps_only_the_recurring_order_and_never_reopens_access() {
    let (mut sim, ()) = partners(|w| {
        w.edit_player(A, |player| {
            player.free_luxuries.push((ResourceKind::Silk, 1))
        })
    });
    let give = Payment {
        gold: 3,
        resources: vec![(ResourceKind::Silk, 1)],
        open_borders: true,
        gold_per_turn: 1,
        ..Default::default()
    };
    let request = Payment {
        gold_per_turn: 2,
        open_borders: true,
        ..Default::default()
    };
    negotiate(
        &mut sim,
        Terms {
            give,
            request,
            exchange_order: vec![
                GiveGold,
                RequestOpenBorders,
                RequestGoldPerTurn,
                GiveResource,
                GiveGoldPerTurn,
                GiveOpenBorders,
            ],
            ..Default::default()
        },
    );
    replay(
        &mut sim,
        B,
        Command::Diplomacy(c6_sim::DiplomacyOrder::DeclareWar { target: A }),
    );
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        sim.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.active && d.partner(A).is_some() && sim.state().is_at_war(d.from, d.to)
            })
            .next()
            .unwrap()
            .terms
            .exchange_order,
        [
            RequestOpenBorders,
            RequestGoldPerTurn,
            GiveResource,
            GiveGoldPerTurn,
            GiveOpenBorders
        ]
    );
    assert!(!v.relation(B).unwrap().open_borders);
    let before = v.player().gold;
    let net = c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), A).net();
    replay(&mut sim, B, Command::ForceEndTurn);
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.player().gold, before + net);
    assert_eq!(
        c6_sim::economy::treasury::gold_budget(sim.rules(), sim.state(), A).outgoing,
        0
    );
    assert_eq!(
        sim.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.active && d.partner(A).is_some() && sim.state().is_at_war(d.from, d.to)
            })
            .count(),
        0
    );
    assert!(!v.relation(B).unwrap().open_borders);
}
