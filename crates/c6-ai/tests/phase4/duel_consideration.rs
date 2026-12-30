//! Stock XP2 working deal panel, submission and enactment on the opening map.
use super::duel_shipments::{change, check, pending, view};
use super::*;
use c6_core::CivicKind;
use c6_rules::{Alliance::Research, Leader};
use c6_sim::state::diplomacy::{Deal, PromiseKind::Settlement, PromiseStatus};

pub(super) fn duel() -> Simulator {
    let sim = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    let r = stock_rules();
    change(&sim, A, |w| {
        w.set_met(A, B);
        for id in [A, B] {
            let settler = w
                .state()
                .units()
                .iter()
                .find(|(_, u)| u.owner == id && u.kind == c6_core::UnitKind::Settler)
                .unwrap()
                .0;
            let plot = lifecycle::can_found_city(r, w.state(), id, settler).unwrap();
            lifecycle::apply_found_city(w, id, settler, plot, String::new());
            w.edit_player(id, |p| {
                p.set_gold_precise(11 * 6400 - c6_sim::state::income::TICK);
                p.diplomatic_favor = 31;
            });
            w.edit_player_facts(id, |p| {
                p.civics.insert(CivicKind::EarlyEmpire.index());
                p.civics.insert(CivicKind::CivilService.index());
            });
        }
    })
}

fn pay(gold: u32, gold_per_turn: u16, favor: u16) -> Payment {
    Payment {
        gold,
        gold_per_turn,
        favor,
        ..Default::default()
    }
}

fn offer(terms: Terms) -> deals::Order {
    Offer { to: B, terms }
}

#[test]
fn each_direction_needs_its_own_funds_before_and_after_a_counter() {
    let mut s = duel();
    let n = economy::treasury::tradable_income(s.rules(), s.state(), B) as u16;
    let bundle = |request| Terms {
        give: pay(10, 1, 0),
        request,
        ..Default::default()
    };
    for request in [pay(11, n, 31), pay(10, n + 1, 31), pay(10, n, 32)] {
        check(&mut s, offer(bundle(request)), false);
    }
    check(&mut s, offer(bundle(pay(10, n, 31))), true);
    assert!(
        s.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(C).is_some() && !(d.active && s.state().is_at_war(d.from, d.to)))
            .next()
            .is_none()
    );
    let first = pending(&s);
    let mut s = change(&s, B, |w| w.edit_player(A, |player| player.set_gold(999)));
    check(&mut s, Accept { from: A }, false);
    let counter = |request| Counter {
        proposal: first.clone(),
        terms: Terms {
            give: pay(10, n, 0),
            request,
            ..Default::default()
        },
    };
    let a = economy::treasury::tradable_income(s.rules(), s.state(), A) as u16;
    for request in [pay(10, 1, 31), pay(9, a + 1, 31), pay(9, 1, 32)] {
        check(&mut s, counter(request), false);
    }
    check(&mut s, counter(pay(9, 1, 31)), true);
    let mut s = change(&s, A, |_| {});
    let reply = pending(&s);
    check(&mut s, AcceptOffer { proposal: first }, false);
    check(&mut s, AcceptOffer { proposal: reply }, true);
    assert_eq!(view(&s, A).player().gold, 1099);
    assert_eq!(
        view(&s, B).player().gold_precise(),
        10 * 6400 - c6_sim::state::income::TICK
    );
    assert_eq!(view(&s, B).player().diplomatic_favor, 62);
    assert_eq!(
        s.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(A).is_some() && !(d.active && s.state().is_at_war(d.from, d.to)))
            .count(),
        1
    );
}

#[test]
fn promise_spending_invalidates_pending_favor_until_refunded() {
    let mut s = change(&duel(), A, |w| {
        w.set_promise(
            A,
            B,
            Settlement,
            PromiseStatus {
                incursion: Some(w.state().turn()),
                ..Default::default()
            },
        );
    });
    check(
        &mut s,
        offer(Terms {
            give: pay(0, 1, 31),
            request: pay(3, 0, 0),
            ..Default::default()
        }),
        true,
    );
    s.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::RequestPromise {
            target: B,
            kind: Settlement,
        }),
    )
    .unwrap();
    let mut s = change(&s, B, |_| {});
    let accept = AcceptOffer {
        proposal: pending(&s),
    };
    check(&mut s, accept.clone(), false);
    for agreed in [true, false] {
        let mut branch = change(&s, B, |_| {});
        branch
            .execute(
                B,
                Command::Diplomacy(DiplomacyOrder::AnswerPromise {
                    requester: A,
                    kind: Settlement,
                    accept: agreed,
                }),
            )
            .unwrap();
        check(&mut branch, accept.clone(), !agreed);
        assert_eq!(
            view(&branch, A).player().diplomatic_favor,
            i32::from(agreed)
        );
    }
}

#[test]
fn demand_panel_filters_lump_sums_but_manager_checks_submitted_balances() {
    let mut s = duel();
    let income = economy::treasury::tradable_income(s.rules(), s.state(), B) as u16;
    for request in [pay(1, 1, 0), pay(0, 1, 1), pay(0, income + 1, 0)] {
        check(&mut s, Demand { to: B, request }, false);
    }
    check(
        &mut s,
        Demand {
            to: B,
            request: pay(0, income, 0),
        },
        true,
    );
    let mut s = change(&s, B, |_| {});
    let proposal = pending(&s);
    check(
        &mut s,
        Counter {
            proposal,
            terms: Terms {
                give: pay(0, 1, 0),
                ..Default::default()
            },
        },
        false,
    );
    check(&mut s, Accept { from: A }, true);
    // A saved demand can contain manager-level items absent from the picker.
    let mut loaded = change(&duel(), B, |w| {
        w.add_deal(Deal {
            from: A,
            to: B,
            active: false,
            expires: 3,
            terms: Terms {
                demand: true,
                request: pay(10, 0, 31),
                ..Default::default()
            },
        })
    });
    let mut short = change(&loaded, B, |w| {
        w.edit_player(B, |player| player.set_gold(999))
    });
    check(&mut short, Accept { from: A }, false);
    check(&mut loaded, Accept { from: A }, true);
    assert_eq!(view(&loaded, A).player().diplomatic_favor, 62);
    assert_eq!(view(&loaded, A).player().gold, 2099);
}

#[test]
fn peace_allows_funded_concessions_and_rechecks_before_ending_war() {
    let mut s = change(&duel(), A, |w| {
        w.set_war(A, B, true);
        w.set_turn(11);
    });
    let mut terms = c6_sim::diplomacy::conquest::peace_terms(s.state(), A, B).unwrap();
    terms.give = pay(5, 1, 0);
    terms.request = pay(11, 1, 31);
    check(&mut s, offer(terms.clone()), false);
    terms.request.gold = 10;
    check(&mut s, offer(terms), true);
    let mut s = change(&s, B, |_| {});
    let mut short = change(&s, B, |w| {
        w.edit_player(B, |player| player.diplomatic_favor = 30)
    });
    check(&mut short, Accept { from: A }, false);
    assert!(short.state().is_at_war(A, B));
    check(&mut s, Accept { from: A }, true);
    assert!(!s.state().is_at_war(A, B));
    assert_eq!(view(&s, A).player().diplomatic_favor, 62);
    assert_eq!(
        view(&s, A)
            .has_met(B)
            .then(|| { s.world().diplomacy().get(B, A).history.demands }),
        Some(Default::default())
    );
}

#[test]
fn friendship_and_renewal_are_standalone_and_cannot_replace_a_bargain() {
    let mut s = duel();
    let friendship = Terms {
        friendship: true,
        ..Default::default()
    };
    let payment = pay(3, 1, 2);
    check(
        &mut s,
        offer(Terms {
            give: payment.clone(),
            ..friendship.clone()
        }),
        false,
    );
    check(&mut s, offer(friendship), true);
    let mut s = change(&s, B, |_| {});
    let proposal = pending(&s);
    check(
        &mut s,
        Counter {
            proposal,
            terms: Terms {
                request: payment.clone(),
                ..Default::default()
            },
        },
        false,
    );
    check(&mut s, Accept { from: A }, true);
    let mut s = change(&s, A, |_| {});
    let alliance = Terms {
        alliance: Some(Research),
        ..Default::default()
    };
    let bundle = Terms {
        give: payment,
        ..alliance.clone()
    };
    check(&mut s, offer(bundle.clone()), true);
    let mut s = change(&s, B, |_| {});
    check(&mut s, Accept { from: A }, true);
    let mut s = change(&s, A, |w| w.set_turn(30));
    check(&mut s, offer(bundle), false);
    check(&mut s, offer(alliance), true);
    let proposal = pending(&s);
    // A zero on the treaty clock is still a playable day.
    assert_eq!(proposal.expires, 32);
    let mut final_day = change(&s, B, |w| w.set_turn(31));
    check(
        &mut final_day,
        AcceptOffer {
            proposal: proposal.clone(),
        },
        true,
    );
    assert_eq!(
        view(&final_day, B)
            .relation(A)
            .and_then(|r| r.alliance_kind)
            .and_then(|_| c6_sim::diplomacy::alliances::progress(
                final_day.rules(),
                final_day.state(),
                B,
                A
            ))
            .unwrap()
            .turns_remaining,
        30
    );
    let mut late = change(&s, B, |w| w.set_turn(32));
    check(
        &mut late,
        AcceptOffer {
            proposal: proposal.clone(),
        },
        false,
    );
    let mut s = change(&s, B, |_| {});
    check(
        &mut s,
        Counter {
            proposal,
            terms: Terms {
                give: pay(1, 0, 0),
                ..Default::default()
            },
        },
        false,
    );

    check(&mut s, Accept { from: A }, true);
    assert!(
        s.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(A).is_some() && !(d.active && s.state().is_at_war(d.from, d.to)))
            .any(|d| d.terms.give.gold_per_turn == 1 && d.expires == 31)
    );
    assert!(
        s.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(A).is_some() && !(d.active && s.state().is_at_war(d.from, d.to)))
            .any(|d| d.terms.alliance == Some(Research) && d.expires == 60)
    );
}
