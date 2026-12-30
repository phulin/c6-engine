use super::pacts::reload;
use super::*;
use c6_core::{BeliefId, CivicKind, UnitKind};
use c6_rules::{Age, Channel, Dedication, Era, Leader};
use c6_sim::state::diplomacy::{Deal, Terms, WarCause, WarCause::*};
use c6_sim::{DiplomacyOrder, ReligionOrder};

const MAJOR: PlayerKind = PlayerKind::Major;
const MINOR: PlayerKind = PlayerKind::CityState;

fn view(sim: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, A).unwrap()
}
fn war(cause: WarCause) -> Command {
    Command::Diplomacy(DiplomacyOrder::DeclareWarWithCause { target: B, cause })
}
fn pair(setup: impl FnOnce(&mut WorldMut<'_>)) -> Simulator {
    scenario(&[MAJOR, MAJOR, MINOR], |w| {
        found(w, A, 2);
        found(w, B, 12);
        found(w, C, 20);
        w.set_met(A, B);
        w.set_turn(10);
        setup(w);
    })
    .0
}
fn activate(sim: &Simulator, turn: u32) -> Simulator {
    let last = PlayerId::new((sim.state().players().slot_count() - 1) as _);
    let mut next = reload(sim, last, turn - 1);
    next.execute(last, Command::EndTurn).unwrap();
    assert_eq!(next.state().turn(), turn);
    next
}

#[test]
fn generic_war_uses_formal_after_five_turns_and_immediately_for_recipient() {
    let mut sim = pair(|_| {});
    assert_eq!(
        c6_sim::state::diplomacy::WarCause::DECLARATIONS
            .into_iter()
            .filter(|&cause| view(&sim).can_declare_war_with_cause(B, cause))
            .collect::<Vec<_>>(),
        [Surprise]
    );
    for cause in [DefensivePact, Suzerain(B), Formal, GoldenAge] {
        assert!(sim.execute(A, war(cause)).is_err());
    }
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
    )
    .unwrap();
    assert_eq!(sim.state().diplomacy().get(A, B).grievances, 25);
    assert!(!c6_sim::diplomacy::statements::can_denounce(
        sim.state(),
        view(&sim).actor(),
        B
    ));
    let mut early = reload(&sim, A, 14);
    assert!(early.execute(A, war(Formal)).is_err());
    early
        .execute(
            A,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
        )
        .unwrap();
    assert_eq!(early.state().diplomacy().war_cause(A, B), Some(Surprise));
    assert_eq!(early.state().players().get(A).unwrap().ages.era_score, 0);
    for (a, b, turn) in [(A, B, 15), (B, A, 10)] {
        let mut due = reload(&sim, a, turn);
        due.execute(
            a,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: b }),
        )
        .unwrap();
        let d = due.state().diplomacy();
        assert_eq!(d.war_cause(A, B), Some(Formal));
        assert_eq!(due.state().players().get(a).unwrap().ages.era_score, 0);
        assert_eq!(d.get(a, b).grievances, if a == A { 125 } else { 100 });
        assert_eq!(d.get(A, B).history.denounced_on, None);
    }
    assert!(view(&activate(&sim, 40)).can_declare_war_with_cause(B, Formal));
}

#[test]
fn canada_bans_surprise_in_both_directions_including_minor_targets() {
    for owner in [A, B] {
        let mut sim = pair(|w| {
            w.set_met(A, C);
            w.edit_player_facts(owner, |facts| facts.leader = Some(Leader::Laurier));
        });
        assert!(!view(&sim).can_declare_war(B));
        assert_eq!(view(&sim).can_declare_war(C), owner != A);
        assert!(
            sim.execute(
                A,
                Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B })
            )
            .is_err()
        );
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        )
        .unwrap();
    }
}

#[test]
fn to_arms_needs_golden_or_heroic_and_a_denouncement_but_no_delay() {
    for (age, dedication, allowed) in [
        (Age::Normal, true, false),
        (Age::Golden, false, false),
        (Age::Golden, true, true),
        (Age::Heroic, true, true),
    ] {
        let mut sim = pair(|w| {
            w.edit_player_facts(A, |p| {
                p.ages.age = age;
                if dedication {
                    p.ages.dedications.insert(Dedication::ToArms as usize);
                }
            })
        });
        assert!(sim.execute(A, war(GoldenAge)).is_err());
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        )
        .unwrap();
        assert_eq!(view(&sim).can_declare_war_with_cause(B, GoldenAge), allowed);
        assert_eq!(sim.execute(A, war(GoldenAge)).is_ok(), allowed);
        assert_eq!(
            sim.state().players().get(A).unwrap().ages.era_score,
            2 * u32::from(allowed)
        );
        if allowed {
            assert_eq!(sim.state().diplomacy().get(A, B).grievances, 50);
            assert!(
                sim.state()
                    .players()
                    .get(A)
                    .unwrap()
                    .civic_boosts
                    .contains(CivicKind::Nationalism.index())
            );
        }
    }
}

#[test]
fn territorial_requires_two_own_cities_and_chandragupta_unlocks_early() {
    let r = stock_rules();
    for (second, leader, allowed) in [
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let mut sim = pair(|w| {
            if second {
                found(w, A, 7);
            }
            spawn(w, A, UnitKind::Warrior, 3);
            w.edit_player_facts(A, |p| {
                if leader {
                    p.leader = Some(Leader::Chandragupta);
                }
                p.civics.insert(CivicKind::MilitaryTraining.index());
            });
        });
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        )
        .unwrap();
        let mut sim = reload(&sim, A, 15);
        assert_eq!(sim.execute(A, war(Territorial)).is_ok(), allowed);
        if allowed {
            assert_eq!(sim.state().diplomacy().get(A, B).grievances, 100);
            for (turn, bonus) in [(15, 2), (25, 2), (26, 0)] {
                let resumed = reload(&sim, A, turn);
                let s = resumed.state();
                let (_, u) = s
                    .units()
                    .iter()
                    .find(|(_, u)| u.kind == UnitKind::Warrior)
                    .unwrap();
                assert_eq!(
                    c6_sim::modifiers::unit_bonus(r, s, u, Channel::MovementAllowance),
                    bonus
                );
            }
        }
    }
}

#[test]
fn era_gap_and_distinct_tier_three_governments_gate_late_wars() {
    let r = stock_rules();
    let gov = |key: &str| r.governments.iter().find(|g| g.key == key).unwrap().kind;
    for (era, other, colonial, ideological) in [
        (Era::Medieval, "democracy", true, false),
        (Era::Classical, "fascism", false, true),
        (Era::Medieval, "monarchy", true, false),
    ] {
        let mut sim = pair(|w| {
            w.edit_player(B, |player| player.set_government(gov(other)));
            w.edit_player(A, |p| {
                p.set_government(gov("democracy"));
            });
            w.edit_player_facts(A, |p| {
                p.era = era;
                p.civics.insert(CivicKind::Nationalism.index());
                p.civics.insert(CivicKind::Ideology.index());
            });
        });
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        )
        .unwrap();
        let sim = reload(&sim, A, 15);
        assert_eq!(view(&sim).can_declare_war_with_cause(B, Colonial), colonial);
        assert_eq!(
            view(&sim).can_declare_war_with_cause(B, Ideological),
            ideological
        );
    }
}

#[test]
fn protectorate_needs_actual_suzerainty_and_an_active_attack() {
    for (envoys, war_on_minor) in [(2, true), (3, true), (3, false)] {
        let mut sim = pair(|w| {
            w.edit_player_facts(A, |facts| {
                facts.civics.insert(CivicKind::DefensiveTactics.index())
            });
            w.set_met(A, C);
            w.add_envoys(A, C, envoys);
            if war_on_minor {
                w.begin_war(B, C, Surprise);
            }
        });
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        )
        .unwrap();
        let allowed = envoys == 3 && war_on_minor;
        assert_eq!(
            view(&sim).can_declare_war_with_cause(B, Protectorate),
            allowed
        );
        assert_eq!(sim.execute(A, war(Protectorate)).is_ok(), allowed);
        if allowed {
            assert_eq!(sim.state().diplomacy().get(A, B).grievances, 25);
        }
    }
}

#[test]
fn reconquest_and_liberation_distinguish_own_city_from_friends_city() {
    for prior in [A, C] {
        let (mut sim, _) = scenario(&[MAJOR; 3], |w| {
            found(w, A, 1);
            let city = found(w, B, 7);
            found(w, C, 19);
            w.edit_city(city, |c| c.owner_before_occupation = Some(prior));
            w.set_occupation_claim(B, prior, true);
            w.set_met(A, B);
            w.set_met(A, C);
            w.add_deal(Deal {
                from: A,
                to: C,
                active: true,
                expires: 30,
                terms: Terms {
                    friendship: true,
                    ..Default::default()
                },
            });
            w.edit_player_facts(A, |p| {
                p.leader = Some(Leader::RobertTheBruce);
                p.civics.insert(CivicKind::DefensiveTactics.index());
            });
        });
        assert!(!c6_sim::diplomacy::statements::can_denounce(
            sim.state(),
            view(&sim).actor(),
            C
        ));
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        )
        .unwrap();
        let mut sim = reload(&sim, A, 10);
        assert_eq!(
            view(&sim).can_declare_war_with_cause(B, Reconquest),
            prior == A
        );
        assert_eq!(
            view(&sim).can_declare_war_with_cause(B, Liberation),
            prior == C
        );
        sim.execute(A, war(if prior == A { Reconquest } else { Liberation }))
            .unwrap();
        assert_eq!(sim.state().diplomacy().get(A, B).grievances, 25);
    }
}

fn incursion() -> (Simulator, [UnitId; 3]) {
    let (mut sim, units) = scenario(&[MAJOR, MAJOR, MAJOR, MINOR], |w| {
        let a = found(w, A, 1);
        let b = found(w, B, 20);
        found(w, C, 23);
        found(w, PlayerId::new(3), 8);
        let faith = |w: &mut WorldMut<'_>, founder, holy_city| {
            w.insert_religion(c6_sim::state::Religion {
                id: c6_core::ReligionId::NONE,
                founder,
                holy_city,
                founder_belief: BeliefId::Tithe,
                follower_belief: BeliefId::WorkEthic,
                worship: None,
                enhancer: None,
            })
        };
        faith(w, A, a);
        let foreign = faith(w, B, b);
        w.set_met(A, B);
        w.set_turn(10);
        w.set_active_player(B);
        {
            w.edit_player(A, |p| {
                p.diplomatic_favor = 30;
            });
            w.edit_player_facts(A, |p| {
                p.civics.insert(CivicKind::DiplomaticService.index());
                p.civics.insert(CivicKind::EarlyEmpire.index());
            });
        }
        [6, 11, 16].map(|x| {
            found(w, A, x);
            let u = spawn(w, B, UnitKind::Missionary, x - 1);
            w.edit_unit(u, |u| u.religion = Some(foreign));
            u
        })
    });
    assert!(!c6_sim::diplomacy::statements::can_request(
        sim.state(),
        view(&sim).actor(),
        B,
        c6_sim::state::diplomacy::PromiseKind::Conversion
    ));
    sim.execute(
        B,
        Command::Religion(ReligionOrder::SpreadReligion { unit: units[0] }),
    )
    .unwrap();
    (reload(&sim, A, 11), units)
}

#[test]
fn attributed_conversion_triggers_holy_war_and_incursion_expires_separately() {
    let (mut sim, _) = incursion();
    assert!(c6_sim::diplomacy::statements::can_request(
        sim.state(),
        view(&sim).actor(),
        B,
        c6_sim::state::diplomacy::PromiseKind::Conversion
    ));
    sim = reload(&sim, A, 61);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
    )
    .unwrap();
    sim = reload(&sim, A, 66);
    sim.execute(A, war(Holy)).unwrap();
    assert_eq!(sim.state().diplomacy().get(A, B).grievances, 75);
}

fn answer(accept: bool) -> (Simulator, [UnitId; 3]) {
    let (mut sim, units) = incursion();
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::RequestPromise {
            kind: c6_sim::state::diplomacy::PromiseKind::Conversion,
            target: B,
        }),
    )
    .unwrap();
    assert!(!c6_sim::diplomacy::statements::can_request(
        sim.state(),
        view(&sim).actor(),
        B,
        c6_sim::state::diplomacy::PromiseKind::Conversion
    ));
    assert_eq!(sim.state().players().get(A).unwrap().diplomatic_favor, 0);
    sim = reload(&sim, B, 11);
    assert!(c6_sim::diplomacy::statements::can_answer(
        sim.state(),
        B,
        A,
        c6_sim::state::diplomacy::PromiseKind::Conversion
    ));
    sim.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::AnswerPromise {
            kind: c6_sim::state::diplomacy::PromiseKind::Conversion,
            requester: A,
            accept,
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state()
            .players()
            .get(if accept { B } else { A })
            .unwrap()
            .diplomatic_favor,
        30
    );
    assert_eq!(
        sim.state().diplomacy().get(B, A).grievances,
        if accept { 0 } else { 25 }
    );
    (sim, units)
}

#[test]
fn refusal_refunds_favor_but_only_a_breach_grants_retribution_at_activation() {
    for accept in [true, false] {
        let (sim, units) = answer(accept);
        let mut sim = reload(&sim, B, 12);
        sim.execute(
            B,
            Command::Religion(ReligionOrder::SpreadReligion { unit: units[1] }),
        )
        .unwrap();
        assert_eq!(
            sim.state().diplomacy().get(B, A).grievances,
            if accept { 100 } else { 50 }
        );
        assert_eq!(
            sim.state().diplomacy().get(A, B).history.broken_promise_on,
            None
        );
        sim.execute(
            B,
            Command::Religion(ReligionOrder::SpreadReligion { unit: units[2] }),
        )
        .unwrap();
        assert_eq!(
            sim.state().diplomacy().get(B, A).grievances,
            if accept { 150 } else { 75 }
        );
        use c6_sim::state::diplomacy::GrievanceReason::*;
        let entries = view(&sim)
            .relation(B)
            .map(|_| sim.state().diplomacy().grievance_log(view(&sim).actor(), B))
            .unwrap()
            .map(|e| (e.turn, e.amount, e.reason.clone()))
            .collect::<Vec<_>>();
        if accept {
            assert_eq!(entries, [(12, 100, PromiseBroken), (12, 50, PromiseBroken)]);
        } else {
            assert_eq!(
                entries,
                [
                    (11, 25, PromiseRefused),
                    (12, 25, BehaviorContinued),
                    (12, 25, BehaviorContinued)
                ]
            );
        }
        sim = activate(&sim, 13);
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
            view(&reload(&sim, A, 42)).can_declare_war_with_cause(B, Retribution),
            accept
        );
        assert!(!view(&reload(&sim, A, 43)).can_declare_war_with_cause(B, Retribution));
        sim = reload(&sim, A, 18);
        assert_eq!(sim.execute(A, war(Retribution)).is_ok(), accept);
    }
}

#[test]
fn accepted_promise_allows_the_same_turn_and_expires_on_requesters_thirtieth_turn() {
    let (mut sim, units) = answer(true);
    sim.execute(
        B,
        Command::Religion(ReligionOrder::SpreadReligion { unit: units[1] }),
    )
    .unwrap();
    assert_eq!(sim.state().diplomacy().get(B, A).grievances, 0);
    sim = activate(&sim, 41);
    assert!(
        sim.state()
            .diplomacy()
            .promise(A, B, c6_sim::state::diplomacy::PromiseKind::Conversion)
            .promise
            .unwrap()
            .expired
    );
    sim = reload(&sim, B, 41);
    sim.execute(
        B,
        Command::Religion(ReligionOrder::SpreadReligion { unit: units[2] }),
    )
    .unwrap();
    assert_eq!(sim.state().diplomacy().get(B, A).grievances, 0);
}
