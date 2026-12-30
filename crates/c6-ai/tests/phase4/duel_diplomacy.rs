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
    let restored = MatchRunner::from_snapshot(bincode::deserialize(&saved).unwrap(), seats());
    assert_eq!(snapshot, restored.snapshot());
    restored
}
fn through(r: &mut MatchRunner, t: u32) {
    while r.sim.state().turn() <= t {
        let s = r.sim.state();
        if s.active_player() == B && r.sim.obligations(B).is_empty() {
            if c6_sim::diplomacy::missions::pending(s, B, A).is_some() {
                r.sim
                    .execute(
                        B,
                        Command::Diplomacy(AnswerMission {
                            sender: A,
                            accept: true,
                        }),
                    )
                    .unwrap();
                continue;
            }
            if s.diplomacy()
                .deals()
                .iter()
                .any(|d| !d.active && d.from == A && d.to == B)
            {
                r.sim.execute(B, Command::Deal(Accept { from: A })).unwrap();
                continue;
            }
        }
        let (actor, _, decision, _) = r.next_decision(t).unwrap().unwrap();
        r.sim.execute_decision(actor, decision).unwrap();
    }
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
    assert_eq!(
        view(&sim, A)
            .relation(B)
            .map(|rel| sim.state().diplomacy().get(B, A).grievances - rel.grievances),
        None
    );
    assert!(
        view(&sim, A)
            .relation(B)
            .map(|_| sim.state().diplomacy().grievance_log(A, B))
            .is_none()
    );
    assert!(
        view(&sim, A)
            .relation(B)
            .map(|_| sim.state().diplomacy().tension(A, B))
            .is_none()
    );
    assert!(!c6_sim::diplomacy::deals::can_offer_treaty(
        sim.rules(),
        sim.state(),
        A,
        B,
        None,
    ));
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
    w.edit_player(A, |player| player.set_gold(2500));
    c6_sim::visibility::refresh_all(&mut w);
    r = MatchRunner::from_snapshot(checkpoint, seats());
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
    assert_eq!(
        c6_sim::diplomacy::missions::pending(r.sim.state(), B, A),
        Some(Delegation)
    );
    assert!(c6_sim::diplomacy::deals::can_offer_treaty(
        r.sim.rules(),
        r.sim.state(),
        A,
        B,
        None,
    ));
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
    assert!(!c6_sim::diplomacy::statements::can_denounce(
        r.sim.state(),
        A,
        B
    ));
    assert!(!v.can_declare_war(B));

    // Isolate the civic prerequisite without advancing the match clock.
    let mut checkpoint = r.snapshot();
    for seat in [A, B] {
        checkpoint
            .state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_player_facts(seat, |facts| {
                facts
                    .civics
                    .insert(c6_core::CivicKind::CivilService.index())
            });
    }
    r = MatchRunner::from_snapshot(checkpoint, seats());
    let alliance = Terms {
        alliance: Some(Research),
        ..Default::default()
    };
    assert!(c6_sim::diplomacy::deals::can_offer_treaty(
        r.sim.rules(),
        r.sim.state(),
        A,
        B,
        Some(Research),
    ));
    offer(&mut r, alliance.clone());
    let declared = start + 1;
    through(&mut r, declared + 23);
    assert!(!c6_sim::diplomacy::deals::can_offer_treaty(
        r.sim.rules(),
        r.sim.state(),
        A,
        B,
        Some(Research),
    ));
    assert_eq!(
        r.sim
            .state()
            .diplomacy()
            .deals()
            .iter()
            .filter(
                |d| d.partner(A).is_some() && !(d.active && r.sim.state().is_at_war(d.from, d.to))
            )
            .count(),
        1
    );
    through(&mut r, declared + 24);
    assert!(c6_sim::diplomacy::deals::can_offer_treaty(
        r.sim.rules(),
        r.sim.state(),
        A,
        B,
        Some(Research),
    ));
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
    assert_eq!(
        v.relation(A)
            .and_then(|_| r.sim.state().diplomacy().get(A, B).history.denounced_on),
        Some(notice)
    );
    assert_eq!(
        v.relation(A)
            .map(|rel| r.sim.state().diplomacy().get(A, B).grievances - rel.grievances),
        Some(25)
    );
    assert!(v.can_declare_war_with_cause(A, Formal));
    assert!(!view(&r.sim, A).can_declare_war_with_cause(B, Formal));
    through(&mut r, notice + 4);
    r.sim
        .execute(A, Command::Diplomacy(DeclareWar { target: B }))
        .unwrap();
    assert_eq!(
        view(&r.sim, B)
            .relation(A)
            .and_then(|_| r.sim.state().diplomacy().war_cause(B, A)),
        Some(Formal)
    );
    assert_eq!(
        view(&r.sim, B).relation(A).and_then(|_| r
            .sim
            .state()
            .diplomacy()
            .get(A, B)
            .history
            .denounced_on),
        None
    );
    assert_eq!(
        view(&r.sim, A).relation(B).unwrap().representation,
        Representation::None
    );
    through(&mut r, notice + 13);
    assert!(!c6_sim::diplomacy::can_make_peace(r.sim.state(), A, B).is_ok());
    through(&mut r, notice + 14);
    r.sim
        .execute(A, Command::Diplomacy(MakePeace { target: B }))
        .unwrap();
    assert!(!c6_sim::diplomacy::can_make_peace(r.sim.state(), A, B).is_ok());
    assert!(view(&r.sim, B).is_at_war(A));
    r = restore(&r);
    through(&mut r, notice + 15);
    let v = view(&r.sim, A);
    use c6_sim::state::diplomacy::GrievanceReason::*;
    let log = v
        .relation(B)
        .map(|_| r.sim.state().diplomacy().grievance_log(A, B))
        .unwrap()
        .map(|e| (e.turn, e.amount, e.reason.clone()))
        .collect::<Vec<_>>();
    assert_eq!(
        log,
        [(notice, 25, Denounced), (notice + 5, 100, WarDeclared)]
    );
    assert_eq!(
        v.relation(B)
            .map(|_| r.sim.state().diplomacy().tension(A, B))
            .unwrap()
            .score,
        125
    );
    assert_eq!(
        v.relation(B)
            .map(|_| r.sim.state().diplomacy().tension(A, B))
            .unwrap()
            .last_increase,
        Some(notice + 5)
    );
    assert!(c6_sim::diplomacy::deals::can_offer_treaty(
        r.sim.rules(),
        r.sim.state(),
        A,
        B,
        None,
    ));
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
            w.edit_player(a, |player| player.diplomatic_favor = 30);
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
    sim.execute(B, request(A)).unwrap();
    sim.execute(B, refuse(A)).unwrap();
    assert_eq!(
        view(&sim, B)
            .relation(A)
            .map(|rel| sim.state().diplomacy().get(A, B).grievances - rel.grievances),
        Some(-25)
    );
    assert_eq!(
        view(&sim, A)
            .relation(B)
            .map(|rel| sim.state().diplomacy().get(B, A).grievances - rel.grievances),
        Some(25)
    );
    assert!(c6_sim::diplomacy::statements::can_answer(
        sim.state(),
        A,
        B,
        Settlement
    ));
    assert!(!c6_sim::diplomacy::statements::can_answer(
        sim.state(),
        B,
        A,
        Settlement
    ));
    let mut sim = super::pacts::reload(&sim, A, 13);
    sim.execute(A, refuse(B)).unwrap();
    for (a, b) in [(A, B), (B, A)] {
        let v = view(&sim, a);
        assert_eq!(
            v.relation(b)
                .map(|rel| sim.state().diplomacy().get(b, a).grievances - rel.grievances),
            Some(0)
        );
        assert_eq!(
            v.relation(b)
                .map(|_| sim.state().diplomacy().tension(a, b))
                .unwrap()
                .score,
            50
        );
        assert_eq!(
            v.relation(b)
                .map(|_| sim.state().diplomacy().tension(a, b))
                .unwrap()
                .last_increase,
            Some(13)
        );
        let incidents = v
            .relation(b)
            .map(|_| sim.state().diplomacy().grievance_log(a, b))
            .unwrap()
            .map(|e| (e.turn, e.initiator, e.target, e.amount))
            .collect::<Vec<_>>();
        assert_eq!(incidents, [(12, B, A, 25), (13, A, B, 25)]);
        assert_eq!(v.player().diplomatic_favor, 30);
        assert!(!c6_sim::diplomacy::statements::can_request(
            sim.state(),
            a,
            b,
            Settlement
        ));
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
    assert!(!c6_sim::diplomacy::can_make_peace(response.state(), B, A).is_ok());
    response
        .execute(B, Command::Deal(Decline { from: A }))
        .unwrap();
    sim.execute(A, Command::Deal(Withdraw { to: B })).unwrap();
    for s in [&sim, &response] {
        assert!(c6_sim::diplomacy::can_make_peace(s.state(), A, B).is_ok());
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
    assert!(c6_sim::diplomacy::can_make_peace(sim.state(), A, C).is_ok());
    assert!(c6_sim::diplomacy::conquest::peace_terms(sim.state(), A, C).is_none());
    sim.execute(A, Command::Diplomacy(MakePeace { target: C }))
        .unwrap();
    assert!(!view(&sim, A).is_at_war(C));
    assert_eq!(sim.state().diplomacy().deals().iter().filter(|d|d.partner(A).is_some() && !(d.active && sim.state().is_at_war(d.from,d.to))).count(), 0);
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
            w.edit_player(A, |player| player.set_gold(10000));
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
    assert!(!c6_sim::diplomacy::statements::can_denounce(
        sim.state(),
        A,
        B
    ));
    assert!(!view(&sim, B).can_declare_war(A));
    let mut sim = advance(&sim, 33);
    assert!(c6_sim::diplomacy::deals::can_offer_treaty(
        sim.rules(),
        sim.state(),
        B,
        A,
        None,
    ));
    sim.execute(A, Command::Diplomacy(Denounce { target: B }))
        .unwrap();
    let sim = advance(&sim, 63);
    assert_eq!(
        view(&sim, B).relation(A).and_then(|_| sim
            .state()
            .diplomacy()
            .get(A, B)
            .history
            .denounced_on),
        Some(33)
    );
    assert_eq!(
        c6_sim::diplomacy::missions::available(sim.state(), A, B),
        None
    );
    assert!(!c6_sim::diplomacy::deals::can_offer_treaty(
        sim.rules(),
        sim.state(),
        B,
        A,
        None,
    ));
    let sim = advance(&sim, 64);
    assert_eq!(
        view(&sim, B).relation(A).and_then(|_| sim
            .state()
            .diplomacy()
            .get(A, B)
            .history
            .denounced_on),
        None
    );
    assert_eq!(
        c6_sim::diplomacy::missions::available(sim.state(), A, B),
        Some(Delegation)
    );
    assert!(c6_sim::diplomacy::deals::can_offer_treaty(
        sim.rules(),
        sim.state(),
        B,
        A,
        None,
    ));
    assert!(!view(&sim, A).can_declare_war_with_cause(B, Formal));
}

#[path = "duel_diplomacy/bilateral.rs"]
mod bilateral;
