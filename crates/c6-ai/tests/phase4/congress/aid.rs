use super::*;
use c6_sim::state::{
    ProductionItem,
    congress::{EmergencyKey, EmergencyKind, Stage},
    diplomacy::{Payment, Terms},
};
use c6_sim::{DiplomacyOrder, diplomacy::deals::Order};

const D: PlayerId = PlayerId::new(3);
const KEY: EmergencyKey = EmergencyKey {
    target: B,
    kind: EmergencyKind::MilitaryAid,
};

fn request() -> Command {
    Command::Diplomacy(DiplomacyOrder::ProposeEmergency(KEY))
}
fn ballot(support: bool, votes: u16) -> Command {
    Command::Vote(Vote {
        choice: Resolution {
            target: Emergency(KEY),
            support,
        },
        votes,
    })
}

pub(super) fn branch(
    sim: &Simulator,
    id: PlayerId,
    setup: impl FnOnce(&mut WorldMut<'_>),
) -> Simulator {
    let mut state: GameState =
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_active_player(id);
    setup(&mut w);
    Simulator::from_snapshot(state).with_runtime_verification(true)
}

pub(super) fn step(sim: &Simulator, turn: u32) -> Simulator {
    let mut sim = branch(sim, D, |w| w.set_turn(turn - 1));
    sim.execute(D, Command::EndTurn).unwrap();
    assert_eq!(sim.state().turn(), turn);
    sim
}

fn attacked(net: i32, known: bool) -> Simulator {
    attack_at_speed(net, known, c6_rules::GameSpeed::Standard)
}
fn attack_at_speed(net: i32, known: bool, speed: c6_rules::GameSpeed) -> Simulator {
    let (mut sim, ()) = scenario_at_speed(&[PlayerKind::Major; 4], speed, |w| {
        for (p, x) in [(A, 2), (B, 9), (C, 15)] {
            found(w, p, x);
            let mut player = w.player_mut(p).unwrap();
            player.set_gold(100000);
            player.set_diplomatic_favor(100);
        }
        spawn(w, D, stock_rules().1.settler, 21);
        w.set_met(A, B);
        if known {
            w.set_met(B, C);
        }
        w.set_turn(30);
        w.set_world_era(Era::Medieval);
        w.edit_congress(|c| c.next_session = 90);
        w.add_grievances(A, B, net + 10);
        w.add_grievances(B, A, 10);
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    branch(&sim, B, |_| {})
}

fn session() -> Simulator {
    let mut sim = attacked(200, true);
    sim.execute(B, request()).unwrap();
    step(&sim, 31)
}

fn passed() -> Simulator {
    let mut sim = session();
    sim.execute(A, ballot(false, 1)).unwrap();
    sim.execute(B, ballot(true, 1)).unwrap();
    sim.execute(C, ballot(true, 1)).unwrap();
    assert_eq!(
        sim.state().congress().emergency(KEY).unwrap().stage,
        Stage::Approved
    );
    sim
}

#[test]
fn declaration_uses_existing_net_grievances_and_requires_two_other_contacts() {
    for (net, known) in [(199, true), (200, false)] {
        let mut sim = attacked(net, known);
        assert!(sim.state().congress().emergency(KEY).is_none());
        assert!(sim.execute(B, request()).is_err());
    }
    let sim = attacked(200, true);
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .emergency_proposals()
            .collect::<Vec<_>>(),
        vec![KEY]
    );
    assert!(
        PlayerView::from_simulator(&sim, C)
            .unwrap()
            .emergency_proposals()
            .next()
            .is_none()
    );
    for (last, eligible) in [(14, true), (15, false), (30, true)] {
        let mut sim = branch(&sim, B, |w| {
            w.edit_congress(|c| c.last_special_session = Some(last));
            w.player_mut(B).unwrap().set_diplomatic_favor(12);
        });
        assert_eq!(sim.execute(B, request()).is_ok(), eligible);
        if eligible {
            assert_eq!(sim.state().players().get(B).unwrap().diplomatic_favor, 0);
            assert!(sim.execute(B, request()).is_err());
        }
    }
}

#[test]
fn emergency_preempts_regular_agenda_checks_invites_and_preserves_resolutions_on_reload() {
    let mut sim = attacked(200, true);
    let old = Resolution {
        target: Units(UnitClass::Melee),
        support: true,
    };
    sim = branch(&sim, B, |w| {
        w.edit_congress(|c| {
            c.next_session = 31;
            c.resolutions.push(old);
        })
    });
    sim.execute(B, request()).unwrap();
    assert_eq!(sim.state().players().get(B).unwrap().diplomatic_favor, 70);
    let mut sim = step(&sim, 31);
    let session = sim.state().congress();
    assert_eq!(session.last_special_session, Some(31));
    assert_eq!(session.next_session, 31);
    assert_eq!(session.agenda, vec![Issue::Emergency(KEY)]);
    assert!(session.pending(D).next().is_none());
    assert!(matches!(
        sim.execute(A, Command::EndTurn),
        Err(CommandError::PendingObligation(Obligation::Vote(_)))
    ));
    let before = sim.state().players().get(A).unwrap().diplomatic_favor;
    sim.execute(A, ballot(false, 2)).unwrap();
    assert_eq!(
        sim.state().players().get(A).unwrap().diplomatic_favor,
        before - 10
    );
    let s: GameState = serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
    let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
    assert_eq!(sim.state().active_player(), B);
    assert!(sim.execute(B, ballot(false, 1)).is_err());
    sim.execute(B, ballot(true, 1)).unwrap();
    sim.execute(C, ballot(true, 2)).unwrap();
    let s = sim.state();
    assert_eq!(s.active_player(), A);
    assert_eq!(s.players().get(A).unwrap().diplomatic_favor, before);
    assert_eq!(s.congress().resolutions, vec![old]);
    assert!(s.congress().agenda.is_empty());
    assert_eq!(s.congress().emergency(KEY).unwrap().score(C), Some(0));
    assert_eq!(s.congress().emergency(KEY).unwrap().score(B), None);
    let sim = branch(&sim, A, |w| {
        let rng = w.state().rng().gameplay;
        advance(w, &mut vec![]);
        assert_eq!(w.state().rng().gameplay, rng);
        assert!(w.state().congress().agenda.is_empty());
    });
    let sim = step(&sim, 32);
    assert!(!sim.state().congress().agenda.is_empty());
    assert_eq!(sim.state().congress().next_session, 62);
    assert_eq!(
        sim.state().congress().emergency(KEY).unwrap().stage,
        Stage::Active
    );
}

#[test]
fn margin_ties_and_self_support_without_a_donor_both_fail() {
    let mut sim = session();
    for (up, n) in [(true, 1), (false, 1)] {
        let mut sim = branch(&sim, A, |_| {});
        sim.execute(A, ballot(false, if up { 2 } else { 1 }))
            .unwrap();
        sim.execute(B, ballot(true, if up { 1 } else { 4 }))
            .unwrap();
        sim.execute(C, ballot(up, n)).unwrap();
        assert_eq!(
            sim.state().congress().emergency(KEY).unwrap().stage,
            Stage::Rejected
        );
    }
    sim.execute(A, ballot(true, 1)).unwrap();
    sim.execute(B, ballot(true, 1)).unwrap();
    sim.execute(C, ballot(false, 1)).unwrap();
    let sim = step(&sim, 32);
    assert_eq!(
        sim.state().congress().emergency(KEY).unwrap().score(A),
        Some(-200)
    );
}

#[test]
fn send_aid_projects_require_activation_and_accepted_gifts_credit_remaining_turns() {
    let sim = passed();
    let city = sim.state().players().get(C).unwrap().capital;
    let kind = sim
        .rules()
        .projects
        .iter()
        .find(|p| p.aid_score == 200)
        .unwrap()
        .kind;
    let item = ProductionItem::Project(kind);
    assert!(economy::can_produce(sim.rules(), sim.state(), city, item).is_err());
    let sim = step(&sim, 32);
    let mut sim = branch(&sim, C, |_| {});
    sim.execute(C, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let previous = sim.state().players().get(B).unwrap().gold;
    let sim = branch(&sim, C, |w| {
        assert_eq!(
            economy::credit_production(sim.rules(), w, city, 20000),
            Some(item)
        )
    });
    assert_eq!(sim.state().players().get(B).unwrap().gold, previous + 20000);
    let mut sim = branch(&sim, C, |w| w.set_turn(52));
    let terms = Terms {
        give: Payment {
            gold: 70,
            gold_per_turn: 2,
            ..Default::default()
        },
        ..Default::default()
    };
    sim.execute(C, Command::Deal(Order::Offer { to: B, terms }))
        .unwrap();
    assert_eq!(
        sim.state().congress().emergency(KEY).unwrap().score(C),
        Some(200)
    );
    let mut sim = branch(&sim, B, |_| {});
    sim.execute(B, Command::Deal(Order::Accept { from: C }))
        .unwrap();
    assert_eq!(
        sim.state().congress().emergency(KEY).unwrap().score(C),
        Some(290)
    );
    let mut war = branch(&sim, C, |w| w.set_turn(55));
    war.execute(
        C,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    assert_eq!(
        war.state().congress().emergency(KEY).unwrap().score(C),
        Some(290)
    );
    // The global sweep alone does not send OnDealItemReneged. A turn
    // of either participant dispatches it before removing the first item.
    let mut unrelated = branch(&war, C, |_| {});
    unrelated.execute(C, Command::ForceEndTurn).unwrap();
    assert_eq!(
        unrelated
            .state()
            .congress()
            .emergency(KEY)
            .unwrap()
            .score(C),
        Some(290)
    );
    let mut war = branch(&war, A, |_| {});
    war.execute(A, Command::ForceEndTurn).unwrap();
    assert_eq!(
        war.state().congress().emergency(KEY).unwrap().score(C),
        Some(276)
    );
    let before = sim
        .state()
        .players()
        .get(C)
        .unwrap()
        .diplomatic_victory_points;
    let sim = step(&sim, 62);
    assert_eq!(
        sim.state()
            .players()
            .get(C)
            .unwrap()
            .diplomatic_victory_points,
        before + 2
    );
    assert!(economy::can_produce(sim.rules(), sim.state(), city, item).is_err());
    assert_eq!(
        sim.state().congress().emergency(KEY).unwrap().stage,
        Stage::Completed
    );
}

#[test]
fn flood_qualification_counts_damage_per_owner_and_allows_later_contacts_to_vote() {
    use c6_core::{Direction, StockRng};
    let ids = stock_rules().1;
    let key = EmergencyKey {
        kind: EmergencyKind::DisasterAid,
        target: A,
    };
    for split in [false, true] {
        let (sim, ()) = scenario(&[PlayerKind::Major; 4], |w| {
            let a = found(w, A, 2);
            let b = found(w, B, 14);
            found(w, C, 18);
            spawn(w, D, ids.settler, 23);
            for x in 3..=10 {
                w.claim_plot_for_city(if split && x == 10 { b } else { a }, plot(x));
                w.set_river(plot(x), Direction::East);
                w.set_floodplain(plot(x), 1, Direction::East.bit());
                w.set_feature(plot(x), c6_rules::Feature::Floodplains);
                w.discover_hazards(plot(x));
                w.set_improvement(plot(x), ids.farm);
            }
            w.set_met(A, B);
            w.set_met(A, C);
            w.set_turn(29);
            w.set_world_era(Era::Medieval);
            w.edit_congress(|c| c.next_session = 90);
        });
        let sim = branch(&sim, D, |w| {
            *w.gameplay_rng() = (1..100000)
                .map(StockRng::from_seed)
                .find(|r| r.clone().below(2000) < 26)
                .unwrap();
        });
        let mut sim = step(&sim, 30);
        assert_eq!(sim.state().climate().disasters.history[0].tiles_damaged, 8);
        if split {
            assert!(sim.state().congress().emergencies.is_empty());
            continue;
        }
        let event = sim.state().congress().emergency(key).unwrap();
        assert_eq!(event.start, 30);
        assert_eq!(event.score(D), None);
        sim.execute(A, Command::Diplomacy(DiplomacyOrder::ProposeEmergency(key)))
            .unwrap();
        let sim = branch(&sim, A, |w| w.set_met(A, D));
        let sim = step(&sim, 31);
        assert_eq!(
            sim.state().congress().pending(D).next(),
            Some(Issue::Emergency(key))
        );
        assert_eq!(
            sim.state().congress().emergency(key).unwrap().score(D),
            Some(0)
        );
    }
}

#[test]
fn disaster_aid_penalizes_only_excess_emissions_and_hostilities_with_the_target() {
    let key = EmergencyKey {
        kind: EmergencyKind::DisasterAid,
        target: B,
    };
    let mut sim = session();
    for player in [A, B, C] {
        sim.execute(player, ballot(true, 1)).unwrap();
    }
    let sim = branch(&sim, A, |w| {
        w.edit_congress(|c| c.emergencies[0].key = key);
        w.edit_climate(|c| {
            c.map_size = Some(c6_sim::state::climate::MapSize::Duel);
            c.account_mut(A).current = -100;
        });
    });
    let sim = step(&sim, 32);
    let climate = sim.state().climate();
    assert_eq!(climate.average_change, 25);
    let event = sim.state().congress().emergency(key).unwrap();
    assert_eq!(event.score(A), Some(-60));
    assert_eq!(event.score(C), Some(0));
}

#[test]
fn last_donor_defeat_ends_request_without_rewards_and_ends_access() {
    let sim = step(&passed(), 32);
    let city = sim.state().players().get(C).unwrap().capital;
    let sim = branch(&sim, D, |w| {
        w.remove_city(city);
        assert_eq!(
            c6_sim::lifecycle::reconcile_defeats(stock_rules().0, w),
            vec![C]
        );
    });
    assert!(!sim.state().congress().can_send_aid(C));
    let sim = step(&sim, 33);
    let event = sim.state().congress().emergency(KEY).unwrap();
    assert_eq!((event.stage, event.end), (Stage::Completed, 32));
    assert_eq!(
        sim.state()
            .players()
            .get(C)
            .unwrap()
            .diplomatic_victory_points,
        0
    );
    let sim = step(&sim, 61);
    assert!(sim.state().congress().emergency(KEY).is_some());
    assert!(step(&sim, 62).state().congress().emergency(KEY).is_none());
}

#[test]
fn the_same_project_supplies_each_beneficiary_and_tied_top_donors_both_gain_points() {
    let sim = step(&passed(), 32);
    let other = EmergencyKey {
        target: D,
        kind: EmergencyKind::DisasterAid,
    };
    let mut sim = branch(&sim, C, |w| {
        w.set_met(C, D);
        w.edit_congress(|c| {
            let mut e = c.emergencies[0].clone();
            e.key = other;
            c.emergencies.push(e);
        });
    });
    let city = sim.state().players().get(C).unwrap().capital;
    let kind = sim
        .rules()
        .projects
        .iter()
        .find(|p| p.aid_score == 200)
        .unwrap()
        .kind;
    let item = ProductionItem::Project(kind);
    sim.execute(C, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let sim = branch(&sim, C, |w| {
        assert_eq!(
            economy::credit_production(sim.rules(), w, city, 20000),
            Some(item)
        );
        for key in [KEY, other] {
            assert_eq!(
                w.state().congress().emergency(key).unwrap().score(C),
                Some(200)
            );
            assert_eq!(
                w.state().players().get(key.target).unwrap().gold,
                sim.state().players().get(key.target).unwrap().gold + 20000
            );
        }
        w.edit_congress(|c| {
            c.emergencies[0]
                .entrants
                .push(c6_sim::state::congress::Entrant {
                    player: A,
                    score: 200,
                })
        });
    });
    let sim = step(&sim, 62);
    let p = |id| sim.state().players().get(id).unwrap();
    assert_eq!(
        (
            p(A).diplomatic_victory_points,
            p(C).diplomatic_victory_points
        ),
        (2, 4)
    );
}

#[test]
fn special_session_gate_uses_raw_turns_while_cache_and_duration_scale() {
    use c6_rules::GameSpeed::*;
    for (speed, spacing, duration) in [
        (Online, 10, 20),
        (Quick, 12, 25),
        (Epic, 20, 40),
        (Marathon, 30, 60),
    ] {
        let sim = attack_at_speed(200, true, speed);
        let last = |turn| {
            branch(&sim, B, |w| {
                w.set_turn(40);
                w.edit_congress(|c| c.last_special_session = Some(turn));
            })
        };
        assert_eq!(
            PlayerView::from_simulator(&last(39), B)
                .unwrap()
                .turns_until_special_meeting(),
            spacing - 1
        );
        assert!(last(25).validate(B, &request()).is_err());
        let mut proposer = last(24);
        proposer.execute(B, request()).unwrap();
        assert_eq!(
            proposer.state().players().get(B).unwrap().diplomatic_favor,
            70
        );
        let mut voted = step(&proposer, 41);
        voted.execute(A, ballot(false, 1)).unwrap();
        voted.execute(B, ballot(true, 1)).unwrap();
        voted.execute(C, ballot(true, 1)).unwrap();
        let e = voted.state().congress().emergency(KEY).unwrap();
        assert_eq!((e.start, e.end), (41, 41 + duration + 1));
    }
}

#[test]
fn overlapping_grants_preserve_aid_progress_until_the_final_request_ends() {
    let sim = step(&passed(), 32);
    let city = sim.state().players().get(C).unwrap().capital;
    let kind = sim
        .rules()
        .projects
        .iter()
        .find(|p| p.aid_score == 200)
        .unwrap()
        .kind;
    let item = ProductionItem::Project(kind);
    let mut sim = branch(&sim, C, |w| {
        w.edit_congress(|c| {
            let mut other = c.emergencies[0].clone();
            other.key.kind = EmergencyKind::DisasterAid;
            other.end = 63;
            c.emergencies.push(other);
        })
    });
    sim.execute(C, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let sim = branch(&sim, C, |w| {
        assert_eq!(economy::credit_production(sim.rules(), w, city, 1000), None);
    });
    let sim = step(&sim, 62);
    assert!(sim.state().congress().emergency(KEY).unwrap().success);
    assert!(sim.state().congress().can_send_aid(C));
    assert_eq!(
        sim.state().cities().get(city).unwrap().queue[0].progress,
        1000
    );
    let sim = step(&sim, 63);
    let c = sim.state().cities().get(city).unwrap();
    assert!(!c.queue.iter().chain(&c.suspended).any(|o| o.item == item));
    assert!(!sim.state().congress().can_send_aid(C));
    assert_eq!(
        sim.state()
            .players()
            .get(C)
            .unwrap()
            .diplomatic_victory_points,
        0
    );
}

#[test]
fn a_lost_target_closes_its_incident_before_the_next_invitee_votes() {
    let mut sim = branch(&session(), A, |w| {
        let city = w.state().players().get(B).unwrap().capital;
        w.transfer_city(city, C);
    });
    let report = sim.execute(A, ballot(true, 1)).unwrap();
    assert!(
        report
            .events
            .contains(&GameEvent::PlayerEliminated { player: B })
    );
    assert!(
        !report
            .events
            .iter()
            .any(|ev| matches!(ev, GameEvent::EmergencyVote { .. }))
    );
    assert!(sim.state().congress().agenda.is_empty());
    assert_eq!(
        sim.state().congress().emergency(KEY).unwrap().stage,
        Stage::Rejected
    );
    assert_eq!(sim.state().active_player(), A);
}

#[test]
fn special_review_separates_simultaneous_requests_and_survives_the_overdue_regular_vote() {
    let mut sim = attacked(200, true);
    sim.execute(B, request()).unwrap();
    let other = EmergencyKey {
        kind: EmergencyKind::DisasterAid,
        target: C,
    };
    let sim = branch(&sim, C, |w| {
        w.set_met(A, C);
        w.edit_congress(|c| {
            c.next_session = 31;
            let mut e = c.emergencies[0].clone();
            e.key = other;
            e.victim = None;
            e.entrants[1].player = B;
            c.emergencies.push(e);
            c.proposals.push((C, other));
        });
    });
    let mut sim = step(&sim, 31);
    assert_eq!(
        sim.state().congress().agenda,
        [Issue::Emergency(KEY), Issue::Emergency(other)]
    );
    for actor in [A, B, C] {
        for key in [other, KEY] {
            let v = PlayerView::from_simulator(&sim, actor).unwrap();
            assert!(v.congress_review().next().is_none());
            let vote = Vote {
                choice: Resolution {
                    target: Emergency(key),
                    support: key == KEY || actor == C,
                },
                votes: 1,
            };
            sim.execute(actor, Command::Vote(vote)).unwrap();
        }
    }
    let view = PlayerView::from_simulator(&sim, D).unwrap();
    let results: Vec<_> = view.congress_review().collect();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].totals(), (3, 0));
    assert_eq!(results[1].totals(), (1, 2));
    assert!(results[0].outcome.support);
    assert!(!results[1].outcome.support);
    assert_eq!(results[0].selections[3], (Some(D), None));
    assert_eq!(view.turns_until_congress(), 0);
    let mut sim = step(&sim, 32);
    let agenda = sim.state().congress().agenda.clone();
    assert_eq!(agenda.len(), 2);
    for actor in [A, B, C, D] {
        for &issue in &agenda {
            let view = PlayerView::from_simulator(&sim, actor).unwrap();
            assert!(view.active_discussions().next().is_none());
            let vote = view.iter_congress_votes(issue).next().unwrap();
            sim.execute(actor, Command::Vote(vote)).unwrap();
        }
    }
    let v = PlayerView::from_simulator(&sim, D).unwrap();
    assert_eq!(
        v.active_discussions().collect::<Vec<_>>(),
        [results[0].clone()]
    );
    assert_eq!(v.congress_review().count(), 2);
    assert!(v.congress_review().all(|item| item.turn == 32));
}

#[test]
fn only_the_first_surviving_item_signals_reneging_after_restore() {
    use c6_sim::state::diplomacy::Exchange::{GiveGold, GiveGoldPerTurn, GiveResource};
    let base = step(&passed(), 32);
    let silk = stock_rules().1.silk;
    for (order, penalty) in [
        (vec![GiveGold, GiveGoldPerTurn, GiveResource], 14),
        (vec![GiveGold, GiveResource, GiveGoldPerTurn], 0),
    ] {
        let mut sim = branch(&base, C, |w| {
            w.set_turn(52);
            w.player_mut(C).unwrap().free_luxuries_mut().push((silk, 1));
        });
        let terms = Terms {
            give: Payment {
                gold: 5,
                gold_per_turn: 2,
                resources: vec![(silk, 1)],
                ..Default::default()
            },
            exchange_order: order,
            ..Default::default()
        };
        sim.execute(C, Command::Deal(Order::Offer { to: B, terms }))
            .unwrap();
        sim.execute(B, Command::Deal(Order::Accept { from: C }))
            .unwrap();
        let mut sim = branch(&sim, C, |w| w.set_turn(55));
        sim.execute(
            C,
            Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
        )
        .unwrap();
        let mut sim = branch(&sim, A, |_| {});
        let before = sim
            .state()
            .congress()
            .emergency(KEY)
            .unwrap()
            .score(C)
            .unwrap();
        sim.execute(A, Command::ForceEndTurn).unwrap();
        assert_eq!(
            sim.state().congress().emergency(KEY).unwrap().score(C),
            Some(before - penalty)
        );
        assert_eq!(
            PlayerView::from_simulator(&sim, B)
                .unwrap()
                .luxury_supply(silk)
                .unwrap()
                .imported,
            0
        );
    }
}

#[test]
fn sender_target_vote_lookup_abstention_and_same_turn_review_after_special_session() {
    use c6_sim::CongressOrder::*;
    let other = EmergencyKey {
        kind: EmergencyKind::DisasterAid,
        target: A,
    };
    let mut sim = branch(&session(), A, |w| {
        w.set_met(A, C);
        w.edit_congress(|c| {
            let mut e = c.emergencies[0].clone();
            e.key = other;
            e.entrants[0].player = B;
            c.emergencies.push(e);
        });
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.discussion_participants(KEY), Some((B, B)));
    assert!(!v.congress_review_due());
    assert!(
        sim.validate(
            A,
            &Command::Congress(VoteDiscussion {
                participants: Some((A, B)),
                votes: 1
            })
        )
        .is_err()
    );
    sim.execute(
        A,
        Command::Congress(VoteDiscussion {
            participants: Some((B, B)),
            votes: 2,
        }),
    )
    .unwrap();
    for id in [A, B, C] {
        sim.execute(id, Command::Congress(SubmitTurn)).unwrap();
        sim = branch(&sim, id, |_| {});
        sim.execute(id, Command::EndTurn).unwrap();
    }
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.congress_review().next().unwrap().totals(), (2, 0));
    assert!(v.congress_review_due());
    sim.execute(A, Command::Congress(Consider)).unwrap();
    let mut sim = branch(&sim, A, |_| {});
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(!v.congress_review_due());
    assert_eq!(v.emergency_proposals().next(), Some(other));
    sim.execute(A, Command::Congress(SelectDiscussion(other)))
        .unwrap();
    let next = step(&sim, 32);
    assert_eq!(next.state().congress().agenda, [Issue::Emergency(other)]);
}
