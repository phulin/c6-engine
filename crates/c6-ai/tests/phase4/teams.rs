#[path = "teams/victory.rs"]
mod victory;
use super::*;
use c6_core::{ReligionId, TeamId};
use c6_sim::{DiplomacyOrder, MatchConfig, TeamMatchError, progression};
use c6_state::{TeamSetupError, VictoryKind};

const MAJOR: PlayerKind = PlayerKind::Major;
const RED: TeamId = TeamId::new(7);
const BLUE: TeamId = TeamId::new(2);
const TEAMS: [TeamId; 3] = [RED, BLUE, RED];

#[test]
fn generated_teams_preserve_default_seats_rng_and_roundtrip() {
    let cfg = MatchConfig::default();
    let team = |teams: &[TeamId]| {
        Simulator::new_stock_with_teams(cfg, &[], Default::default(), Default::default(), teams)
    };
    let ordinary = Simulator::new_stock(cfg);
    assert_eq!(
        ordinary.state(),
        team(&[TeamId::new(0), TeamId::new(1)]).unwrap().state()
    );
    assert!(matches!(
        team(&[RED]),
        Err(TeamMatchError::Teams(TeamSetupError::SeatCount))
    ));
    assert!(matches!(
        team(&[RED, TeamId::NONE]),
        Err(TeamMatchError::Teams(TeamSetupError::MissingTeam))
    ));
    let sim = team(&[RED, RED]).unwrap();
    let s = sim.state();
    assert_eq!(s.rng(), ordinary.state().rng());
    assert!(s.same_team(A, B));
    assert_eq!(s.team_of(C), None);
    assert!(lifecycle::evaluate_victory(s).is_none());
    let winner = c6_state::Victory {
        winner: A,
        kind: VictoryKind::Domination,
        turn: s.turn(),
    };
    let mut restored: GameState = bincode::deserialize(&bincode::serialize(s).unwrap()).unwrap();
    assert_eq!(s, &restored);
    let mut log = DeltaLog::new();
    let mut w = restored.world_mut(&mut log);
    assert_eq!(
        w.initialize_teams(&[RED, BLUE]),
        Err(TeamSetupError::AlreadyStarted)
    );
    w.set_victory(winner);
    let sim = Simulator::from_snapshot(restored);
    assert_eq!(
        PlayerView::from_simulator(&sim, B).unwrap().winning_team(),
        Some(RED)
    );
}

#[test]
fn changing_direct_sight_reaches_teammates_and_temporary_coalitions() {
    for team in [true, false] {
        let (mut sim, unit) = scenario(&[MAJOR; 3], |w| {
            if team {
                w.initialize_teams(&TEAMS).unwrap()
            } else {
                w.set_met(A, C);
                w.set_emergency_access(A, C, true)
            }
            found(w, A, 2);
            found(w, B, 15);
            found(w, C, 21);
            spawn(w, A, stock_rules().1.warrior, 7)
        });
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(view.team_of(B), None);
        assert_eq!(
            view.team_of(A),
            Some(if team { RED } else { TeamId::new(0) })
        );
        assert!(view.is_visible(plot(5)));
        assert!(!view.is_visible(plot(10)));
        let rel = view.relation(A).unwrap();
        assert_eq!(rel.permanent_alliance, team);
        assert_eq!(rel.friendship, team);
        assert!(!rel.alliance);
        assert!(sim.state().diplomacy().has_open_borders(C, A));
        if team {
            assert!(
                sim.execute(
                    A,
                    Command::Diplomacy(DiplomacyOrder::DeclareWar { target: C })
                )
                .is_err()
            )
        }
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(8) }),
        )
        .unwrap();
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(view.is_visible(plot(10)));
        assert!(!view.is_visible(plot(5)));
    }
}
#[test]
fn completion_shares_one_boost_and_can_finish_a_teammates_research() {
    let (r, ids) = stock_rules();
    let (sim, ()) = scenario(&[MAJOR; 3], |w| {
        w.initialize_teams(&TEAMS).unwrap();
        let tech = ids.archery;
        let civic = ids.c_craftsmanship;
        let mut p = w.player_mut(A).unwrap();
        p.set_current_tech(Some(tech));
        p.set_current_civic(Some(civic));
        let cost = progression::scaled_research_cost(
            r.tech(tech).cost,
            r.tech(tech).era,
            w.state().world_era(),
        );
        let mut p = w.player_mut(C).unwrap();
        p.set_current_tech(Some(tech));
        p.tech_progress_mut()[tech.index()] = cost - 1;
        assert_eq!(progression::credit_science(r, w, A, 100000), Some(tech));
        assert_eq!(progression::credit_culture(r, w, A, 100000), Some(civic));
        assert!(!progression::boost_civic(r, w, C, civic));
    });
    let c = sim.state().players().get(C).unwrap();
    assert!(c.has_tech(ids.archery));
    assert!(c.tech_boosts.contains(ids.archery.index()));
    assert!(c.civic_boosts.contains(ids.c_craftsmanship.index()));
    assert!(!c.has_civic(ids.c_craftsmanship));
    let b = sim.state().players().get(B).unwrap();
    assert!(!b.tech_boosts.contains(ids.archery.index()));
    assert!(!b.civic_boosts.contains(ids.c_craftsmanship.index()));
}

fn team_result(setup: impl FnOnce(&mut WorldMut<'_>, [CityId; 3])) -> Option<c6_state::Victory> {
    let (sim, ()) = scenario(&[MAJOR; 3], |w| {
        w.initialize_teams(&TEAMS).unwrap();
        let cities = [found(w, A, 2), found(w, B, 10), found(w, C, 18)];
        setup(w, cities);
    });
    lifecycle::evaluate_victory(sim.state())
}

#[test]
fn pooled_capitals_and_individual_thresholds_report_a_team_representative() {
    let conquest = team_result(|w, [_, b, _]| {
        found(w, B, 14);
        w.transfer_city(b, C);
    })
    .unwrap();
    assert_eq!(
        (conquest.kind, conquest.winner),
        (VictoryKind::Domination, A)
    );
    assert!(
        team_result(|w, _| {
            for id in [A, C] {
                w.player_mut(id).unwrap().set_diplomatic_victory_points(10)
            }
        })
        .is_none()
    );
    let diplomatic =
        team_result(|w, _| w.player_mut(C).unwrap().set_diplomatic_victory_points(20)).unwrap();
    assert_eq!(
        (diplomatic.kind, diplomatic.winner),
        (VictoryKind::Diplomacy, A)
    );
    let science = team_result(|w, _| {
        let mut p = w.player_mut(C).unwrap();
        p.space_mut().space_stage = 4;
        p.space_mut().expedition_distance = c6_rules::SpaceProject::DISTANCE;
    })
    .unwrap();
    assert_eq!((science.kind, science.winner), (VictoryKind::Science, A));
}

#[test]
fn score_sums_alive_members_and_breaks_ties_by_team_id() {
    for (single, winner) in [(39, A), (40, B)] {
        let v = team_result(|w, _| {
            w.set_turn(201);
            for (id, score) in [(A, 20), (B, single), (C, 20)] {
                w.player_mut(id).unwrap().save_score(201, score)
            }
        })
        .unwrap();
        assert_eq!((v.kind, v.winner), (VictoryKind::Score, winner));
    }
}

#[test]
fn opposing_majorities_and_visitors_do_not_require_converting_or_dominating_teammates() {
    let ids = stock_rules().1;
    let v = team_result(|w, [_, b, c]| {
        let religion = w.insert_religion(c6_state::Religion {
            id: ReligionId::NONE,
            founder: C,
            holy_city: c,
            founder_belief: ids.belief_tithe,
            follower_belief: ids.belief_work_ethic,
            worship: None,
            enhancer: None,
        });
        w.edit_city(b, |city| city.add_religion_pressure(religion, 2000));
    })
    .unwrap();
    assert_eq!((v.kind, v.winner), (VictoryKind::Religion, A));
    let v = team_result(|w, _| {
        w.set_met(C, B);
        w.player_mut(A).unwrap().set_lifetime_culture(90000);
        let mut p = w.player_mut(C).unwrap();
        p.tourism_mut().from.resize(3, Default::default());
        p.tourism_mut().from[B.index()].visitors = 2;
    })
    .unwrap();
    assert_eq!((v.kind, v.winner), (VictoryKind::Culture, A));
}
mod wars {
    use super::*;
    use crate::pacts::{agreement, reload};
    use c6_state::diplomacy::WarCause;
    const D: PlayerId = PlayerId::new(3);
    const E: PlayerId = PlayerId::new(4);
    const F: PlayerId = PlayerId::new(5);
    const THIRD: TeamId = TeamId::new(5);
    fn setup(w: &mut WorldMut<'_>) {
        w.initialize_teams(&[RED, BLUE, RED, BLUE, THIRD, THIRD])
            .unwrap();
        for (id, x) in [(A, 1), (B, 5), (C, 9), (D, 13), (E, 17), (F, 21)] {
            found(w, id, x);
        }
        w.set_met(A, B);
        w.set_turn(12);
    }
    fn declare(sim: &mut Simulator) -> Vec<(PlayerId, PlayerId)> {
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
        )
        .unwrap()
        .events
        .into_iter()
        .filter_map(|e| match e {
            GameEvent::WarDeclared { aggressor, target } => Some((aggressor, target)),
            _ => None,
        })
        .collect()
    }
    #[test]
    fn typed_alliance_is_bilateral_and_expiry_preserves_permanent_rights() {
        use c6_sim::diplomacy::deals::Order;
        let (sim, ()) = scenario(&[MAJOR; 4], |w| {
            w.initialize_teams(&[RED, BLUE, RED, BLUE]).unwrap();
            for (id, x) in [(A, 2), (B, 8), (C, 14)] {
                found(w, id, x);
            }
            spawn(w, D, stock_rules().1.settler, 21);
            w.set_met(A, B);
            for p in [B, D] {
                w.player_mut(p)
                    .unwrap()
                    .insert_civic(stock_rules().1.c_civil_service);
            }
        });
        let mut sim = reload(&sim, B, 1);
        let terms = c6_state::diplomacy::Terms {
            alliance: Some(c6_rules::Alliance::Military),
            ..Default::default()
        };
        sim.execute(B, Command::Deal(Order::Offer { to: D, terms }))
            .unwrap();
        let mut sim = reload(&sim, D, 1);
        sim.execute(D, Command::Deal(Order::Accept { from: B }))
            .unwrap();
        let link = sim.state().diplomacy().get(B, D);
        assert!(link.permanent_alliance && link.alliance);
        assert!(!sim.state().diplomacy().get(A, C).alliance);
        let mut attack = reload(&sim, A, 12);
        assert_eq!(declare(&mut attack), [(A, B), (A, D), (C, B), (C, D)]);
        let mut expiry = reload(&sim, D, 30);
        expiry.execute(D, Command::EndTurn).unwrap();
        assert!(expiry.state().diplomacy().get(B, D).alliance);
        let mut expiry = reload(&expiry, D, 31);
        expiry.execute(D, Command::EndTurn).unwrap();
        let d = expiry.state().diplomacy();
        let link = d.get(B, D);
        assert!(link.permanent_alliance && link.friendship && !link.alliance);
        assert!(d.has_open_borders(B, D) && d.has_open_borders(D, B));
        assert!(
            PlayerView::from_simulator(&expiry, B)
                .unwrap()
                .is_visible(plot(21))
        );
    }
    #[test]
    fn team_friendship_blocks_war_and_prevents_defensive_pact_bypass() {
        for ally in [None, Some(c6_rules::Alliance::Research)] {
            let (mut sim, ()) = scenario(&[MAJOR; 6], |w| {
                setup(w);
                agreement(w, C, D, ally);
            });
            let before = sim.snapshot();
            assert!(
                !PlayerView::from_simulator(&sim, A)
                    .unwrap()
                    .can_declare_war(B)
            );
            assert!(
                sim.execute(
                    A,
                    Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B })
                )
                .is_err()
            );
            assert_eq!(sim.state(), &before);
        }
        let (mut sim, ()) = scenario(&[MAJOR; 6], |w| {
            setup(w);
            agreement(w, B, E, Some(c6_rules::Alliance::Economic));
            agreement(w, C, F, None);
        });
        assert_eq!(declare(&mut sim), [(A, B), (A, D), (C, B), (C, D)]);
        assert!(!sim.state().is_at_war(A, E));
    }
    #[test]
    fn team_pacts_join_once_and_noninitiators_can_end_their_own_team_war() {
        let (mut sim, ()) = scenario(&[MAJOR; 6], |w| {
            setup(w);
            agreement(w, B, E, Some(c6_rules::Alliance::Economic));
            agreement(w, D, F, Some(c6_rules::Alliance::Cultural));
        });
        let declarations = declare(&mut sim);
        assert_eq!(
            declarations,
            [
                (A, B),
                (E, A),
                (E, C),
                (F, A),
                (F, C),
                (A, D),
                (C, B),
                (C, D)
            ]
        );
        for red in [A, C] {
            for blue in [B, D] {
                assert_eq!(
                    sim.state().diplomacy().get(red, blue).initiated_war,
                    Some(WarCause::Surprise)
                );
            }
            for third in [E, F] {
                assert_eq!(
                    sim.state().diplomacy().get(third, red).initiated_war,
                    Some(WarCause::DefensivePact)
                );
            }
        }
        let mut sim = reload(&sim, D, 22);
        sim.execute(
            D,
            Command::Diplomacy(DiplomacyOrder::MakePeace { target: C }),
        )
        .unwrap();
        let report = crate::pacts::accept_peace(&mut sim, D, C);
        assert_eq!(
            report
                .events
                .iter()
                .filter(|e| matches!(e, GameEvent::PeaceMade { .. }))
                .count(),
            4
        );
        for red in [A, C] {
            for blue in [B, D] {
                assert!(!sim.state().is_at_war(red, blue));
                assert_eq!(sim.state().diplomacy().get(red, blue).peace_until, 32);
            }
            for third in [E, F] {
                assert!(sim.state().is_at_war(third, red));
            }
        }
    }
    #[test]
    fn casus_is_checked_on_issuer_and_reaches_each_live_pair_with_their_own_contacts() {
        use c6_rules::{Age, Dedication};
        let (mut sim, ()) = scenario(&[MAJOR; 6], |w| {
            setup(w);
            let mut player = w.player_mut(A).unwrap();
            player.ages_mut().age = Age::Golden;
            player
                .ages_mut()
                .dedications
                .insert(Dedication::ToArms as usize);
        });
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Denounce { target: B }),
        )
        .unwrap();
        let check = |id| {
            PlayerView::from_simulator(&sim, id)
                .unwrap()
                .can_declare_war_with_cause(B, WarCause::GoldenAge)
        };
        assert!(check(A));
        assert!(!check(C));
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::DeclareWarWithCause {
                target: B,
                cause: WarCause::GoldenAge,
            }),
        )
        .unwrap();
        let s = sim.state();
        for red in [A, C] {
            let p = s.players().get(red).unwrap();
            assert!(
                p.civic_boosts
                    .contains(sim.stock_ids().c_nationalism.index())
            );
            assert!(p.tech_boosts.contains(sim.stock_ids().writing.index()));
            for blue in [B, D] {
                let d = s.diplomacy().get(red, blue);
                assert!(d.met);
                assert_eq!(d.initiated_war, Some(WarCause::GoldenAge));
            }
        }
    }

    #[test]
    fn minor_attack_is_bilateral_and_opposing_patrons_align_both_city_states() {
        use c6_sim::diplomacy::deals::Order;
        const MINOR: PlayerKind = PlayerKind::CityState;
        let create = || {
            scenario(&[MAJOR, MAJOR, MAJOR, MAJOR, MINOR, MINOR], |w| {
                w.initialize_teams(&[RED, BLUE, RED, BLUE]).unwrap();
                for (id, x) in [(A, 1), (B, 5), (C, 9), (D, 13), (E, 17), (F, 21)] {
                    found(w, id, x);
                }
                w.set_turn(12);
                for (a, b) in [(A, B), (A, F), (C, E), (D, F), (B, E), (D, E), (C, F)] {
                    w.set_met(a, b);
                }
                w.add_envoys(C, E, 3);
                w.add_envoys(D, F, 3);
            })
            .0
        };
        let mut direct = create();
        direct
            .execute(
                A,
                Command::Diplomacy(DiplomacyOrder::DeclareWar { target: F }),
            )
            .unwrap();
        assert!(direct.state().is_at_war(A, F));
        assert!(!direct.state().is_at_war(C, F));
        assert!(!direct.state().is_at_war(E, F));
        assert!(!direct.state().is_at_war(A, D));
        let mut sim = create();
        let wars = declare(&mut sim);
        assert_eq!(wars.len(), 10);
        assert!(wars.contains(&(E, F)) && wars.contains(&(F, E)));
        for red in [A, C, E] {
            for blue in [B, D, F] {
                assert!(sim.state().is_at_war(red, blue));
            }
        }
        let mut early = reload(&sim, C, 21);
        assert!(
            early
                .execute(
                    C,
                    Command::Diplomacy(DiplomacyOrder::MakePeace { target: D })
                )
                .is_err()
        );
        assert!(
            PlayerView::from_simulator(&early, C)
                .unwrap()
                .peace_terms(D)
                .is_none()
        );
        let mut due = reload(&sim, C, 22);
        let terms = PlayerView::from_simulator(&due, C)
            .unwrap()
            .peace_terms(D)
            .unwrap();
        due.execute(C, Command::Deal(Order::Offer { to: D, terms }))
            .unwrap();
        let mut peace = reload(&due, D, 22);
        peace
            .execute(D, Command::Deal(Order::Accept { from: C }))
            .unwrap();
        for red in [A, C, E] {
            for blue in [B, D, F] {
                assert!(!peace.state().is_at_war(red, blue));
                assert_eq!(peace.state().diplomacy().get(red, blue).peace_until, 32);
            }
        }
        for t in [31, 32] {
            let mut due = reload(&peace, A, t);
            assert_eq!(
                due.execute(
                    A,
                    Command::Diplomacy(DiplomacyOrder::DeclareWar { target: D })
                )
                .is_ok(),
                t == 32
            );
        }
    }

    #[test]
    fn joint_war_with_a_teammate_applies_once_and_skips_eliminated_participants() {
        use c6_sim::diplomacy::{agreements::Kind, deals::Order};
        use c6_state::diplomacy::{Terms, WarAgreement};
        let (mut sim, ()) = scenario(&[MAJOR; 6], |w| {
            setup(w);
            w.set_met(C, B);
            w.player_mut(D).unwrap().set_alive(false);
            w.player_mut(A)
                .unwrap()
                .insert_civic(stock_rules().1.c_foreign_trade);
            let mut h = w.state().diplomacy().get(A, B).history;
            h.denounced_on = Some(1);
            w.set_diplomatic_history(A, B, h);
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let item = WarAgreement {
            target: B,
            cause: WarCause::Formal,
        };
        assert!(
            v.war_agreement_choices(A, C, B, Kind::Joint)
                .any(|a| a == item)
        );
        assert!(
            v.war_agreement_choices(A, B, C, Kind::Joint)
                .next()
                .is_none()
        );
        let terms = Terms {
            joint_war: Some(item),
            ..Default::default()
        };
        sim.execute(A, Command::Deal(Order::Offer { to: C, terms }))
            .unwrap();
        let mut sim = reload(&sim, C, 12);
        let report = sim
            .execute(C, Command::Deal(Order::Accept { from: A }))
            .unwrap();
        assert_eq!(
            report
                .events
                .iter()
                .filter(|e| matches!(e, GameEvent::WarDeclared { .. }))
                .count(),
            2
        );
        for red in [A, C] {
            assert_eq!(
                sim.state().diplomacy().get(red, B).initiated_war,
                Some(WarCause::Formal)
            );
            assert!(!sim.state().is_at_war(red, D));
        }
    }
}

#[test]
fn teammate_population_neither_helps_nor_hurts_loyalty() {
    let pressure = |team, population| {
        let (sim, city) = scenario(&[MAJOR; 3], |w| {
            if team {
                w.initialize_teams(&TEAMS).unwrap();
            }
            w.set_met(A, C);
            let city = found(w, A, 2);
            found(w, B, 18);
            let near = found(w, C, 6);
            w.edit_city(near, |c| c.population = population);
            city
        });
        c6_sim::diplomacy::loyalty::loyalty_per_turn_q8(
            sim.rules(),
            sim.state(),
            sim.runtime(),
            city,
        )
    };
    assert_eq!(pressure(true, 1), pressure(true, 20));
    assert!(pressure(false, 1) > pressure(false, 20));
}

#[test]
fn permanent_allies_are_excluded_from_spy_travel_and_theological_attacks() {
    use c6_sim::espionage::Order;
    let (r, ids) = stock_rules();
    let (mut sim, (city, attacker)) = scenario(&[MAJOR; 3], |w| {
        w.initialize_teams(&TEAMS).unwrap();
        let home = found(w, A, 2);
        found(w, B, 18);
        let city = found(w, C, 11);
        w.player_mut(A)
            .unwrap()
            .insert_civic(ids.c_diplomatic_service);
        economy::complete_item(
            r,
            w,
            &SimRuntime::rebuild(w.state()),
            home,
            c6_state::ProductionItem::Unit(ids.spy),
        );
        let mut unit = |owner, kind, x, holy_city| {
            let id = spawn(w, owner, kind, x);
            let religion = w.insert_religion(c6_state::Religion {
                id: ReligionId::NONE,
                founder: owner,
                holy_city,
                founder_belief: ids.belief_tithe,
                follower_belief: ids.belief_work_ethic,
                worship: None,
                enhancer: None,
            });
            w.edit_unit(id, |u| u.religion = Some(religion));
            id
        };
        let attacker = unit(A, ids.apostle, 7, home);
        unit(C, ids.missionary, 8, city);
        (city, attacker)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.is_visible(plot(11)));
    assert!(view.is_visible(plot(8)));
    assert!(view.legal_attacks(attacker).is_empty());
    let order = Order::Dispatch { spy: 0, city };
    assert!(!view.can_order_spy(order));
    let before = sim.snapshot();
    assert!(sim.execute(A, Command::Espionage(order)).is_err());
    assert!(
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode: AttackMode::Theological,
                plot: plot(8)
            })
        )
        .is_err()
    );
    assert_eq!(sim.state(), &before);
}

#[test]
fn teammate_finishing_from_the_boost_changes_world_priority_in_both_trees() {
    let (r, ids) = stock_rules();
    let tech = ids.apprenticeship;
    let civic = r.civics.iter().find(|c| c.key == "feudalism").unwrap().kind;
    for nested in [false, true] {
        let (sim, ()) = scenario(&[MAJOR; 3], |w| {
            w.initialize_teams(&TEAMS).unwrap();
            if nested {
                let era = w.state().world_era();
                let mut p = w.player_mut(C).unwrap();
                p.tech_progress_mut()[tech.index()] =
                    progression::scaled_research_cost(r.tech(tech).cost, r.tech(tech).era, era) - 1;
                p.civic_progress_mut()[civic.index()] =
                    progression::scaled_research_cost(r.civic(civic).cost, r.civic(civic).era, era)
                        - 1;
            }
            let mut p = w.player_mut(A).unwrap();
            p.set_current_tech(Some(tech));
            p.set_current_civic(Some(civic));
            assert_eq!(progression::credit_science(r, w, A, 100000), Some(tech));
            assert_eq!(progression::credit_culture(r, w, A, 100000), Some(civic));
        });
        let scores = [A, B, C].map(|id| sim.state().players().get(id).unwrap().ages.era_score);
        // Both nested completions see the initiator's ownership, and both
        // outer events see the teammate's completed research in turn.
        assert_eq!(scores, if nested { [2, 0, 2] } else { [4, 0, 0] });
    }
}
