use c6_core::{CivicKind, ResourceKind};
#[path = "alliances/clocks.rs"]
mod alliance_clocks;
#[path = "demands.rs"]
mod demands;
#[path = "duel_consideration.rs"]
mod duel_consideration;
#[path = "duel_payments.rs"]
mod duel_payments;
#[path = "duel_shipments.rs"]
mod duel_shipments;
use super::*;
use c6_sim::DiplomacyOrder;
use c6_sim::diplomacy::deals::{self, Order::*};
use c6_sim::state::diplomacy::{Payment, Terms};

fn partners() -> (Simulator, (CityId, CityId)) {
    scenario(&[PlayerKind::Major; 3], |w| {
        let a = found(w, A, 3);
        let b = found(w, B, 10);
        found(w, C, 18);
        w.set_met(A, B);
        for id in [A, B] {
            let mut p = w.player_mut(id).unwrap();
            p.insert_civic(CivicKind::EarlyEmpire);
            p.insert_civic(CivicKind::CivilService);
        }
        w.player_mut(A).unwrap().set_gold(10000);
        w.player_mut(B).unwrap().strategic_stock_mut()[ResourceKind::Iron.index()] = 20;
        (a, b)
    })
}

fn switch(sim: &Simulator, actor: PlayerId) -> Simulator {
    let mut state: GameState =
        serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_active_player(actor);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

#[test]
fn agreements_recheck_balances_and_expire_without_a_second_lump_sum() {
    let (mut sim, _) = partners();
    let iron = ResourceKind::Iron;
    let terms = Terms {
        give: Payment {
            gold: 25,
            gold_per_turn: 2,
            open_borders: true,
            ..Default::default()
        },
        request: Payment {
            resources: vec![(iron, 15)],
            ..Default::default()
        },
        ..Default::default()
    };
    sim.execute(A, Command::Deal(Offer { to: B, terms }))
        .unwrap();
    assert_eq!(
        PlayerView::from_simulator(&sim, C)
            .unwrap()
            .iter_deals()
            .count(),
        0
    );
    assert!(sim.execute(A, Command::Deal(Accept { from: A })).is_err());
    let mut bad = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = bad.world_mut(&mut context);
    w.set_active_player(B);
    w.player_mut(A).unwrap().set_gold(0);
    let mut stale = Simulator::from_snapshot(bad);
    let before = stale.snapshot();
    assert!(stale.execute(B, Command::Deal(Accept { from: A })).is_err());
    assert_eq!(stale.state(), &before);
    let mut sim = switch(&sim, B);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    assert!(sim.state().diplomacy().has_open_borders(A, B));
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(10))
    );
    assert!(
        !PlayerView::from_simulator(&sim, B)
            .unwrap()
            .is_visible(plot(3))
    );
    assert!(!sim.state().diplomacy().has_open_borders(B, A));
    assert_eq!(
        sim.state().players().get(A).unwrap().strategic_amount(iron),
        15
    );
    assert_eq!(
        sim.state().players().get(B).unwrap().strategic_amount(iron),
        5
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    for turn in 2..=31 {
        w.set_turn(turn);
        deals::settle(&mut w, &mut Vec::new());
        assert_eq!(w.state().diplomacy().has_open_borders(A, B), turn < 31);
    }
    assert_eq!(s.players().get(A).unwrap().gold, 7500);
    assert_eq!(s.players().get(B).unwrap().gold, 2500);
    assert!(s.diplomacy().deals().is_empty());
}

#[test]
fn alliance_requires_consent_friendship_and_blocks_war() {
    let (mut sim, (origin, dest)) = partners();
    let base = economy::trade::route_yields(sim.rules(), sim.state(), origin, dest);
    let alliance = Terms {
        alliance: Some(c6_rules::Alliance::Research),
        ..Default::default()
    };
    assert!(
        sim.execute(
            A,
            Command::Deal(Offer {
                to: B,
                terms: alliance.clone()
            })
        )
        .is_err()
    );
    sim.execute(
        A,
        Command::Deal(Offer {
            to: B,
            terms: Terms {
                friendship: true,
                ..Default::default()
            },
        }),
    )
    .unwrap();
    let mut sim = switch(&sim, B);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    sim.execute(
        B,
        Command::Deal(Offer {
            to: A,
            terms: alliance,
        }),
    )
    .unwrap();
    let mut sim = switch(&sim, A);
    sim.execute(A, Command::Deal(Accept { from: B })).unwrap();
    assert!(sim.state().diplomacy().has_open_borders(B, A));
    assert!(sim.state().diplomacy().has_open_borders(A, B));
    assert!(
        !PlayerView::from_simulator(&sim, A)
            .unwrap()
            .is_visible(plot(10))
    );
    assert!(
        !PlayerView::from_simulator(&sim, B)
            .unwrap()
            .is_visible(plot(3))
    );
    assert!(
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B })
        )
        .is_err()
    );
    assert_eq!(
        economy::trade::route_yields(sim.rules(), sim.state(), origin, dest).science,
        base.science + 200
    );
}

#[test]
fn declarations_use_both_friends_and_the_alliance_recipient_as_sources() {
    use c6_sim::state::intelligence::{Contact, Gossip, Source};
    let (sim, _) = partners();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for (p, source) in [(A, Source::Printing), (B, Source::Mission)] {
        w.set_met(C, p);
        w.edit_intelligence(|intel| {
            intel.record(
                C,
                p,
                Contact {
                    since: 1,
                    level: 1,
                    source: Some(source),
                    citizen: None,
                },
            )
        });
    }
    let mut sim = Simulator::from_snapshot(s);
    for alliance in [None, Some(c6_rules::Alliance::Research)] {
        let terms = Terms {
            friendship: alliance.is_none(),
            alliance,
            ..Default::default()
        };
        sim.execute(A, Command::Deal(Offer { to: B, terms }))
            .unwrap();
        sim = switch(&sim, B);
        sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
        sim = switch(&sim, A);
    }
    let queued: Vec<_> = sim
        .state()
        .intelligence()
        .pending
        .iter()
        .map(|item| (item.kind, item.subject, item.other))
        .collect();
    assert_eq!(
        queued,
        [
            (Gossip::Friendship, A, Some(B)),
            (Gossip::Friendship, B, Some(A)),
            (Gossip::Deal, A, Some(B))
        ]
    );
    let observer = PlayerView::from_simulator(&sim, C).unwrap();
    let reports = observer.gossip_reports();
    assert_eq!(reports.len(), 1);
    let news = reports[0];
    assert_eq!(
        (news.kind, news.subject, news.other, news.contact.source),
        (Gossip::Alliance, Some(B), Some(A), Some(Source::Mission))
    );
    for id in [A, B] {
        assert!(
            PlayerView::from_simulator(&sim, id)
                .unwrap()
                .gossip_reports()
                .is_empty()
        );
    }
}
