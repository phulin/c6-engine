//! XP2 Resources::GetMaxAmount and IsValid have different purposes.
use super::*;
use c6_core::ResourceKind;
use c6_rules::Leader;
use c6_sim::state::diplomacy::{Deal, Exchange};

pub(super) fn view(s: &Simulator, actor: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(s, actor).unwrap()
}

pub(super) fn change(
    s: &Simulator,
    actor: PlayerId,
    edit: impl FnOnce(&mut WorldMut<'_>),
) -> Simulator {
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(actor);
    edit(&mut w);
    Simulator::from_snapshot(state)
}

fn duel() -> Simulator {
    let sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    change(&sim, A, |w| {
        w.set_met(A, B);
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                12,
            );
            w.change_reserved_resource(A, ResourceKind::Iron, 2);
            w.add_free_luxury(A, ResourceKind::Silk, 2);
        };
        {
            w.set_resource_stock(
                B,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                50,
            );
            w.change_reserved_resource(B, ResourceKind::Iron, 8);
            w.set_resource_stock(
                B,
                c6_core::ResourceKind::new((ResourceKind::Horses.index()) as u16),
                54,
            );
        };
    })
}

pub(super) fn pending(sim: &Simulator) -> Box<Deal> {
    Box::new(
        sim.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| {
                d.partner(A).is_some() && !(d.active && sim.state().is_at_war(d.from, d.to))
            })
            .find(|d| !d.active)
            .unwrap()
            .clone(),
    )
}

fn payment(resources: &[(ResourceKind, u16)]) -> Payment {
    Payment {
        resources: resources.to_vec(),
        ..Default::default()
    }
}

pub(super) fn check(sim: &mut Simulator, order: deals::Order, legal: bool) {
    let actor = sim.state().active_player();
    let before = sim.snapshot();
    assert_eq!(
        c6_sim::diplomacy::deals::can_order(sim.rules(), sim.state(), actor, order.clone()),
        legal
    );
    let command = Command::Deal(order);
    assert_eq!(sim.validate(actor, &command).is_ok(), legal);
    assert!(sim.state() == &before);
    let mut copy = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(&before).unwrap()).unwrap(),
    );
    let result = sim.execute(actor, command.clone());
    assert_eq!(result.is_ok(), legal, "{command:?}: {result:?}");
    assert_eq!(
        result,
        copy.execute(
            actor,
            bincode::deserialize(&bincode::serialize(&command).unwrap()).unwrap()
        )
    );
    assert!(sim.state() == copy.state());
    if !legal {
        assert!(sim.state() == &before);
    }
}

#[test]
fn quotes_use_both_free_balances_without_map_reveal_or_third_party_access() {
    let mut s = duel();
    assert!(
        !view(&s, A)
            .player()
            .sees_resource(s.rules().resource(ResourceKind::Iron))
    );
    let give = c6_sim::diplomacy::deals::tradable_resources(
        s.rules(),
        s.state(),
        view(&s, A).player(),
        view(&s, B).player(),
    );
    assert!(give.contains(&(ResourceKind::Iron, 8)));
    assert!(give.contains(&(ResourceKind::Silk, 2)));
    for (iron, horses, ok) in [(9, 50, false), (8, 51, false), (8, 50, true)] {
        check(
            &mut s,
            Offer {
                to: B,
                terms: Terms {
                    give: payment(&[(ResourceKind::Iron, iron)]),
                    request: payment(&[(ResourceKind::Horses, horses)]),
                    ..Default::default()
                },
            },
            ok,
        );
    }
    let first = pending(&s);
    let mut s = change(&s, B, |w| {
        { w.change_reserved_resource(A, ResourceKind::Iron, 5) }
    });
    let counter = |n| Counter {
        proposal: first.clone(),
        terms: Terms {
            request: payment(&[(ResourceKind::Iron, n)]),
            ..Default::default()
        },
    };
    check(&mut s, counter(6), false);
    check(&mut s, counter(5), true);
    check(&mut s, AcceptOffer { proposal: first }, false);
    let reply = pending(&s);
    let mut late = change(&s, A, |w| w.set_turn(reply.expires));
    check(
        &mut late,
        AcceptOffer {
            proposal: reply.clone(),
        },
        false,
    );
    let mut s = change(&s, A, |_| {});
    check(&mut s, AcceptOffer { proposal: reply }, true);
    assert_eq!(
        view(&s, B).player().strategic_amount(ResourceKind::Iron),
        55
    );
}

#[test]
fn demand_rechecks_each_destination_then_delivers_the_entire_negotiated_quantity() {
    let mut s = duel();
    let demand = |n| Demand {
        to: B,
        request: payment(&[(ResourceKind::Horses, 50), (ResourceKind::Iron, n)]),
    };
    check(&mut s, demand(41), false);
    check(&mut s, demand(40), true);
    let accept = AcceptOffer {
        proposal: pending(&s),
    };
    let mut full = change(&s, B, |w| {
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                52,
            )
        };
    });
    check(&mut full, accept.clone(), false);
    let mut s = change(&full, B, |w| {
        {
            w.change_reserved_resource(A, ResourceKind::Iron, 1)
        };
        {
            w.set_resource_stock(
                B,
                c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                3,
            )
        };
    });
    check(&mut s, accept, true);
    assert_eq!(
        view(&s, A).player().strategic_amount(ResourceKind::Iron),
        92
    );
    assert_eq!(
        view(&s, A).player().strategic_amount(ResourceKind::Horses),
        50
    );
    assert_eq!(view(&s, B).player().strategic_amount(ResourceKind::Iron), 0);
    assert_eq!(
        view(&s, B).player().strategic_amount(ResourceKind::Horses),
        4
    );
    assert_eq!(
        view(&s, A)
            .has_met(B)
            .then(|| { s.world().diplomacy().get(B, A).history.demands })
            .unwrap()
            .value,
        -5
    );
    assert!(
        s.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(A).is_some() && !(d.active && s.state().is_at_war(d.from, d.to)))
            .next()
            .is_none()
    );
}

#[test]
fn opposite_shipments_debit_in_exchange_order_without_netting_or_reserving() {
    let s = duel();
    for (first, expected) in [(true, 5), (false, 0)] {
        let mut s = change(&s, A, |_| {});
        let mut order = vec![Exchange::GiveResource, Exchange::RequestResource];
        if !first {
            order.reverse();
        }
        check(
            &mut s,
            Offer {
                to: B,
                terms: Terms {
                    give: payment(&[(ResourceKind::Iron, 8)]),
                    request: payment(&[(ResourceKind::Iron, 5)]),
                    exchange_order: order,
                    ..Default::default()
                },
            },
            true,
        );
        let mut s = change(&s, B, |w| {
            {
                w.set_resource_stock(
                    A,
                    c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
                    1,
                )
            }
        });
        check(&mut s, Accept { from: A }, true);
        assert_eq!(
            view(&s, A).player().strategic_amount(ResourceKind::Iron),
            expected
        );
        assert_eq!(
            view(&s, B).player().strategic_amount(ResourceKind::Iron),
            53
        );
    }
}

#[test]
fn two_exports_compete_with_city_yields_until_their_individual_expiry_dates() {
    let (mut s, city) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 3);
        found(w, B, 17);
        w.set_met(A, B);
        let city = found(w, A, 9);
        w.set_resource(plot(9), ResourceKind::Silk);
        {
            w.add_free_luxury(A, ResourceKind::Silk, 2)
        };
        economy::reconcile_luxury_amenities(w);
        city
    });
    let export = |concede| Offer {
        to: B,
        terms: Terms {
            give: Payment {
                cities: if concede { vec![city] } else { vec![] },
                ..payment(&[(ResourceKind::Silk, 1)])
            },
            ..Default::default()
        },
    };
    for turn in [1, 2] {
        s = change(&s, A, |w| w.set_turn(turn));
        check(&mut s, export(false), true);
        s = change(&s, B, |_| {});
        check(&mut s, Accept { from: A }, true);
    }
    let mut s = change(&s, A, |_| {});
    check(&mut s, export(true), false);
    for (turn, remaining) in [(31, 1), (32, 0)] {
        s = change(&s, A, |w| {
            w.set_turn(turn);
            deals::settle(w);
        });
        assert_eq!(
            view(&s, B)
                .luxury_supply(ResourceKind::Silk)
                .unwrap()
                .imported,
            remaining
        );
        assert!(c6_sim::diplomacy::deals::can_order(
            s.rules(),
            s.state(),
            A,
            export(true)
        ));
    }
    check(&mut s, export(true), true);
    let mut s = change(&s, B, |_| {});
    check(&mut s, Accept { from: A }, true);
    assert_eq!(s.state().cities().get(city).unwrap().owner, B);
    assert_eq!(
        view(&s, B)
            .luxury_supply(ResourceKind::Silk)
            .unwrap()
            .imported,
        1
    );
}
