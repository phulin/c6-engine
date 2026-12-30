use super::*;
use c6_core::ResourceKind;
use c6_sim::diplomacy::deals::{
    self,
    Order::{AcceptOffer, Counter},
};
use c6_sim::state::diplomacy::{Attachment, Deal, Exchange::*};

fn incoming(s: &Simulator, actor: PlayerId) -> Box<Deal> {
    Box::new(
        PlayerView::from_simulator(s, actor)
            .unwrap()
            .iter_deals()
            .find(|d| !d.active && d.to == actor)
            .unwrap()
            .clone(),
    )
}

fn replay(s: &mut Simulator, actor: PlayerId, cmd: Command) {
    let mut restored = Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(s.state()).unwrap()).unwrap(),
    )
    .with_runtime_verification(true);
    let cmd: Command = bincode::deserialize(&bincode::serialize(&cmd).unwrap()).unwrap();
    let report = s.execute(actor, cmd.clone()).unwrap();
    assert_eq!(report, restored.execute(actor, cmd).unwrap());
    assert!(s.state() == restored.state());
    s.runtime().verify_matches_rebuild(s.state()).unwrap();
}

#[test]
fn counter_preserves_insertion_order_and_stale_consent_cannot_settle_a_revision() {
    let (mut sim, (a, b, x, y, temple)) = setup(|w, a, b, _| {
        let temple = venue(w, b, 16, "temple");
        (a, b, relic(w, a, 1), relic(w, b, 2), temple)
    });
    replay(&mut sim, A, offer(B, works(&[x]), works(&[y])));
    let first = incoming(&sim, B);
    let mut sim = reload(&sim, B, 1);
    let counter = |proposal, order| {
        Command::Deal(Counter {
            proposal,
            terms: Terms {
                give: works(&[y]),
                request: works(&[x]),
                exchange_order: order,
                ..Default::default()
            },
        })
    };
    for order in [
        vec![GiveWork],
        vec![GiveWork, GiveWork],
        vec![RequestCity, GiveWork],
    ] {
        reject(&mut sim, B, counter(first.clone(), order));
    }
    replay(
        &mut sim,
        B,
        counter(first.clone(), vec![GiveWork, RequestWork]),
    );
    let second = incoming(&sim, A);
    let mut sim = reload(&sim, A, 2);
    let mut branch = reload(&sim, A, 2);
    replay(
        &mut branch,
        A,
        Command::Deal(AcceptOffer {
            proposal: second.clone(),
        }),
    );
    assert_eq!(
        branch.state().cities().get(b).unwrap().works[0].slot.venue,
        Venue::Building(c6_core::BuildingKind::Palace)
    );
    let mut terms = first.terms.clone();
    terms.exchange_order = vec![GiveWork, RequestWork];
    replay(
        &mut sim,
        A,
        Command::Deal(Counter {
            proposal: second,
            terms,
        }),
    );
    let mut sim = reload(&sim, B, 2);
    reject(
        &mut sim,
        B,
        Command::Deal(AcceptOffer {
            proposal: first.clone(),
        }),
    );
    reject(&mut sim, B, counter(first, vec![]));
    let proposal = incoming(&sim, B);
    replay(&mut sim, B, Command::Deal(AcceptOffer { proposal }));
    let delivered = sim.state().cities().get(b).unwrap().works[0];
    assert_eq!(delivered.slot.venue, Venue::Building(temple));
    assert_eq!(delivered.identity(), Some(x));
    assert_eq!(
        sim.state().cities().get(a).unwrap().works[0].identity(),
        Some(y)
    );
}

#[test]
fn city_children_capture_extraction_at_offer_and_recheck_work_ownership() {
    let r = stock_rules();
    let rate = r.resource(ResourceKind::Iron).extraction;
    let (mut sim, (city, art)) = setup(|w, _, _, _| {
        let city = found(w, A, 9);
        let museum = venue(w, city, 10, "museum_art");
        let art = authored(w, slot(city, museum, 0), "donatello", 0);
        w.set_resource(plot(9), ResourceKind::Iron);
        let p = w.player_mut(A).unwrap();
        p.techs.insert(c6_core::TechKind::BronzeWorking.index());
        p.strategic_stock[ResourceKind::Iron.index()] = rate + 1;
        (city, art)
    });
    let item = |amount| Payment {
        resources: vec![(ResourceKind::Iron, amount)],
        gold_per_turn: 1,
        ..city_payment(city)
    };
    reject(&mut sim, A, propose(B, item(2)));
    replay(&mut sim, A, propose(B, item(1)));
    let proposal = incoming(&sim, B);
    assert!(proposal.terms.attachments.contains(&Attachment::Resource {
        city,
        kind: ResourceKind::Iron,
        amount: rate
    }));
    assert!(
        proposal
            .terms
            .attachments
            .contains(&Attachment::Work { city, work: art })
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(B);
    w.set_resource(plot(9), ResourceKind::Wine);
    let mut stale = state.clone();
    stale
        .world_mut(&mut context)
        .edit_works(city, |v| v.clear());
    reject(&mut Simulator::from_snapshot(stale), B, accept(A));
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    replay(&mut sim, B, Command::Deal(AcceptOffer { proposal }));
    assert_eq!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Iron),
        0
    );
    assert_eq!(
        sim.state()
            .players()
            .get(B)
            .unwrap()
            .strategic_amount(ResourceKind::Iron),
        rate + 1
    );
    assert_eq!(sim.state().cities().get(city).unwrap().owner, B);
    let active = &sim.state().diplomacy().deals()[0];
    assert!(active.terms.attachments.is_empty() && active.terms.exchange_order.is_empty());
    assert_eq!(active.terms.give.gold_per_turn, 1);
}

#[test]
fn live_access_cannot_be_resold_and_peaceful_elimination_keeps_dated_payments() {
    let (mut sim, ()) = setup(|w, _, _, _| {
        for id in [A, B] {
            w.player_mut(id)
                .unwrap()
                .civics
                .insert(c6_core::CivicKind::EarlyEmpire.index());
        }
        w.player_mut(A)
            .unwrap()
            .free_luxuries
            .push((ResourceKind::Silk, 1));
    });
    let border = Payment {
        open_borders: true,
        ..Default::default()
    };
    replay(
        &mut sim,
        A,
        propose(
            B,
            Payment {
                resources: vec![(ResourceKind::Silk, 1)],
                gold_per_turn: 1,
                ..border.clone()
            },
        ),
    );
    let mut sim = reload(&sim, B, 1);
    replay(&mut sim, B, accept(A));
    reject(&mut sim, B, offer(A, Payment::default(), border.clone()));
    replay(&mut sim, B, propose(A, border));
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.mark_defeated(A);
    for turn in [2, 30, 31] {
        w.set_turn(turn);
        deals::settle(&mut w);
        let expected = usize::from(turn < 31);
        let s = w.state();
        assert_eq!(s.diplomacy().deals().len(), expected);
        assert_eq!(s.diplomacy().has_open_borders(A, B), expected == 1);
        assert_eq!(
            economy::luxuries::supply(
                stock_rules(),
                s,
                s.players().get(B).unwrap(),
                ResourceKind::Silk
            )
            .unwrap()
            .imported,
            expected as i32
        );
    }
}

#[test]
fn locked_luxury_quantity_counts_after_an_extractor_is_lost() {
    let (mut sim, city) = setup(|w, _, _, _| {
        let city = found(w, A, 9);
        w.set_resource(plot(9), ResourceKind::Wine);
        w.player_mut(A)
            .unwrap()
            .free_luxuries
            .push((ResourceKind::Wine, 1));
        city
    });
    replay(
        &mut sim,
        A,
        propose(
            B,
            Payment {
                resources: vec![(ResourceKind::Wine, 1)],
                ..city_payment(city)
            },
        ),
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(B);
    w.set_resource(plot(9), ResourceKind::Silk);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    reject(&mut sim, B, accept(A));
    let proposal = incoming(&sim, B);
    replay(
        &mut sim,
        B,
        Command::Deal(Counter {
            proposal,
            terms: Terms {
                request: Payment {
                    resources: vec![(ResourceKind::Wine, 1)],
                    ..city_payment(city)
                },
                ..Default::default()
            },
        }),
    );
    let mut sim = reload(&sim, A, 2);
    replay(&mut sim, A, accept(B));
    let v = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(v.luxury_supply(ResourceKind::Silk).unwrap().domestic, 1);
    assert_eq!(v.luxury_supply(ResourceKind::Wine).unwrap().imported, 1);
}

#[test]
fn peace_counter_returns_a_city_and_releases_its_prisoner_only_on_acceptance() {
    use c6_sim::state::diplomacy::CitySettlement;
    let (sim, city) = setup(|w, _, _, _| {
        let city = found(w, B, 9);
        w.set_war(A, B, true);
        w.transfer_city(city, A);
        w.edit_city(city, |c| {
            c.occupied = true;
            c.owner_before_occupation = Some(B)
        });
        captive(w, B, A);
        w.player_mut(B).unwrap().set_gold(3000);
        city
    });
    let mut sim = reload(&sim, A, 12);
    let terms = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .peace_terms(B)
        .unwrap();
    replay(&mut sim, A, Command::Deal(Offer { to: B, terms }));
    let mut sim = reload(&sim, B, 12);
    let proposal = incoming(&sim, B);
    let mut terms = proposal.terms.clone();
    terms.peace.as_mut().unwrap()[0].settlement = CitySettlement::Return;
    terms.give.gold = 10;
    terms.give.gold_per_turn = 1;
    terms.request.captives.push(0);
    terms.exchange_order = vec![PeaceCity, RequestCaptive];
    replay(&mut sim, B, Command::Deal(Counter { proposal, terms }));
    assert!(sim.state().is_at_war(A, B));
    let mut sim = reload(&sim, A, 13);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_city(city, |c| c.occupied = false);
    reject(&mut Simulator::from_snapshot(state), A, accept(B));
    let proposal = incoming(&sim, A);
    replay(&mut sim, A, Command::Deal(AcceptOffer { proposal }));
    let s = sim.state();
    assert!(!s.is_at_war(A, B));
    assert_eq!(s.cities().get(city).unwrap().owner, B);
    let p = s.players().get(B).unwrap();
    assert_eq!(p.gold, 2000);
    assert_eq!(
        p.espionage.spies[0].unwrap().station.unwrap().city,
        p.capital
    );
    let active = &s.diplomacy().deals()[0];
    assert_eq!(active.expires, 43);
    assert_eq!(
        active.terms,
        Terms {
            give: Payment {
                gold_per_turn: 1,
                ..Default::default()
            },
            ..Default::default()
        }
    );
}

#[path = "treaty_timing.rs"]
mod treaty_timing;

#[path = "settlement_works.rs"]
mod settlement_works;
