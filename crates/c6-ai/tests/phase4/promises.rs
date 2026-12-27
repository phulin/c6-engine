use super::pacts::reload;
use super::*;
use c6_sim::{DiplomacyOrder, UnitOrder};
use c6_state::diplomacy::{
    PromiseKind::{self, *},
    WarCause,
};

fn settle(unit: UnitId) -> Command {
    Command::Unit(UnitOrder::FoundCity {
        settler: unit,
        name: "Outpost".into(),
    })
}
fn ask(target: PlayerId, kind: PromiseKind) -> Command {
    Command::Diplomacy(DiplomacyOrder::RequestPromise { target, kind })
}
fn answer(requester: PlayerId, kind: PromiseKind, accept: bool) -> Command {
    Command::Diplomacy(DiplomacyOrder::AnswerPromise {
        requester,
        kind,
        accept,
    })
}
fn may_ask(sim: &Simulator, actor: PlayerId, target: PlayerId, kind: PromiseKind) -> bool {
    PlayerView::from_simulator(sim, actor)
        .unwrap()
        .can_request_promise(target, kind)
}

#[test]
fn generated_regions_and_rng_streams_are_independent_of_barbarian_activation() {
    for seed in [1701, 23] {
        let cfg = c6_sim::MatchConfig {
            seed,
            map_seed: seed,
            barbarians: false,
            ..Default::default()
        };
        let ordinary = Simulator::new_stock(cfg);
        let camps = Simulator::new_stock(c6_sim::MatchConfig {
            barbarians: true,
            ..cfg
        });
        assert_eq!(ordinary.state().rng(), camps.state().rng());
        let labels = ordinary.state().board().camp_regions();
        assert!(labels.iter().any(|&r| r != 0));
        assert_eq!(labels, camps.state().board().camp_regions());
    }
}

#[test]
fn settling_within_eight_needs_a_primary_region_and_excludes_capitals_war_and_allies() {
    use c6_state::diplomacy::{Deal, Terms};
    for (distance, edge, capital, war, allied, allowed) in [
        (8, 3, false, false, false, true),
        (9, 3, false, false, false, false),
        (8, 4, false, false, false, false),
        (8, 3, true, false, false, false),
        (8, 3, false, true, false, false),
        (8, 3, false, false, true, false),
    ] {
        let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            let mut regions = vec![1; 192];
            regions[plot(2 + edge).index()] = 2;
            regions[plot(2 + distance).index()] = 2;
            // Even a region too small to spawn camps counts for settlements.
            w.set_map_regions(regions, vec![true, false]);
            found(w, A, 2);
            if !capital {
                found(w, B, 21);
            }
            w.set_met(A, B);
            w.set_turn(11);
            if war {
                w.begin_war(A, B, WarCause::Formal);
            }
            if allied {
                w.add_deal(Deal {
                    from: A,
                    to: B,
                    active: true,
                    expires: 41,
                    terms: Terms {
                        alliance: Some(c6_rules::Alliance::Research),
                        ..Default::default()
                    },
                });
            }
            w.player_mut(A).unwrap().set_diplomatic_favor(30);
            found(w, B, 2 + distance);
        });
        let d = sim.state().diplomacy();
        assert_eq!(d.promise(A, B, Settlement).incursion, allowed.then_some(11));
        assert!(d.promise(B, A, Settlement).incursion.is_none());
        assert_eq!(may_ask(&sim, A, B, Settlement), allowed);
        assert_eq!(may_ask(&reload(&sim, A, 61), A, B, Settlement), allowed);
        assert!(!may_ask(&reload(&sim, A, 62), A, B, Settlement));
    }
}

fn nearby() -> (Simulator, [UnitId; 2]) {
    let (mut sim, [first, second, third]) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            w.set_camp_regions(vec![1; 192]);
            found(w, A, 10);
            found(w, B, 22);
            found(w, C, 1);
            w.set_met(A, B);
            w.set_turn(10);
            w.set_active_player(B);
            let mut p = w.player_mut(A).unwrap();
            p.set_diplomatic_favor(60);
            p.insert_civic(stock_rules().1.c_early_empire);
            [18, 14, 6].map(|x| spawn(w, B, stock_rules().1.settler, x))
        },
    );
    sim.execute(B, settle(first)).unwrap();
    (reload(&sim, A, 11), [second, third])
}

#[test]
fn settlement_refusal_and_repeated_breach_apply_different_grievances_and_retribution() {
    for accept in [true, false] {
        let (mut sim, [second, third]) = nearby();
        assert!(may_ask(&sim, A, B, Settlement));
        for kind in [Conversion, Excavation, Espionage] {
            assert!(!may_ask(&sim, A, B, kind));
        }
        sim.execute(A, ask(B, Settlement)).unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().diplomatic_favor, 30);
        let before = sim.snapshot();
        assert!(sim.execute(A, ask(B, Settlement)).is_err());
        assert_eq!(&before, sim.state());
        let mut sim = reload(&sim, B, 11);
        assert!(sim.validate(B, &answer(A, Excavation, accept)).is_err());
        assert!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .can_answer_promise(A, Settlement)
        );
        sim.execute(B, answer(A, Settlement, accept)).unwrap();
        assert_eq!(
            sim.state()
                .players()
                .get(if accept { B } else { A })
                .unwrap()
                .diplomatic_favor,
            if accept { 30 } else { 60 }
        );
        assert!(!may_ask(&sim, A, B, Settlement));
        let mut sim = reload(&sim, B, 12);
        sim.execute(B, settle(second)).unwrap();
        assert!(may_ask(&sim, A, B, Settlement));
        assert_eq!(
            sim.state().diplomacy().get(B, A).grievances,
            if accept { 100 } else { 50 }
        );
        sim.execute(B, settle(third)).unwrap();
        assert_eq!(
            sim.state().diplomacy().get(B, A).grievances,
            if accept { 150 } else { 75 }
        );
        let mut sim = reload(&sim, C, 12);
        let report = sim.execute(C, Command::EndTurn).unwrap();
        let expected = if accept {
            GameEvent::PromiseBroken {
                requester: A,
                target: B,
                kind: Settlement,
            }
        } else {
            GameEvent::PromiseRepeated {
                requester: A,
                target: B,
                kind: Settlement,
            }
        };
        assert!(report.events.contains(&expected));
        assert_eq!(
            sim.state().diplomacy().get(A, B).history.broken_promise_on,
            accept.then_some(13)
        );
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        )
        .unwrap();
        assert_eq!(
            PlayerView::from_simulator(&reload(&sim, A, 18), A)
                .unwrap()
                .can_declare_war_with_cause(B, WarCause::Retribution),
            accept
        );
    }
}

#[test]
fn same_turn_settlement_and_fulfilment_do_not_allow_reusing_an_old_incursion() {
    let (mut sim, [second, third]) = nearby();
    sim.execute(A, ask(B, Settlement)).unwrap();
    let mut sim = reload(&sim, B, 11);
    sim.execute(B, answer(A, Settlement, true)).unwrap();
    sim.execute(B, settle(second)).unwrap();
    assert_eq!(sim.state().diplomacy().get(B, A).grievances, 0);
    let mut sim = reload(&sim, C, 40);
    let report = sim.execute(C, Command::EndTurn).unwrap();
    assert!(report.events.contains(&GameEvent::PromiseKept {
        requester: A,
        target: B,
        kind: Settlement
    }));
    assert!(!may_ask(&sim, A, B, Settlement));
    let mut sim = reload(&sim, B, 41);
    sim.execute(B, settle(third)).unwrap();
    assert_eq!(sim.state().diplomacy().get(B, A).grievances, 0);
    assert!(may_ask(&sim, A, B, Settlement));
}
