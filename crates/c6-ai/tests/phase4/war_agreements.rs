use super::{
    pacts::{agreement, reload},
    *,
};
use c6_core::CivicKind;
use c6_rules::{Age, Alliance, Dedication};
use c6_sim::diplomacy::{
    agreements::Kind::{self, *},
    deals::Order::{Accept, Offer},
};
use c6_sim::state::diplomacy::{
    Payment, Terms, WarAgreement,
    WarCause::{self, *},
};
use c6_sim::{CityOrder, DiplomacyOrder, MovementOrder};

const D: PlayerId = PlayerId::new(3);
const E: PlayerId = PlayerId::new(4);
const MAJOR: PlayerKind = PlayerKind::Major;
fn game<T>(setup: impl FnOnce(&mut WorldMut<'_>) -> T) -> (Simulator, T) {
    scenario(&[MAJOR, MAJOR, MAJOR, MAJOR, PlayerKind::CityState], |w| {
        for (id, x) in [(A, 2), (B, 6), (C, 10), (D, 15), (E, 21)] {
            found(w, id, x);
        }
        for (a, b) in [(A, B), (A, C), (B, C), (A, D), (B, D), (C, D)] {
            w.set_met(a, b);
        }
        w.set_turn(10);
        setup(w)
    })
}
fn trade(w: &mut WorldMut<'_>, who: PlayerId) {
    w.player_mut(who)
        .unwrap()
        .civics
        .insert(CivicKind::ForeignTrade.index());
}
fn denounced(w: &mut WorldMut<'_>, by: PlayerId, target: PlayerId, turn: u32) {
    let mut history = w.state().diplomacy().get(by, target).history;
    history.denounced_on = Some(turn);
    w.set_diplomatic_history(by, target, history);
}
fn cause(cause: WarCause) -> WarAgreement {
    WarAgreement { target: C, cause }
}
fn joint(c: WarCause) -> Terms {
    Terms {
        joint_war: Some(cause(c)),
        ..Default::default()
    }
}
fn join(c: WarCause) -> Payment {
    Payment {
        third_party_war: Some(cause(c)),
        ..Default::default()
    }
}
fn offer(t: Terms) -> Command {
    Command::Deal(Offer { to: B, terms: t })
}
fn accept() -> Command {
    Command::Deal(Accept { from: A })
}
fn view(s: &Simulator, actor: PlayerId) -> PlayerView<'_> {
    PlayerView::from_simulator(s, actor).unwrap()
}
fn options(s: &Simulator, kind: Kind) -> Vec<WarCause> {
    causes(s, A, B, kind)
}
fn causes(s: &Simulator, from: PlayerId, to: PlayerId, kind: Kind) -> Vec<WarCause> {
    WarCause::DECLARATIONS
        .into_iter()
        .chain([DefensivePact, Emergency])
        .filter(|&cause| {
            c6_sim::diplomacy::agreements::available(
                s.rules(),
                s.state(),
                from,
                to,
                kind,
                WarAgreement { target: C, cause },
            )
        })
        .collect()
}
fn boundary(s: &Simulator, t: u32) -> Simulator {
    let mut sim = reload(s, E, t - 1);
    sim.execute(E, Command::EndTurn).unwrap();
    assert_eq!(sim.state().turn(), t);
    sim
}

#[test]
fn joint_war_needs_foreign_trade_and_one_current_justification_but_both_must_be_free_to_fight() {
    for mode in 0..8 {
        let (mut s, ()) = game(|w| {
            if mode != 1 {
                trade(w, A);
            }
            if mode != 2 {
                denounced(w, B, C, if mode == 3 { 6 } else { 5 });
            }
            match mode {
                4 => agreement(w, A, C, None),
                5 => agreement(w, B, C, Some(Alliance::Religious)),
                6 => {
                    w.set_war(A, C, true);
                    w.set_war(A, C, false);
                }
                7 => denounced(w, B, A, 1),
                _ => {}
            }
        });
        assert_eq!(
            options(&s, Joint),
            if mode == 0 { vec![Formal] } else { vec![] }
        );
        for invalid in [Surprise, DefensivePact, Suzerain(A), Holy, GoldenAge] {
            assert!(s.trace_decision(A, offer(joint(invalid))).is_err());
        }
        for target in [E, B, A, PlayerId::NONE] {
            let mut terms = joint(Formal);
            terms.joint_war.as_mut().unwrap().target = target;
            assert!(s.trace_decision(A, offer(terms)).is_err());
        }
        assert_eq!(s.trace_decision(A, offer(joint(Formal))).is_ok(), mode == 0);
    }
}

#[test]
fn shared_to_arms_declares_twice_and_each_attacker_faces_the_pact_once() {
    let (mut s, ()) = game(|w| {
        trade(w, A);
        denounced(w, B, C, 10);
        let p = w.player_mut(B).unwrap();
        p.ages.age = Age::Golden;
        p.ages.dedications.insert(Dedication::ToArms as usize);
        agreement(w, C, D, Some(Alliance::Cultural));
        w.set_met(A, E);
        w.add_envoys(A, E, 3);
    });
    assert_eq!(options(&s, Joint), vec![GoldenAge]);
    assert!(!view(&s, A).can_declare_war_with_cause(C, GoldenAge));
    s.execute(A, offer(joint(GoldenAge))).unwrap();
    assert!(!s.state().is_at_war(A, C));
    let mut s = reload(&s, B, 10);
    assert!(!s.state().diplomacy().has_met(E, C));
    assert!(!s.state().diplomacy().has_met(E, D));
    let events = s.trace_decision(B, accept()).unwrap();
    for (a, b) in [(A, C), (B, C), (D, A), (D, B), (E, C), (E, D)] {
        assert_eq!(
            events
                .iter()
                .filter(|e| **e
                    == c6_sim::Observation::WarDeclared {
                        aggressor: a,
                        target: b
                    })
                .count(),
            // Each first meeting with the enemy minor runs both
            // participants' Influence listeners before the original war.
            if a == E { 3 } else { 1 }
        );
    }
    assert_eq!(s.state().diplomacy().war_starts(E), 2);
    for who in [A, B] {
        let d = s.state().diplomacy();
        assert_eq!(d.get(who, C).initiated_war, Some(GoldenAge));
        assert_eq!(d.get(D, who).initiated_war, Some(DefensivePact));
        assert_eq!(d.get(who, C).grievances, 25);
        assert_eq!(d.get(who, D).grievances, 3);
        assert!(
            s.state()
                .players()
                .get(who)
                .unwrap()
                .civic_boosts
                .contains(CivicKind::Nationalism.index())
        );
    }
    for (owner, other) in [(A, B), (B, A)] {
        let opinion = s.state().diplomacy().opinion(
            owner,
            other,
            c6_rules::modifier::opinion::Opinion::JointWar,
        );
        assert!(opinion.active);
        assert_eq!(opinion.value, 5);
    }
    assert_eq!(s.world().diplomacy().joint_war_target(B, A), Some(C));
    assert_eq!(s.world().diplomacy().joint_war_target(A, B), Some(C));
}

#[test]
fn requested_third_party_declaration_inherits_the_partners_cause_or_uses_formal() {
    for (existing, allowed) in [
        (Holy, vec![Formal, Holy]),
        (Surprise, vec![Formal]),
        (DefensivePact, vec![Formal, DefensivePact]),
    ] {
        let (mut s, ()) = game(|w| {
            trade(w, B);
            w.begin_war(C, A, existing);
        });
        let choices = causes(&s, B, A, ThirdParty);
        assert_eq!(choices, allowed);
        assert!(options(&s, ThirdParty).is_empty());
        assert!(options(&s, Joint).is_empty());
        let selected = *choices.last().unwrap();
        s.execute(
            A,
            offer(Terms {
                request: join(selected),
                ..Default::default()
            }),
        )
        .unwrap();
        let mut s = reload(&s, B, 10);
        let outcome = s.trace_decision(B, accept()).unwrap();
        assert_eq!(
            outcome
                .iter()
                .filter(|e| matches!(e, c6_sim::Observation::WarDeclared { .. }))
                .count(),
            1
        );
        let d = s.state().diplomacy();
        assert_eq!(d.get(C, A).initiated_war, Some(existing));
        assert_eq!(d.get(B, C).initiated_war, Some(selected));
        assert_eq!(d.get(B, C).grievances, selected.warmonger_percent());
        assert_eq!(d.joint_war_target(A, B), None);
    }
}

#[test]
fn an_intervening_declaration_invalidates_consent_without_transferring_money() {
    let (mut s, ()) = game(|w| {
        trade(w, A);
        denounced(w, A, C, 5);
        w.player_mut(A).unwrap().set_gold(3000);
    });
    let mut t = joint(Formal);
    t.give.gold = 30;
    s.execute(A, offer(t)).unwrap();
    let mut s = reload(&s, B, 10);
    s.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: C }),
    )
    .unwrap();
    let before = s.snapshot();
    assert!(s.trace_decision(B, accept()).is_err());
    assert_eq!(s.state(), &before);
}

#[test]
fn peace_ends_a_commitment_at_settlement_without_ending_payment_and_expiry_never_imposes_peace() {
    let (mut s, ()) = game(|w| {
        trade(w, A);
        denounced(w, A, C, 1);
        denounced(w, A, D, 1);
        w.player_mut(A).unwrap().set_gold(100_000);
    });
    let mut t = joint(Formal);
    t.give.gold_per_turn = 1;
    s.execute(A, offer(t)).unwrap();
    let mut s = reload(&s, B, 10);
    s.execute(B, accept()).unwrap();
    let mut early = reload(&s, A, 20);
    early
        .execute(
            A,
            Command::Diplomacy(DiplomacyOrder::MakePeace { target: C }),
        )
        .unwrap();
    super::pacts::accept_peace(&mut early, A, C);
    let early = boundary(&early, 21);
    assert_eq!(early.world().diplomacy().joint_war_target(A, B), None);
    let opinion =
        early
            .state()
            .diplomacy()
            .opinion(A, B, c6_rules::modifier::opinion::Opinion::JointWar);
    assert!(!opinion.active);
    assert_eq!(opinion.value, 5);
    assert!(early.state().is_at_war(B, C));
    assert_eq!(
        early
            .state()
            .diplomacy()
            .deals()
            .iter()
            .filter(
                |d| d.partner(A).is_some() && !(d.active && early.state().is_at_war(d.from, d.to))
            )
            .count(),
        1
    );
    assert_eq!(
        early
            .state()
            .diplomacy()
            .deals()
            .iter()
            .filter(
                |d| d.partner(A).is_some() && !(d.active && early.state().is_at_war(d.from, d.to))
            )
            .next()
            .unwrap()
            .terms
            .give
            .gold_per_turn,
        1
    );
    let saved = bincode::serialize(s.state()).unwrap();
    let s = Simulator::from_snapshot(bincode::deserialize(&saved).unwrap());
    let s = boundary(&s, 39);
    assert_eq!(s.world().diplomacy().joint_war_target(A, B), Some(C));
    let s = boundary(&s, 40);
    assert_eq!(s.world().diplomacy().joint_war_target(A, B), None);
    assert!(s.state().is_at_war(A, C) && s.state().is_at_war(B, C));
    assert_eq!(
        s.state()
            .diplomacy()
            .deals()
            .iter()
            .filter(|d| d.partner(A).is_some() && !(d.active && s.state().is_at_war(d.from, d.to)))
            .count(),
        0
    );
}

#[test]
fn only_a_joint_partner_is_exempt_from_last_city_grievances() {
    for together in [false, true] {
        let (mut s, (city, unit)) = game(|w| {
            trade(w, A);
            denounced(w, A, C, 5);
            if !together {
                w.begin_war(B, C, Formal);
            }
            let city = w.state().players().get(C).unwrap().capital;
            w.edit_city(city, |c| c.hp = 1);
            (city, spawn(w, A, c6_core::UnitKind::Warrior, 8))
        });
        let t = if together {
            joint(Formal)
        } else {
            Terms {
                give: join(Formal),
                ..Default::default()
            }
        };
        s.execute(A, offer(t)).unwrap();
        let mut s = reload(&s, B, 10);
        s.execute(B, accept()).unwrap();
        let mut s = reload(&s, A, 10);
        // Enter enemy territory after the declaration's border expulsion.
        s.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) }),
        )
        .unwrap();
        let mut s = boundary(&s, 11);
        attack(&mut s, unit, 10);
        s.execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Keep,
            }),
        )
        .unwrap();
        assert!(!s.state().players().get(C).unwrap().alive);
        let d = s.state().diplomacy();
        // OnPlayerDestroyed ends the joiner's war before OnLastCityOccupied
        // applies the war discount. Joint-war partners remain exempt.
        assert_eq!(d.get(A, B).grievances, if together { 0 } else { 150 });
        assert_eq!(d.get(A, D).grievances, 150);
    }
}

#[test]
fn third_party_war_requires_contact_and_can_use_a_joiners_own_cause() {
    for met in [false, true] {
        let (mut s, ()) = scenario(&[MAJOR; 3], |w| {
            found(w, A, 3);
            found(w, B, 12);
            found(w, C, 20);
            w.set_met(A, B);
            w.begin_war(B, C, Surprise);
            w.set_turn(10);
            trade(w, A);
            if met {
                w.set_met(A, C);
                denounced(w, A, C, 5);
                let p = w.player_mut(A).unwrap();
                p.ages.age = Age::Golden;
                p.ages.dedications.insert(Dedication::ToArms as usize);
            }
        });
        assert_eq!(
            options(&s, ThirdParty),
            if met { vec![Formal, GoldenAge] } else { vec![] }
        );
        let t = Terms {
            give: join(GoldenAge),
            ..Default::default()
        };
        assert_eq!(s.trace_decision(A, offer(t)).is_ok(), met);
        if met {
            let mut s = reload(&s, B, 10);
            s.execute(B, accept()).unwrap();
            assert_eq!(
                s.state().diplomacy().get(A, C).initiated_war,
                Some(GoldenAge)
            );
            assert_eq!(
                s.state().diplomacy().get(B, C).initiated_war,
                Some(Surprise)
            );
        }
    }
}
