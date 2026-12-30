use super::*;
use c6_sim::diplomacy;

fn favor(s: &GameState, player: PlayerId) -> i32 {
    s.players().get(player).unwrap().diplomatic_favor
}

#[test]
fn favor_charges_the_net_major_balance_and_keeps_the_capital_charge_after_defeat() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let (r, ids) = stock_rules();
    for id in [A, B, C] {
        let settler = w
            .state()
            .units()
            .iter()
            .find_map(|(u, unit)| (unit.owner == id && unit.kind == ids.settler).then_some(u))
            .unwrap();
        let plot = lifecycle::can_found_city(r, w.state(), id, settler).unwrap();
        lifecycle::apply_found_city(r, ids, &mut w, id, settler, plot, String::new());
    }
    w.player_mut(A).unwrap().set_diplomatic_favor(30);
    w.add_grievances(A, C, 800);
    w.add_grievances(A, B, 300);
    w.add_grievances(B, A, 51);
    for (added, expected) in [(0, 30), (1, 29), (500, 19)] {
        w.add_grievances(A, B, added);
        diplomacy::settle_influence(&mut w, A);
        assert_eq!(favor(w.state(), A), expected);
    }
    diplomacy::settle_influence(&mut w, B);
    assert_eq!(favor(w.state(), B), 0);

    // Taking Ayutthaya does not count as taking a major capital.
    for (id, expected) in [(C, 9), (B, 4)] {
        let city = w.state().players().get(id).unwrap().capital;
        w.transfer_city(city, A);
        lifecycle::reconcile_defeats(r, &mut w);
        assert!(!w.state().players().get(id).unwrap().alive);
        diplomacy::settle_influence(&mut w, A);
        assert_eq!(favor(w.state(), A), expected);
    }
    diplomacy::settle_influence(&mut w, A);
    assert_eq!(favor(w.state(), A), 0);
}

fn votes(target: Target, support: bool, votes: u16) -> Command {
    Command::Vote(Vote {
        choice: Resolution { target, support },
        votes,
    })
}

#[test]
fn energy_tie_uses_building_order_and_victory_tie_uses_committed_favor_before_refunds() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Modern);
    w.set_turn(331);
    w.edit_congress(|c| {
        c.next_session = 361;
        c.agenda = vec![
            Issue::GlobalEnergyTreaty,
            Issue::PublicRelations,
            Issue::DiplomaticVictory,
        ];
    });
    let r = stock_rules().0;
    assert_eq!(
        congress::choices(r, w.state(), A, Issue::DiplomaticVictory),
        [Target::Player(A)]
    );
    w.set_met(A, B);
    assert_eq!(
        congress::choices(r, w.state(), B, Issue::DiplomaticVictory),
        [Target::Player(A), Target::Player(B)]
    );
    assert!(congress::choices(r, w.state(), C, Issue::DiplomaticVictory).is_empty());
    let plants = congress::choices(r, w.state(), A, Issue::GlobalEnergyTreaty);
    let indexes: Vec<_> = plants
        .iter()
        .map(|t| match t {
            Target::PowerPlant(b) => r.building(*b).collection_index,
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(indexes, [33, 115, 116]);
    w.player_mut(A).unwrap().set_diplomatic_favor(55);
    w.player_mut(B).unwrap().set_diplomatic_favor(30);
    let mut sim = restore(&s);
    sim.execute(A, ballot(plants[1], false)).unwrap();
    sim.execute(A, votes(Target::Grievances(A), true, 3))
        .unwrap();
    let before = sim.snapshot();
    for invalid in [ballot(plants[0], true), votes(Target::Player(A), true, 3)] {
        assert!(sim.execute(A, invalid).is_err());
        assert_eq!(&before, sim.state());
    }
    sim.execute(A, votes(Target::Player(A), true, 2)).unwrap();
    let mut sim = restore(sim.state());
    sim.execute(B, ballot(plants[0], false)).unwrap();
    sim.execute(B, votes(Target::Grievances(B), false, 2))
        .unwrap();
    sim.execute(B, votes(Target::Player(B), true, 2)).unwrap();

    // Qin spends 10 of 20 versus Trajan's 10 of 25. Refunding Qin's
    // opposing Public Relations ballot first would reverse the result.
    let c = sim.state().congress();
    assert_eq!(c.outcome(plants[0]), Some(false));
    assert_eq!(c.outcome(Target::Grievances(A)), Some(true));
    assert_eq!(c.outcome(Target::Player(B)), Some(true));
    assert_eq!([points(&sim, A), points(&sim, B)], [1, 4]);
    assert_eq!([favor(sim.state(), A), favor(sim.state(), B)], [20, 20]);
}

#[test]
fn sovereignty_suspends_only_the_unique_bonus_through_the_next_vote() {
    let mut s = duel();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Medieval);
    w.set_turn(121);
    w.set_met(A, C);
    w.add_envoys(A, C, 3);
    let minor = CityState::Ayutthaya;
    assert!(w.state().has_city_state_bonus(A, minor));
    w.edit_congress(|c| {
        c.next_session = 151;
        c.agenda = vec![Issue::Sovereignty, Issue::TradeTreaty];
    });
    let categories = congress::choices(stock_rules().0, w.state(), A, Issue::Sovereignty);
    assert_eq!(categories.len(), 6);
    let mut sim = restore(&s);
    for actor in [A, B] {
        sim.execute(actor, ballot(Target::CityStates(minor.category()), false))
            .unwrap();
        sim.execute(actor, ballot(Target::Trade(actor), true))
            .unwrap();
    }
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    assert_eq!(w.state().suzerain(C), Some(A));
    assert!(!w.state().has_city_state_bonus(A, minor));
    diplomacy::settle_influence(&mut w, A);
    assert_eq!(favor(w.state(), A), 1);
    w.set_turn(150);
    congress::advance(&mut w, &mut vec![]);
    assert!(w.state().congress().agenda.is_empty());
    w.set_turn(151);
    congress::advance(&mut w, &mut vec![]);
    let agenda = w.state().congress().agenda.clone();
    assert_eq!(agenda.len(), 2);
    assert!(!matches!(
        agenda[0],
        Issue::Sovereignty | Issue::TradeTreaty
    ));
    // This inter-round ballot is a normal checkpoint, not the end of
    // the calendar. The driver must leave both delegations untouched.
    let mut checkpoint = c6_ai::stock_heuristic_runner(restore(&s));
    assert_eq!(checkpoint.run_until(150).unwrap().commands_executed, 0);
    assert_eq!(checkpoint.sim.state(), &s);
    let mut sim = checkpoint.sim;
    for actor in [A, B] {
        for issue in &agenda {
            assert!(!sim.state().has_city_state_bonus(A, minor));
            let target = congress::choices(sim.rules(), sim.state(), actor, *issue)[0];
            sim.execute(actor, ballot(target, true)).unwrap();
        }
    }
    assert!(sim.state().has_city_state_bonus(A, minor));
}

// Both delegations vote as in the manual replay below.
struct Delegation(PlayerId);

impl c6_ai::Policy for Delegation {
    fn choose_command(&mut self, view: &PlayerView<'_>, _: &mut c6_core::Rng) -> Command {
        let Some(Obligation::Vote(issue)) = view.iter_obligations().next() else {
            panic!("unexpected activation before adjudication");
        };
        ballot(
            if issue == Issue::DiplomaticVictory {
                Target::Player(self.0)
            } else {
                view.congress_targets(issue)[0]
            },
            true,
        )
    }
}

#[test]
fn the_final_congress_finishes_before_turn_501_scores_or_checks_diplomacy() {
    let base = duel();
    for (score_leader, supported, expected) in [
        (A, A, (A, VictoryKind::Score)),
        (B, A, (A, VictoryKind::Diplomacy)),
        (B, B, (B, VictoryKind::Score)),
    ] {
        let mut s = base.clone();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let last = w
            .state()
            .players()
            .iter()
            .find_map(|(id, p)| (p.kind == PlayerKind::Barbarian).then_some(id))
            .unwrap();
        w.set_turn(500);
        w.set_active_player(last);
        w.set_world_era(Era::Future);
        w.set_met(A, B);
        w.edit_congress(|c| c.next_session = 501);
        w.player_mut(score_leader).unwrap().ages_mut().era_score = 100;
        w.player_mut(supported)
            .unwrap()
            .set_diplomatic_victory_points(15);
        for actor in [A, B] {
            w.player_mut(actor).unwrap().save_score(500, 0);
        }
        let mut sim = restore(&s);
        let opening = sim.execute(last, Command::EndTurn).unwrap();
        assert!(opening.events.contains(&GameEvent::CongressOpened));
        assert!(
            !opening
                .events
                .iter()
                .any(|e| matches!(e, GameEvent::TurnStarted { .. }))
        );
        assert_eq!(sim.state().turn(), 501);
        let agenda = sim.state().congress().agenda.clone();
        assert_eq!(agenda[2], Issue::DiplomaticVictory);
        let mut runner = c6_ai::MatchRunner::new(
            restore(sim.state()),
            vec![
                Box::new(Delegation(supported)),
                Box::new(Delegation(supported)),
            ],
        );
        assert_eq!(runner.run_until(499).unwrap().commands_executed, 0);
        let adjudicated = runner.run_until(500).unwrap();
        assert_eq!(adjudicated.commands_executed, 2 * agenda.len() as u64);
        for actor in [A, B] {
            for &issue in &agenda {
                let target = if issue == Issue::DiplomaticVictory {
                    Target::Player(supported)
                } else {
                    congress::choices(sim.rules(), sim.state(), actor, issue)[0]
                };
                assert!(lifecycle::evaluate_victory(sim.state()).is_none());
                assert_eq!(sim.state().players().get(A).unwrap().score_turn, Some(500));
                let mut replay = restore(sim.state());
                let command = ballot(target, true);
                let report = sim.execute(actor, command.clone()).unwrap();
                assert_eq!(replay.execute(actor, command).unwrap(), report);
                assert_eq!(sim.state(), replay.state());
                if sim.state().congress().agenda.is_empty() {
                    let events = report.events;
                    let passed = events
                        .iter()
                        .rposition(|e| matches!(e, GameEvent::ResolutionPassed(_)))
                        .unwrap();
                    let start = events
                        .iter()
                        .position(|e| {
                            matches!(
                                e,
                                GameEvent::TurnStarted {
                                    turn: 501,
                                    player: A
                                }
                            )
                        })
                        .unwrap();
                    let won = events
                        .iter()
                        .position(|e| matches!(e, GameEvent::VictoryAchieved { .. }))
                        .unwrap();
                    assert!(passed < start && start < won);
                } else {
                    assert!(sim.state().victory().is_none());
                }
            }
        }
        let result = sim.state().victory().unwrap();
        assert_eq!((result.winner, result.kind), expected);
        assert_eq!(adjudicated.victory, Some(result));
        assert_eq!(runner.sim.state(), sim.state());
        assert_eq!(points(&sim, supported), 20);
        assert_eq!(sim.state().players().get(A).unwrap().score_turn, Some(501));
        assert_eq!(sim.state().players().get(B).unwrap().score_turn, Some(500));
        let mut sim = restore(sim.state());
        sim.execute(A, Command::OneMoreTurn).unwrap();
        let events = sim.execute(A, Command::EndTurn).unwrap().events;
        assert!(
            !events
                .iter()
                .any(|e| matches!(e, GameEvent::VictoryAchieved { .. }))
        );
        assert_eq!(sim.state().victory(), Some(result));
        assert_eq!(sim.state().active_player(), B);
    }
}

#[test]
fn a_lost_seat_neither_blocks_the_last_ballot_nor_collects_points() {
    let (r, ids) = stock_rules();
    for lost in [A, B] {
        let survivor = if lost == A { B } else { A };
        let mut s = duel();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(501);
        w.set_world_era(Era::Future);
        w.set_met(A, B);
        w.set_active_player(survivor);
        // The surviving major still has its settler. There is no capital
        // victory to displace the first activation's score requirement.
        let settler = w
            .state()
            .units()
            .iter()
            .find_map(|(id, u)| (u.owner == lost && u.kind == ids.settler).then_some(id))
            .unwrap();
        w.remove_unit(settler);
        w.player_mut(lost)
            .unwrap()
            .set_diplomatic_victory_points(19);
        w.edit_congress(|session| {
            session.agenda = vec![Issue::DiplomaticVictory];
            if lost == A {
                session.ballots.push((
                    A,
                    Vote {
                        choice: Resolution {
                            target: Target::Player(A),
                            support: true,
                        },
                        votes: 5,
                    },
                ));
            }
        });
        if lost == A {
            assert_eq!(lifecycle::reconcile_defeats(r, &mut w), [A]);
        }
        let mut sim = restore(&s);
        let events = sim
            .execute(survivor, ballot(Target::Player(survivor), true))
            .unwrap()
            .events;
        assert_eq!(
            events
                .iter()
                .filter(|e| matches!(e, GameEvent::PlayerEliminated { .. }))
                .count(),
            usize::from(lost == B)
        );
        assert_eq!(sim.state().active_player(), survivor);
        assert!(sim.state().congress().agenda.is_empty());
        assert_eq!(
            sim.state()
                .players()
                .get(lost)
                .unwrap()
                .diplomatic_victory_points,
            19
        );
        assert_eq!(points(&sim, survivor), 3);
        assert_eq!(
            sim.state().victory(),
            Some(Victory {
                winner: survivor,
                kind: VictoryKind::Score,
                turn: 501
            })
        );
    }
}
