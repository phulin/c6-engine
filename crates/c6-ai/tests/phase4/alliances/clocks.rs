//! Bilateral clocks, including the last playable day and the following sweep.
use super::duel_shipments::{change, check, pending, view};
use super::*;
use c6_core::{BeliefId, CivicKind, TechKind, UnitKind};
use c6_rules::{Alliance, Alliance::*, Leader};
use c6_sim::state::{
    diplomacy::{DiplomaticMission::Embassy, Payment},
    intelligence::Source,
};
use c6_sim::{
    DiplomacyOrder,
    combat::{CombatTarget, evaluate_unit_strength},
};

fn terms(kind: Alliance) -> Terms {
    Terms {
        alliance: Some(kind),
        ..Default::default()
    }
}

fn agree(s: &mut Simulator, terms: Terms) {
    check(s, Offer { to: B, terms }, true);
    let proposal = pending(s);
    *s = change(s, B, |_| {});
    check(s, AcceptOffer { proposal }, true);
    *s = change(s, A, |_| {});
}

fn friendship() -> Terms {
    Terms {
        friendship: true,
        ..Default::default()
    }
}

fn wrap(s: &Simulator, turn: u32) -> Simulator {
    let mut copy = super::super::pacts::reload(s, B, turn);
    copy.execute(B, Command::ForceEndTurn).unwrap();
    assert_eq!(copy.state().turn(), turn + 1);
    copy
}

#[test]
fn last_day_research_then_renewal_or_switch_replays_without_carrying_access_items() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        for (owner, x, leader) in [(A, 3, Leader::Trajan), (B, 15, Leader::QinShiHuang)] {
            found(w, owner, x);
            let p = w.player_facts_mut(owner).unwrap();
            p.leader = Some(leader);
            p.civics.insert(CivicKind::CivilService.index());
            p.civics.insert(CivicKind::EarlyEmpire.index());
            let p = w.player_mut(owner).unwrap();
            p.set_gold(10000);
        }
        w.player_facts_mut(A)
            .unwrap()
            .civics
            .insert(CivicKind::DiplomaticService.index());
        w.player_facts_mut(B)
            .unwrap()
            .techs
            .insert(TechKind::Sailing.index());
        w.set_met(A, B);
        w.set_alliance_points(A, B, 316);
        spawn(w, A, UnitKind::Warrior, 14)
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::OfferMission {
            target: B,
            mission: Embassy,
        }),
    )
    .unwrap();
    sim = change(&sim, B, |_| {});
    sim.execute(
        B,
        Command::Diplomacy(DiplomacyOrder::AnswerMission {
            sender: A,
            accept: true,
        }),
    )
    .unwrap();
    sim = change(&sim, A, |_| {});
    assert!(
        view(&sim, A)
            .relation(B)
            .and_then(|r| r.alliance_kind)
            .and_then(|_| c6_sim::diplomacy::alliances::progress(sim.rules(), sim.state(), A, B))
            .is_none()
    );
    agree(&mut sim, friendship());
    agree(
        &mut sim,
        Terms {
            request: Payment {
                open_borders: true,
                ..Default::default()
            },
            ..terms(Research)
        },
    );
    let mut sim = wrap(&sim, 30);
    let v = view(&sim, A);
    let meter = v
        .relation(B)
        .and_then(|r| r.alliance_kind)
        .and_then(|_| c6_sim::diplomacy::alliances::progress(sim.rules(), sim.state(), A, B))
        .unwrap();
    assert_eq!(
        meter,
        view(&sim, B)
            .relation(A)
            .and_then(|r| r.alliance_kind)
            .and_then(|_| c6_sim::diplomacy::alliances::progress(sim.rules(), sim.state(), B, A))
            .unwrap()
    );
    assert_eq!(
        (
            meter.level,
            meter.points,
            meter.points_for_level,
            meter.points_per_turn,
            meter.turns_remaining
        ),
        (2, 0, 640, 4, 0)
    );
    assert_eq!(sim.state().diplomacy().deals().iter().filter(|d|d.partner(A).is_some() && !(d.active && sim.state().is_at_war(d.from,d.to))).count(), 1);
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(14));
    assert!(v.player().tech_boosts.contains(TechKind::Chemistry.index()));
    assert!(v.player().tech_boosts.contains(TechKind::Sailing.index()));
    assert_eq!(
        v.has_met(B)
            .then(|| c6_sim::diplomacy::intelligence::sources(sim.rules(), sim.state(), A, B))
            .unwrap()
            .sources()
            .collect::<Vec<_>>(),
        [Source::Mission, Source::Alliance]
    );
    assert!(c6_sim::diplomacy::deals::can_offer_treaty(
        sim.rules(),
        sim.state(),
        A,
        B,
        Some(Research),
    ));
    assert!(!c6_sim::diplomacy::deals::can_offer_treaty(
        sim.rules(),
        sim.state(),
        A,
        B,
        Some(Military),
    ));
    check(
        &mut sim,
        Offer {
            to: B,
            terms: terms(Research),
        },
        true,
    );
    let mut lapse = wrap(&sim, 31);
    assert_eq!(
        lapse
            .state()
            .diplomacy()
            .deals()
            .iter()
            .filter(
                |d| d.partner(A).is_some() && !(d.active && lapse.state().is_at_war(d.from, d.to))
            )
            .count(),
        0
    );
    assert_eq!(
        view(&lapse, A)
            .has_met(B)
            .then(
                || c6_sim::diplomacy::intelligence::sources(lapse.rules(), lapse.state(), A, B)
                    .level()
            ),
        Some(1)
    );
    assert!(
        view(&lapse, A)
            .relation(B)
            .and_then(|r| r.alliance_kind)
            .and_then(|_| c6_sim::diplomacy::alliances::progress(
                lapse.rules(),
                lapse.state(),
                A,
                B
            ))
            .is_none()
    );
    assert_ne!(
        lapse
            .state()
            .board()
            .owner(lapse.state().units().get(unit).unwrap().plot),
        Some(B)
    );
    assert!(view(&lapse, A).can_declare_war(B));
    check(
        &mut lapse,
        Offer {
            to: B,
            terms: terms(Military),
        },
        false,
    );
    agree(&mut lapse, friendship());
    agree(&mut lapse, terms(Military));
    let v = view(&lapse, A);
    let next = v
        .relation(B)
        .and_then(|r| r.alliance_kind)
        .and_then(|_| c6_sim::diplomacy::alliances::progress(lapse.rules(), lapse.state(), A, B))
        .unwrap();
    assert_eq!(
        (next.kind, next.level, next.points, next.turns_remaining),
        (Military, 2, 4, 30)
    );
    assert!(v.is_visible(plot(15)));
    assert!(!v.can_declare_war(B));
    // Accept the original pending proposal on the final day instead.
    let proposal = pending(&sim);
    let mut renewed = super::super::pacts::reload(&sim, B, 31);
    check(&mut renewed, AcceptOffer { proposal }, true);
    let renewed = wrap(&renewed, 31);
    let v = view(&renewed, A);
    assert_eq!(
        v.relation(B)
            .and_then(|r| r.alliance_kind)
            .and_then(|_| c6_sim::diplomacy::alliances::progress(
                renewed.rules(),
                renewed.state(),
                A,
                B
            ))
            .unwrap()
            .turns_remaining,
        29
    );
    assert_eq!(renewed.state().units().get(unit).unwrap().plot, plot(14));
    assert!(!v.is_visible(plot(17)));
}

#[test]
fn all_pairs_level_before_research_even_when_research_was_signed_first() {
    for reverse in [true, false] {
        scenario(&[PlayerKind::Major; 3], |w| {
            for (owner, x) in [(A, 2), (B, 10), (C, 18)] {
                found(w, owner, x);
            }
            let mut pairs = [(A, Research, 320), (C, Cultural, 316)];
            if reverse {
                pairs.reverse();
            }
            for (other, kind, points) in pairs {
                super::super::pacts::agreement(w, B, other, Some(kind));
                w.set_alliance_points(B, other, points);
            }
            w.set_turn(31);
            deals::settle(w);
            for id in [A, B, C] {
                assert!(
                    w.state()
                        .players()
                        .get(id)
                        .unwrap()
                        .tech_boosts
                        .contains(TechKind::Chemistry.index())
                );
            }
            w.set_turn(32);
            deals::settle(w);
        });
    }
}

#[test]
fn common_enemy_strength_only_applies_against_major_and_minor_units() {
    let rules = stock_rules();
    use PlayerKind::*;
    for kind in [Major, CityState, Barbarian, FreeCities] {
        scenario(&[Major, Major, kind], |w| {
            found(w, A, 3);
            found(w, B, 12);
            super::super::pacts::agreement(w, A, B, Some(Military));
            let city = found(w, C, 20);
            let ours = spawn(w, A, UnitKind::Warrior, 18);
            let enemy = spawn(w, C, UnitKind::Warrior, 19);
            w.set_war(A, C, true);
            w.set_war(B, C, true);
            let read = |s: &GameState| {
                let rt = SimRuntime::rebuild(s);
                [
                    CombatTarget::Unit(enemy),
                    CombatTarget::City(city),
                    CombatTarget::Location(plot(20)),
                ]
                .map(|target| {
                    evaluate_unit_strength(
                        c6_sim::World::from_parts(rules, s, &rt),
                        ours,
                        true,
                        AttackMode::Melee,
                        Some(target),
                        plot(18),
                        plot(19),
                    )
                })
            };
            let with = read(w.state());
            w.remove_deal(0);
            let mut expected = read(w.state());
            if matches!(kind, Major | CityState) {
                expected[0] += 5;
            }
            assert_eq!(with, expected, "{kind:?}");
        });
    }
}

#[test]
fn seeded_duel_each_treaty_publishes_both_trade_endpoints_then_loses_the_route() {
    use c6_core::Yields;
    use c6_sim::state::TradeRoute;
    let mut base = super::duel_consideration::duel();
    agree(&mut base, friendship());
    let a = view(&base, A).player().capital;
    let b = view(&base, B).player().capital;
    let from = base.state().cities().get(a).unwrap().plot;
    let to = base.state().cities().get(b).unwrap().plot;
    let mut route = None;
    let base = change(&base, A, |w| {
        let trader = spawn_at(w, A, UnitKind::Trader, from);
        route = Some(w.add_trade_route(TradeRoute {
            origin: a,
            destination: b,
            owner: A,
            trader_unit: trader,
            path: vec![from, to],
            turns_remaining: 9,
            started_turn: 1,
        }));
        w.set_alliance_points(A, B, 960);
    });
    let yields = |s: &Simulator| {
        [a, b].map(|id| economy::trade::city_trade_route_yields(s.rules(), s.state(), id))
    };
    let before = yields(&base);
    for (kind, bonus) in [
        (Economic, Yields::whole(0, 0, 4, 0, 0, 0)),
        (Research, Yields::whole(0, 0, 0, 2, 0, 0)),
        (Cultural, Yields::whole(0, 0, 0, 0, 2, 0)),
        (Religious, Yields::whole(0, 0, 0, 0, 0, 2)),
        (Military, Yields::ZERO),
    ] {
        let mut s = change(&base, A, |_| {});
        agree(&mut s, terms(kind));
        let q = view(&s, A)
            .relation(B)
            .and_then(|r| r.alliance_kind)
            .and_then(|_| c6_sim::diplomacy::alliances::progress(s.rules(), s.state(), A, B))
            .unwrap();
        assert_eq!(
            (
                q.kind,
                q.level,
                q.points,
                q.points_for_level,
                q.points_per_turn
            ),
            (kind, 3, 960, 0, 5)
        );
        assert!(
            view(&s, C)
                .relation(A)
                .and_then(|r| r.alliance_kind)
                .and_then(|_| c6_sim::diplomacy::alliances::progress(s.rules(), s.state(), C, A))
                .is_none()
        );
        assert_eq!(yields(&s), before.map(|y| y + bonus), "{kind:?}");
        let without = change(&s, A, |w| {
            w.cancel_trade_route(route.unwrap());
        });
        assert_eq!(
            view(&without, A)
                .relation(B)
                .and_then(|r| r.alliance_kind)
                .and_then(|_| c6_sim::diplomacy::alliances::progress(
                    without.rules(),
                    without.state(),
                    A,
                    B
                ))
                .unwrap()
                .points_per_turn,
            4
        );
        assert_eq!(
            view(&without, A)
                .has_met(B)
                .then(|| c6_sim::diplomacy::intelligence::sources(
                    without.rules(),
                    without.state(),
                    A,
                    B
                ))
                .unwrap()
                .sources()
                .collect::<Vec<_>>(),
            [Source::Alliance]
        );
    }
}

#[test]
fn cultural_and_religious_contracts_release_different_pressure_on_expiry() {
    use c6_core::ReligionId;
    use c6_sim::{diplomacy::loyalty, progression::religion};
    let rules = stock_rules();
    for kind in [Cultural, Religious] {
        scenario(&[PlayerKind::Major; 2], |w| {
            let a = found(w, A, 3);
            let b = found(w, B, 8);
            let faiths = [(A, a), (B, b)].map(|(founder, holy_city)| {
                w.insert_religion(c6_sim::state::Religion {
                    id: ReligionId::NONE,
                    founder,
                    holy_city,
                    founder_belief: BeliefId::Tithe,
                    follower_belief: BeliefId::WorkEthic,
                    worship: None,
                    enhancer: None,
                })
            });
            let satellite = found(w, A, 14);
            w.edit_city(satellite, |c| c.add_religion_pressure(faiths[1], 100));
            w.set_met(A, B);
            let read = |s: &GameState| {
                (
                    loyalty::identity_pressure_q8(rules, s, s.cities().get(a).unwrap()),
                    religion::city_pressure_q8(rules, s, a, b),
                    economy::treasury::income_with_production(rules, s, A, |_, _, _, _| {}).faith,
                )
            };
            let base = read(w.state());
            assert!(base.0 < 20 * 256);
            assert_eq!(base.1, Some((faiths[0], 4 * 256)));
            super::super::pacts::agreement(w, A, B, Some(kind));
            w.set_alliance_points(A, B, 956);
            w.set_turn(31);
            deals::settle(w);
            let active = read(w.state());
            match kind {
                Religious => assert_eq!(active, (base.0, None, base.2 + 256)),
                Cultural => assert_eq!(active, (20 * 256, base.1, base.2)),
                _ => unreachable!(),
            }
            w.set_turn(32);
            deals::settle(w);
            assert_eq!(read(w.state()), base);
        });
    }
}
