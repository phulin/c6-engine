use super::pacts::reload;
use super::*;
use c6_core::UnitKind;
use c6_sim::state::diplomacy::{
    PromiseKind::{self, *},
    WarCause,
};
use c6_sim::{DiplomacyOrder, UnitOrder};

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
    c6_sim::diplomacy::statements::can_request(sim.state(), actor, target, kind)
}

#[test]
fn generated_regions_and_rng_streams_are_independent_of_barbarian_activation() {
    for seed in [1701, 23] {
        let cfg = c6_sim::MatchConfig {
            game: c6_sim::GameSettings {
                seed,
                map_seed: seed,
                ..Default::default()
            },
            roster: c6_sim::Roster {
                barbarians: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let ordinary = Simulator::new_stock(cfg).unwrap();
        let camps = Simulator::new_stock(c6_sim::MatchConfig {
            roster: c6_sim::Roster {
                barbarians: true,
                ..cfg.roster
            },
            ..cfg
        })
        .unwrap();
        assert_eq!(ordinary.state().rng(), camps.state().rng());
        let labels = ordinary.state().board().camp_regions();
        assert!(labels.iter().any(|&r| r != 0));
        assert_eq!(labels, camps.state().board().camp_regions());
    }
}

#[test]
fn settling_within_eight_needs_a_primary_region_and_excludes_capitals_war_and_allies() {
    use c6_sim::state::diplomacy::{Deal, Terms};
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
            w.set_diplomatic_favor(A, 30);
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
            w.set_diplomatic_favor(A, 60);
            w.grant_civic(A, c6_core::CivicKind::EarlyEmpire);
            [18, 14, 6].map(|x| spawn(w, B, UnitKind::Settler, x))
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
        assert!(c6_sim::diplomacy::statements::can_answer(
            sim.state(),
            B,
            A,
            Settlement
        ));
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
        sim.execute(C, Command::EndTurn).unwrap();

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
    sim.execute(C, Command::EndTurn).unwrap();

    assert!(!may_ask(&sim, A, B, Settlement));
    let mut sim = reload(&sim, B, 41);
    sim.execute(B, settle(third)).unwrap();
    assert_eq!(sim.state().diplomacy().get(B, A).grievances, 0);
    assert!(may_ask(&sim, A, B, Settlement));
}

#[test]
fn border_warning_is_automatic_and_only_the_recipient_can_answer_or_declare() {
    use DiplomacyOrder::{AnswerPromise, DeclareWarWithCause};
    use c6_rules::Difficulty;
    use c6_sim::state::diplomacy::{Deal, Terms};
    for friendship in [false, true] {
        let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 18);
            w.set_turn(11);
            w.set_met(A, B);
            w.set_human_difficulty(B, Some(Difficulty::Prince));
            if friendship {
                w.add_deal(Deal {
                    from: A,
                    to: B,
                    active: true,
                    expires: 30,
                    terms: Terms {
                        friendship: true,
                        ..Default::default()
                    },
                });
            }
            let units = [
                spawn(w, B, UnitKind::Warrior, 5),
                spawn(w, B, UnitKind::Archer, 6),
                spawn(w, B, UnitKind::BatteringRam, 5),
            ];
            w.observe_armies(A, &units, true);
        });
        assert!(sim.execute(A, ask(B, Troops)).is_err());
        sim.execute(A, Command::ForceEndTurn).unwrap();

        assert!(!c6_sim::diplomacy::statements::can_denounce(
            sim.state(),
            B,
            A
        ));

        let accept = |accept| AnswerPromise {
            requester: A,
            kind: Troops,
            accept,
        };
        let war = DeclareWarWithCause {
            target: A,
            cause: WarCause::Surprise,
        };
        for choice in [accept(true), war.clone(), accept(false)] {
            if friendship && choice == war {
                continue;
            }
            let mut copy = reload(&sim, B, 11);
            copy.execute(B, Command::Diplomacy(choice.clone())).unwrap();
            let recipient = PlayerView::from_simulator(&copy, B).unwrap();
            assert_eq!(recipient.is_at_war(A), choice == war);
            if choice == war {
                assert_eq!(
                    recipient
                        .relation(A)
                        .and_then(|_| copy.state().diplomacy().war_cause(B, A)),
                    Some(WarCause::Surprise)
                );
            } else {
                assert_eq!(
                    recipient
                        .relation(A)
                        .map(|rel| copy.state().diplomacy().get(A, B).grievances - rel.grievances),
                    Some(0)
                );
            }
            assert!(copy.execute(B, answer(A, Troops, true)).is_err());
        }
    }
}
