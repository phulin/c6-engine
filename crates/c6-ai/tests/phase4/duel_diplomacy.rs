use super::*;
use c6_ai::{HeuristicPolicy, MatchRunner, Policy};
use c6_rules::{Alliance::Research, Leader};
use c6_sim::state::diplomacy::{
    DiplomaticMission::Delegation, Representation, Terms, WarCause::Formal,
};
use c6_sim::{DiplomacyOrder::*, MatchConfig, diplomacy::deals::Order::*};

fn view(sim: &Simulator, player: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, player).unwrap()
}

// Only the test dictates bilateral orders. Let the standard runner handle
// research, production, movement, Congress, city-states and barbarians.
struct Seat(HeuristicPolicy);
impl Policy for Seat {
    fn choose_command(&mut self, v: &PlayerView<'_>, rng: &mut c6_core::Rng) -> Command {
        if v.actor() == B && v.obligations().is_empty() {
            if v.incoming_mission(A).is_some() {
                return Command::Diplomacy(AnswerMission {
                    sender: A,
                    accept: true,
                });
            }
            if v.iter_deals().any(|d| !d.active && d.from == A) {
                return Command::Deal(Accept { from: A });
            }
        }
        match self.0.choose_command(v, rng) {
            Command::Diplomacy(DeclareWar { .. }) => Command::EndTurn,
            order => order,
        }
    }
}

fn seats() -> Vec<Box<dyn Policy>> {
    vec![
        Box::new(Seat(HeuristicPolicy::new())),
        Box::new(Seat(HeuristicPolicy::new())),
    ]
}
fn restore(r: &MatchRunner) -> MatchRunner {
    let snapshot = r.snapshot();
    let saved = bincode::serialize(&snapshot).unwrap();
    let restored =
        MatchRunner::from_snapshot(bincode::deserialize(&saved).unwrap(), seats(), false);
    assert_eq!(snapshot, restored.snapshot());
    restored
}
fn through(r: &mut MatchRunner, t: u32) {
    r.run_until(t).unwrap();
    assert_eq!(r.sim.state().turn(), t + 1);
    assert_eq!(r.sim.state().active_player(), A);
}
fn offer(r: &mut MatchRunner, terms: Terms) {
    r.sim
        .execute(A, Command::Deal(Offer { to: B, terms }))
        .unwrap();
}

#[test]
fn seeded_contact_to_alliance_renewal_war_and_negotiated_peace() {
    let sim = Simulator::new_stock_with_setup(
        MatchConfig::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(view(&sim, A).grievances_against(B), None);
    assert!(view(&sim, A).grievance_log(B).is_none());
    assert!(view(&sim, A).tension(B).is_none());
    assert!(!view(&sim, A).can_offer_friendship(B));
    let mut r = MatchRunner::new(sim, seats());
    through(&mut r, 1);
    // Stage the starting Roman warrior near China's first city. Normal
    // visibility contact supplies the mutual introductions and Writing boosts.
    let mut checkpoint = r.snapshot();
    let state = &mut checkpoint.state;
    let center = state
        .cities()
        .get(state.players().get(B).unwrap().capital)
        .unwrap()
        .plot;
    let soldier = state.players().get(A).unwrap().units[0];
    let board = state.board();
    let start = board
        .geometry()
        .neighborhood(center, 2)
        .find(|&q| {
            board.is_passable_land(q)
                && board.owner(q).is_none()
                && !state.units().iter().any(|(_, u)| u.plot == q)
        })
        .unwrap();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    w.move_unit(soldier, start);
    w.player_mut(A).unwrap().set_gold(2500);
    c6_sim::visibility::refresh_all(&mut w);
    r = MatchRunner::from_snapshot(checkpoint, seats(), false);
    for id in [A, B] {
        assert!(
            view(&r.sim, id)
                .player()
                .tech_boosts
                .contains(c6_core::TechKind::Writing.index())
        );
    }
    let start = r.sim.state().turn();
    r.sim
        .execute(
            A,
            Command::Diplomacy(OfferMission {
                target: B,
                mission: Delegation,
            }),
        )
        .unwrap();
    assert_eq!(view(&r.sim, B).incoming_mission(A), Some(Delegation));
    assert!(view(&r.sim, A).can_offer_friendship(B));
    offer(
        &mut r,
        Terms {
            friendship: true,
            ..Default::default()
        },
    );
    through(&mut r, start);
    let v = view(&r.sim, A);
    assert_eq!(
        v.relation(B).unwrap().representation,
        Representation::Present(Delegation)
    );
    assert!(v.relation(B).unwrap().friendship);
    assert!(!v.can_denounce(B));
    assert!(!v.can_declare_war(B));

    // Isolate the civic prerequisite without advancing the match clock.
    let mut checkpoint = r.snapshot();
    for seat in [A, B] {
        checkpoint
            .state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .player_mut(seat)
            .unwrap()
            .civics
            .insert(c6_core::CivicKind::CivilService.index());
    }
    r = MatchRunner::from_snapshot(checkpoint, seats(), false);
    let alliance = Terms {
        alliance: Some(Research),
        ..Default::default()
    };
    assert!(view(&r.sim, A).can_offer_alliance(B, Research));
    offer(&mut r, alliance.clone());
    let declared = start + 1;
    through(&mut r, declared + 23);
    let v = view(&r.sim, A);
    assert!(!v.can_offer_alliance(B, Research));
    assert_eq!(v.iter_deals().count(), 1);
    through(&mut r, declared + 24);
    assert!(view(&r.sim, A).can_offer_alliance(B, Research));
    offer(&mut r, alliance);
    r = restore(&r);
    let renewed = declared + 25;
    through(&mut r, renewed + 29);
    let rel = view(&r.sim, A).relation(B).unwrap();
    assert!(rel.friendship && rel.alliance && rel.open_borders);
    assert!(rel.alliance_points >= 55 * 4);
    r = restore(&r);
    through(&mut r, renewed + 30);
    let rel = view(&r.sim, A).relation(B).unwrap();
    assert!(!rel.friendship && !rel.alliance && !rel.open_borders);
    let notice = r.sim.state().turn();
    r.sim
        .execute(A, Command::Diplomacy(Denounce { target: B }))
        .unwrap();
    let v = view(&r.sim, B);
    assert_eq!(v.denounced_me_on(A), Some(notice));
    assert_eq!(v.grievances_against(A), Some(25));
    assert!(v.can_declare_war_with_cause(A, Formal));
    assert!(!view(&r.sim, A).can_declare_war_with_cause(B, Formal));
    through(&mut r, notice + 4);
    r.sim
        .execute(A, Command::Diplomacy(DeclareWar { target: B }))
        .unwrap();
    assert_eq!(view(&r.sim, B).war_cause(A), Some(Formal));
    assert_eq!(view(&r.sim, B).denounced_me_on(A), None);
    assert_eq!(
        view(&r.sim, A).relation(B).unwrap().representation,
        Representation::None
    );
    through(&mut r, notice + 13);
    assert!(!view(&r.sim, A).can_make_peace(B));
    through(&mut r, notice + 14);
    r.sim
        .execute(A, Command::Diplomacy(MakePeace { target: B }))
        .unwrap();
    assert!(!view(&r.sim, A).can_make_peace(B));
    assert!(view(&r.sim, B).is_at_war(A));
    r = restore(&r);
    through(&mut r, notice + 15);
    let v = view(&r.sim, A);
    use c6_sim::state::diplomacy::GrievanceReason::*;
    let log = v
        .grievance_log(B)
        .unwrap()
        .map(|e| (e.turn, e.amount, e.reason.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        log,
        [(notice, 25, Denounced), (notice + 5, 100, WarDeclared)]
    );
    assert_eq!(v.tension(B).unwrap().score, 125);
    assert_eq!(v.tension(B).unwrap().last_increase, Some(notice + 5));
    assert!(v.can_offer_friendship(B));
    assert_eq!(v.relation(B).unwrap().peace_until, notice + 25);
    assert!(!v.can_declare_war(B));
    through(&mut r, notice + 24);
    assert!(view(&r.sim, A).can_declare_war(B));
}

#[test]
fn reciprocal_requests_keep_private_incursions_and_a_single_signed_balance() {
    use c6_sim::state::diplomacy::{PromiseKind::Settlement, PromiseStatus};
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 13);
        w.set_met(A, B);
        w.set_turn(12);
        for (a, b, turn) in [(A, B, 10), (B, A, 11)] {
            w.player_mut(a).unwrap().diplomatic_favor = 30;
            w.set_promise(
                a,
                b,
                Settlement,
                PromiseStatus {
                    incursion: Some(turn),
                    ..Default::default()
                },
            );
        }
    });
    let request = |target| {
        Command::Diplomacy(RequestPromise {
            target,
            kind: Settlement,
        })
    };
    let refuse = |requester| {
        Command::Diplomacy(AnswerPromise {
            requester,
            kind: Settlement,
            accept: false,
        })
    };
    sim.execute(A, request(B)).unwrap();
    let mut sim = super::pacts::reload(&sim, B, 12);
    assert_eq!(
        view(&sim, B)
            .promise_status(A, Settlement)
            .unwrap()
            .incursion,
        Some(11)
    );
    sim.execute(B, request(A)).unwrap();
    sim.execute(B, refuse(A)).unwrap();
    assert_eq!(view(&sim, B).grievances_against(A), Some(-25));
    assert_eq!(view(&sim, A).grievances_against(B), Some(25));
    assert!(view(&sim, A).can_answer_promise(B, Settlement));
    assert!(!view(&sim, B).can_answer_promise(A, Settlement));
    let mut sim = super::pacts::reload(&sim, A, 13);
    sim.execute(A, refuse(B)).unwrap();
    for (a, b) in [(A, B), (B, A)] {
        let v = view(&sim, a);
        assert_eq!(v.grievances_against(b), Some(0));
        assert_eq!(v.tension(b).unwrap().score, 50);
        assert_eq!(v.tension(b).unwrap().last_increase, Some(13));
        let incidents = v
            .grievance_log(b)
            .unwrap()
            .map(|e| (e.turn, e.initiator, e.target, e.amount))
            .collect::<Vec<_>>();
        assert_eq!(incidents, [(12, B, A, 25), (13, A, B, 25)]);
        assert_eq!(v.player().diplomatic_favor, 30);
        assert!(!v.promise_made_to(b, Settlement).unwrap().accepted);
        assert!(!v.can_request_promise(b, Settlement));
    }
}

#[test]
fn peace_refusal_withdrawal_and_defeat_do_not_resolve_the_treaty() {
    use super::pacts::reload;
    let (mut sim, capital) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        let capital = found(w, B, 13);
        w.set_war(A, B, true);
        w.set_turn(11);
        w.change_weariness(A, B, 2100);
        capital
    });
    let peace = Command::Diplomacy(MakePeace { target: B });
    sim.execute(A, peace.clone()).unwrap();
    assert!(sim.validate(A, &peace).is_err());
    let mut response = reload(&sim, B, 12);
    assert!(!view(&response, B).can_make_peace(A));
    response
        .execute(B, Command::Deal(Decline { from: A }))
        .unwrap();
    sim.execute(A, Command::Deal(Withdraw { to: B })).unwrap();
    for s in [&sim, &response] {
        assert!(view(s, A).can_make_peace(B));
        assert_eq!(view(s, A).relation(B).unwrap().weariness, 2100);
        assert_eq!(view(s, A).relation(B).unwrap().peace_until, 0);
    }
    sim.execute(A, peace).unwrap();
    let mut state = sim.snapshot();
    let mut log = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut log);
    w.transfer_city(capital, A);
    assert_eq!(lifecycle::reconcile_defeats(&mut w), [B]);
    assert!(state.diplomacy().deals().is_empty());
    assert_eq!(state.diplomacy().get(A, B).weariness, 2100);
}

#[test]
fn city_state_peace_is_direct_and_never_creates_an_offer() {
    let (mut sim, ()) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 13);
            found(w, C, 20);
            w.set_war(A, C, true);
            w.set_turn(11);
        },
    );
    assert!(view(&sim, A).can_make_peace(C));
    assert!(view(&sim, A).peace_terms(C).is_none());
    sim.execute(A, Command::Diplomacy(MakePeace { target: C }))
        .unwrap();
    assert!(!view(&sim, A).is_at_war(C));
    assert_eq!(view(&sim, A).iter_deals().count(), 0);
}

#[test]
fn standalone_friendship_and_denouncement_end_after_the_inclusive_deadline() {
    use super::pacts::reload;
    let (mut sim, ()) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 13);
            found(w, C, 20);
            w.set_met(A, B);
            w.player_mut(A).unwrap().set_gold(10000);
        },
    );
    let advance = |sim: &Simulator, turn: u32| {
        let mut sim = reload(sim, C, turn - 1);
        sim.execute(C, Command::EndTurn).unwrap();
        sim
    };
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
    let mut sim = reload(&sim, B, 2);
    sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
    let sim = advance(&sim, 32);
    assert!(!view(&sim, A).can_denounce(B));
    assert!(!view(&sim, B).can_declare_war(A));
    let mut sim = advance(&sim, 33);
    assert!(view(&sim, B).can_offer_friendship(A));
    sim.execute(A, Command::Diplomacy(Denounce { target: B }))
        .unwrap();
    let sim = advance(&sim, 63);
    assert_eq!(view(&sim, B).denounced_me_on(A), Some(33));
    assert_eq!(view(&sim, A).available_mission(B), None);
    assert!(!view(&sim, B).can_offer_friendship(A));
    let sim = advance(&sim, 64);
    assert_eq!(view(&sim, B).denounced_me_on(A), None);
    assert_eq!(view(&sim, A).available_mission(B), Some(Delegation));
    assert!(view(&sim, B).can_offer_friendship(A));
    assert!(!view(&sim, A).can_declare_war_with_cause(B, Formal));
}

#[path = "duel_diplomacy/bilateral.rs"]
mod bilateral;
