//! XP2 validates against the present collections and delivers against the
//! collections that exist when each item is enacted.
use super::*;
use c6_core::{BuildingKind, ResourceKind};
use c6_rules::Leader;

fn view(s: &Simulator, actor: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(s, actor).unwrap()
}

#[test]
fn city_first_can_leave_a_validated_work_without_a_home_after_the_retry() {
    let (mut sim, (city, art)) = setup(|w, a, b, _| {
        let host = found(w, A, 9);
        venue(w, host, 10, "museum_art");
        relic(w, a, 0);
        (
            host,
            authored(w, slot(b, BuildingKind::Palace, 0), "donatello", 0),
        )
    });
    let terms = Terms {
        give: city_payment(city),
        request: works(&[art]),
        exchange_order: vec![GiveCity, RequestWork],
        ..Default::default()
    };
    replay(&mut sim, A, Command::Deal(Offer { to: B, terms }));
    replay(&mut sim, B, accept(A));
    assert_eq!(sim.state().cities().get(city).unwrap().owner, B);
}

#[test]
fn recycled_host_receives_the_next_work_before_later_cities() {
    let (mut sim, (early, late, art)) = setup(|w, a, b, _| {
        let early = found(w, B, 8);
        let late = found(w, B, 12);
        venue(w, early, 7, "museum_art");
        venue(w, late, 13, "museum_art");
        w.transfer_city(early, A);
        relic(w, b, 0);
        (
            early,
            late,
            authored(w, slot(a, BuildingKind::Palace, 0), "donatello", 0),
        )
    });
    let terms = Terms {
        give: Payment {
            works: vec![art],
            ..city_payment(early)
        },
        exchange_order: vec![GiveCity, GiveWork],
        ..Default::default()
    };
    replay(&mut sim, A, Command::Deal(Offer { to: B, terms }));
    replay(&mut sim, B, accept(A));
    assert_eq!(
        sim.state().cities().get(early).unwrap().works[0].identity(),
        Some(art)
    );
    assert!(sim.state().cities().get(late).unwrap().works.is_empty());
}

#[test]
fn decisions_follow_final_recipient_slots_even_when_gifts_arrive_in_reverse() {
    let (mut sim, (first, second)) = setup(|w, _, _, _| {
        let first = found(w, B, 8);
        let second = found(w, B, 12);
        for id in [first, second] {
            w.transfer_city(id, A);
            w.set_city_owner_before_occupation(id, Some(B));
        }
        (first, second)
    });
    replay(
        &mut sim,
        A,
        propose(
            B,
            Payment {
                cities: vec![first, second],
                ..Default::default()
            },
        ),
    );
    let mut sim = reload(&sim, B, 1);
    replay(&mut sim, B, accept(A));
    assert_eq!(sim.state().pending_capture().unwrap().city, second);
    replay(
        &mut sim,
        B,
        Command::City(CityOrder::ResolveCapture {
            city: second,
            disposition: Choice::Keep,
        }),
    );
    assert_eq!(sim.state().pending_capture().unwrap().city, first);
}

#[test]
fn duel_peace_rechecks_collections_before_releasing_a_spy_and_restoring_a_minor() {
    let s = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let rules = stock_rules();
    let mut state = s.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let [a, b, city] = [A, B, C].map(|actor| {
        let settler = w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.owner == actor && u.kind == c6_core::UnitKind::Settler)
            .unwrap()
            .0;
        let plot = lifecycle::can_found_city(rules, w.state(), actor, settler).unwrap();
        lifecycle::apply_found_city(&mut w, actor, settler, plot, String::new())
    });
    for (from, to) in [(A, B), (B, C), (A, C)] {
        w.set_met(from, to);
    }
    w.transfer_city(city, A);
    w.mark_defeated(C);
    w.set_city_owner_before_occupation(city, Some(C));
    w.set_war(A, B, true);
    w.set_turn(12);
    let theater = rules
        .buildings
        .iter()
        .find(|d| d.key == "amphitheater")
        .unwrap()
        .kind;
    w.add_city_building(b, theater);
    let writing = authored(&mut w, slot(a, BuildingKind::Palace, 0), "homer", 0);
    let painting = authored(&mut w, slot(b, BuildingKind::Palace, 0), "donatello", 0);
    let attached = authored(&mut w, slot(city, BuildingKind::Palace, 0), "donatello", 1);
    captive(&mut w, B, A);
    {
        w.set_resource_stock(
            A,
            c6_core::ResourceKind::new((ResourceKind::Iron.index()) as u16),
            3,
        )
    };
    economy::reconcile_luxury_amenities(&mut w);
    c6_sim::visibility::refresh_all(&mut w);
    let mut sim = Simulator::from_snapshot(state);
    let mut terms = c6_sim::diplomacy::conquest::peace_terms(sim.state(), A, B).unwrap();
    terms.give = Payment {
        works: vec![writing],
        captives: vec![0],
        cities: vec![city],
        resources: vec![(ResourceKind::Iron, 2)],
        gold_per_turn: 1,
        ..Default::default()
    };
    terms.request = works(&[painting]);
    terms.exchange_order = vec![GiveCaptive, GiveWork, RequestWork, GiveCity];
    replay(&mut sim, A, Command::Deal(Offer { to: B, terms }));
    let mut sim = reload(&sim, B, 12);
    let proposal = incoming(&sim, B);
    assert!(proposal.terms.attachments.contains(&Attachment::Work {
        city,
        work: attached
    }));
    let observer = PlayerId::new(3);
    assert!(
        sim.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(observer).is_some()
                && !(d.active && sim.state().is_at_war(d.from, d.to)))
            .next()
            .is_none()
    );
    let order = AcceptOffer { proposal };
    let mut stale = sim.snapshot();
    stale
        .world_mut(&mut context)
        .remove_city_building(b, theater);
    let mut stale = Simulator::from_snapshot(stale);
    assert!(!c6_sim::diplomacy::deals::can_order(
        stale.rules(),
        stale.state(),
        B,
        order.clone()
    ));
    reject(&mut stale, B, Command::Deal(order.clone()));
    assert!(stale.state().is_at_war(A, B));
    assert_eq!(
        view(&stale, B).player().espionage.spies[0]
            .unwrap()
            .captured_by,
        Some(A)
    );
    replay(&mut sim, B, Command::Deal(order));
    assert!(!sim.state().is_at_war(A, B));
    assert_eq!(sim.state().pending_capture().unwrap().city, city);
    assert_eq!(
        view(&sim, B).player().strategic_amount(ResourceKind::Iron),
        2
    );
    assert_eq!(
        view(&sim, B).player().espionage.spies[0]
            .unwrap()
            .station
            .unwrap()
            .city,
        b
    );
    assert_eq!(
        view(&sim, A).own_city(a).unwrap().works[0].identity(),
        Some(painting)
    );
    assert_eq!(
        view(&sim, B).own_city(b).unwrap().works[0].identity(),
        Some(writing)
    );
    assert_eq!(
        view(&sim, B).own_city(city).unwrap().works[0].identity(),
        Some(attached)
    );
    replay(
        &mut sim,
        B,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Liberate,
        }),
    );
    let sim = reload(&sim, B, 12);
    let minor = view(&sim, C);
    assert!(minor.player().alive);
    assert_eq!(minor.player().capital, city);
    assert_eq!(
        minor.own_city(city).unwrap().works[0].identity(),
        Some(attached)
    );
    assert!(sim.state().diplomacy().deals().iter().filter(|d|d.partner(C).is_some() && !(d.active && sim.state().is_at_war(d.from,d.to))).next().is_none());
    assert!(view(&sim, B).own_city(city).is_none());
    let live = sim
        .state()
        .diplomacy()
        .deals()
        .iter()
        .filter(|d| d.partner(B).is_some() && !(d.active && sim.state().is_at_war(d.from, d.to)))
        .next()
        .unwrap();
    assert_eq!(live.expires, 42);
    assert_eq!(
        live.terms.give,
        Payment {
            gold_per_turn: 1,
            ..Default::default()
        }
    );
}

#[test]
fn a_writing_moved_into_the_offered_city_follows_the_first_accepted_transfer() {
    let (mut sim, (city, from, to, writing)) = setup(|w, a, _, _| {
        let city = found(w, A, 9);
        let theater = venue(w, city, 10, "amphitheater");
        let from = slot(a, BuildingKind::Palace, 0);
        let writing = authored(w, from, "homer", 0);
        (city, from, slot(city, theater, 0), writing)
    });
    let terms = Terms {
        give: Payment {
            works: vec![writing],
            ..city_payment(city)
        },
        exchange_order: vec![GiveCity, GiveWork],
        ..Default::default()
    };
    replay(&mut sim, A, Command::Deal(Offer { to: B, terms }));
    let proposal = incoming(&sim, B);
    assert_eq!(
        proposal.terms.attachments,
        [Attachment::City {
            city,
            generation: 0
        }]
    );
    replay(
        &mut sim,
        A,
        Command::GreatWork(c6_sim::progression::works::Order::Move { from, to }),
    );
    replay(&mut sim, A, propose(C, city_payment(city)));
    for (winner, loser) in [(B, C), (C, B)] {
        let mut branch = reload(&sim, winner, 1);
        replay(&mut branch, winner, accept(A));
        let mut branch = reload(&branch, loser, 1);
        assert!(!c6_sim::diplomacy::deals::can_order(
            branch.rules(),
            branch.state(),
            loser,
            Accept { from: A }
        ));
        reject(&mut branch, loser, accept(A));
        let winner_view = view(&branch, winner);
        assert_eq!(winner_view.own_city(city).unwrap().works[0].slot, to);
        let stale = incoming(&branch, loser);
        replay(
            &mut branch,
            loser,
            Command::Deal(Counter {
                proposal: stale,
                terms: Terms {
                    give: Payment {
                        gold_per_turn: 1,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            }),
        );
        replay(&mut branch, A, accept(loser));
        assert_eq!(
            branch
                .state()
                .diplomacy()
                .deals()
                .iter()
                .filter(|d| d.partner(A).is_some()
                    && !(d.active && branch.state().is_at_war(d.from, d.to)))
                .next()
                .unwrap()
                .terms
                .give
                .gold_per_turn,
            1
        );
    }
}
