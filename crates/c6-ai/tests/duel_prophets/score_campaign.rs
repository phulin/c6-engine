//! The two holy cities keep their own faith. Neither expands or launches
//! projects for a space victory. All other victory conditions remain live.
use super::*;
use c6_ai::MatchRunner;
use c6_rules::{Age, Era, GameSpeed};
use c6_sim::state::{
    Phase, Victory, VictoryKind,
    congress::{Issue, Resolution, Target, Vote},
};
use c6_sim::{CommandError, GameEvent, lifecycle::ScoreBreakdown};

struct Capital;

fn ballot(v: &PlayerView<'_>, issue: Issue) -> Command {
    // Split every ordinary ballot. The free vote tie favors Rome.
    // Each leader votes to deduct points from their own empire.
    let choice = if issue == Issue::DiplomaticVictory {
        Resolution {
            target: Target::Player(v.actor()),
            support: false,
        }
    } else {
        Resolution {
            target: v.congress_targets(issue)[0],
            support: v.actor() == ROME,
        }
    };
    Command::Vote(Vote { choice, votes: 1 })
}

impl Policy for Capital {
    fn choose_command(&mut self, v: &PlayerView<'_>, rng: &mut Rng) -> Command {
        if v.player().religion.is_none() || v.live_score().specialty_districts == 0 {
            return direct(v, rng);
        }
        match v.iter_obligations().next() {
            None => Command::EndTurn,
            Some(Obligation::Vote(issue)) if !matches!(issue, Issue::Emergency(_)) => {
                ballot(v, issue)
            }
            Some(Obligation::ChooseProduction(city)) => {
                let i = v.stock_ids();
                let item = v
                    .iter_city_construction(city)
                    .find(|x| matches!(x, RepairDistrict(_) | RepairBuilding(_) | Building(_)))
                    .or_else(|| {
                        v.iter_district_sites(city)
                            .find(|x| matches!(x, District { kind, .. } if *kind == i.campus))
                    })
                    .or_else(|| v.iter_city_projects(city).next())
                    // A raider on the Holy Site can block both repairs and
                    // Prayers before the capital has room for a Campus.
                    .or_else(|| {
                        v.iter_city_construction(city)
                            .find(|x| matches!(x, Unit(k) if v.rules().unit(*k).is_combat()))
                    })
                    .expect("capital needs a legal investment or a defender");
                Command::City(CityOrder::SetProduction { city, item })
            }
            Some(_) => HeuristicPolicy::new().choose_command(v, rng),
        }
    }
}

// Reconstruct the two empires from orders and completion events. Repairs
// leave the count unchanged. Stonehenge adds a building and a free Prophet.
fn record(sim: &Simulator, scores: &mut [ScoreBreakdown; 2], event: &GameEvent) {
    match *event {
        GameEvent::CityFounded { owner, .. } if owner == ROME || owner == QIN => {
            scores[owner.index()].cities += 1;
            scores[owner.index()].buildings += if owner == ROME { 2 } else { 1 };
        }
        GameEvent::ProductionCompleted { city, item } => {
            let owner = sim.state().cities().get(city).unwrap().owner;
            let Some(s) = scores.get_mut(owner.index()) else {
                return;
            };
            match item {
                Building(_) => s.buildings += 1,
                Wonder { kind, .. } => {
                    assert_eq!(kind, c6_rules::stock_rules().1.stonehenge);
                    s.wonders += 1;
                    s.buildings += 1;
                }
                District { .. } => s.specialty_districts += 1,
                _ => {}
            }
        }
        GameEvent::TechCompleted { player, .. } if player == ROME || player == QIN => {
            scores[player.index()].technologies += 1
        }
        GameEvent::CivicCompleted { player, .. } if player == ROME || player == QIN => {
            scores[player.index()].civics += 1
        }
        GameEvent::EraScoreAwarded { player, points, .. } if player == ROME || player == QIN => {
            scores[player.index()].era_score += points
        }
        _ => {}
    }
}

fn check_score(sim: &Simulator, actor: PlayerId, mut expected: ScoreBreakdown) {
    let v = PlayerView::from_simulator(sim, actor).unwrap();
    let city = v.own_city(v.player().capital).unwrap();
    expected.population = city.population.into();
    // Granting the last eligible claimant is automatic. Only the Prophets
    // are consumed in this game, and each remains worth five points.
    expected.great_people = v
        .owned_units()
        .filter(|(_, u)| v.rules().great_people_units.contains(&Some(u.kind)))
        .count() as u32;
    if let Some(faith) = v.player().religion {
        expected.great_people += 1;
        // Neither major converts the other. Count the two minor capitals.
        expected.foreign_conversions = sim
            .state()
            .players()
            .iter()
            .filter(|(_, p)| p.kind == PlayerKind::CityState)
            .filter_map(|(_, p)| sim.state().cities().get(p.capital))
            .filter(|c| c.majority_religion() == Some(faith))
            .count() as u32;
    }
    assert_eq!(v.live_score(), expected, "turn {} {actor:?}", v.turn());
    let empire = 5 * expected.cities
        + expected.population
        + 2 * expected.specialty_districts
        + expected.buildings;
    let religion = 5 * expected.beliefs + 2 * expected.foreign_conversions;
    let history = expected.era_score + 5 * expected.great_people + 15 * expected.wonders;
    let research = 3 * expected.civics + 2 * expected.technologies;
    assert_eq!(
        v.live_score().total(),
        (empire + religion + history + research) as i32
    );
}

// A single changed vote is enough to end the very same game before time.
fn support_rome(sim: &Simulator, mut vote: Vote) {
    let mut fork = Simulator::from_snapshot(sim.snapshot());
    let turn = sim.state().turn();
    let points = |sim: &Simulator, id| {
        sim.state()
            .players()
            .get(id)
            .unwrap()
            .diplomatic_victory_points
    };
    let before = [ROME, QIN].map(|id| points(sim, id));
    assert!((16..20).contains(&before[0]));
    vote.choice.support = true;
    let mut cmd = Command::Vote(vote);
    let report = loop {
        let report = finish::replay(&mut fork, cmd);
        if fork.state().congress().agenda.is_empty() {
            break report;
        }
        assert!(fork.state().victory().is_none());
        assert_eq!([ROME, QIN].map(|id| points(&fork, id)), before);
        let actor = fork.state().active_player();
        let v = PlayerView::from_simulator(&fork, actor).unwrap();
        let Some(Obligation::Vote(issue)) = v.iter_obligations().next() else {
            panic!("expected a pending ballot");
        };
        cmd = ballot(&v, issue);
    };
    // Free-vote ties go to the first delegate. Rome agrees with both
    // regular decisions, wins its own +2 resolution and agrees with it.
    assert_eq!(
        [ROME, QIN].map(|id| points(&fork, id)),
        [before[0] + 5, before[1]]
    );
    let mut decisions = report.events.iter().filter_map(|event| match event {
        GameEvent::ResolutionPassed(resolution) => Some(*resolution),
        _ => None,
    });
    assert!(decisions.next().unwrap().support);
    assert!(decisions.next().unwrap().support);
    assert_eq!(decisions.next(), Some(vote.choice));
    assert_eq!(decisions.next(), None);
    let tally = report
        .events
        .iter()
        .position(|e| *e == GameEvent::ResolutionPassed(vote.choice))
        .unwrap();
    let activation = report
        .events
        .iter()
        .position(|e| matches!(e, GameEvent::TurnStarted { .. }))
        .unwrap();
    assert!(tally < activation);
    finish::check(
        &fork,
        &report.events,
        ROME,
        VictoryKind::Diplomacy,
        turn,
        Some(ROME),
    );
}

#[test]
fn qin_wins_on_score_after_500_complete_rounds() {
    let mut sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    assert_eq!(sim.state().game_speed(), GameSpeed::Standard);
    assert_eq!(sim.state().end_turn(), Some(501));
    assert_eq!(sim.state().victory_options(), Default::default());
    let mut rng = sim.state().rng().policy;
    let mut npc = NpcDriver::new();
    let mut scores = [ROME, QIN].map(|id| ScoreBreakdown {
        era_score: sim.state().players().get(id).unwrap().ages.era_score,
        ..Default::default()
    });
    let mut rounds = [0; 2];
    let mut forked = false;
    let mut replay = None;
    let result = Victory {
        winner: QIN,
        kind: VictoryKind::Score,
        turn: 501,
    };
    for _ in 0..60000 {
        let actor = sim.state().active_player();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let turn = v.turn();
        if turn == 500 && replay.is_none() {
            let snapshot = MatchSnapshot {
                state: sim.snapshot(),
                npc_ai: npc.state().clone(),
                policy_rng: rng,
            };
            let bytes = bincode::serialize(&snapshot).unwrap();
            let mut runner = MatchRunner::from_snapshot(
                bincode::deserialize(&bytes).unwrap(),
                vec![Box::new(Capital), Box::new(Capital)],
                false,
            );
            assert_eq!(runner.run_until(499).unwrap().commands_executed, 0);
            let end = runner
                .run_until_observed(500, |_, _, _, forced| assert!(!forced))
                .unwrap();
            assert_eq!(end.victory, Some(result));
            replay = Some(runner.snapshot());
        }
        let decision = if v.player().kind != PlayerKind::Major {
            npc.decide(&sim)
        } else {
            npc.observe_major(&v);
            let cmd = Capital.choose_command(&v, &mut rng);
            let s = &mut scores[actor.index()];
            match cmd {
                Command::Vote(vote)
                    if !forked
                        && actor == ROME
                        && vote.choice.target == Target::Player(ROME)
                        && v.player().diplomatic_victory_points >= 16 =>
                {
                    support_rome(&sim, vote);
                    forked = true;
                }
                Command::Religion(ReligionOrder::FoundReligion { .. }) => s.beliefs += 2,
                Command::EndTurn => {
                    npc.finish_major(&v);
                    rounds[actor.index()] += 1;
                    assert_eq!(rounds[actor.index()], turn);
                    check_score(&sim, actor, *s);
                }
                _ => {}
            }
            cmd.into()
        };
        let cmd = decision.command().clone();
        let report = sim
            .execute_decision(actor, decision)
            .unwrap_or_else(|e| panic!("{turn} {actor:?} {cmd:?} {e:?}"));
        for e in &report.events {
            record(&sim, &mut scores, e)
        }
        if sim.state().victory().is_some() {
            assert_eq!(turn, 500);
            finish::check(
                &sim,
                &report.events,
                QIN,
                VictoryKind::Score,
                501,
                Some(ROME),
            );
            break;
        }
    }
    assert!(forked);
    assert_eq!(rounds, [500, 500]);
    assert_eq!(sim.state().victory(), Some(result));
    let resumed = replay.unwrap();
    assert_eq!(sim.state(), &resumed.state);
    assert_eq!(npc.state(), &resumed.npc_ai);
    assert_eq!(rng, resumed.policy_rng);
    assert_eq!(sim.state().phase(), Phase::Finished);
    assert_eq!(sim.state().world_era(), Era::Future);
    for actor in [ROME, QIN] {
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        assert_eq!(v.player().ages.age, Age::Normal);
        assert!(v.player().ages.dedications.iter().next().is_none());
        assert_eq!(
            v.player().score_turn,
            Some(if actor == ROME { 501 } else { 500 })
        );
        assert!(v.can_extend_game());
        assert!(v.live_score().foreign_conversions > 0);
    }
    reload(&mut sim, &mut npc, &mut rng);
    assert_eq!(
        sim.execute(ROME, Command::EndTurn),
        Err(CommandError::GameFinished)
    );
    let report = sim.execute(QIN, Command::OneMoreTurn).unwrap();
    assert!(
        report
            .events
            .contains(&GameEvent::ExtendedPlay { player: QIN })
    );
    assert_eq!(sim.state().active_player(), ROME);
    let mut runner = MatchRunner::from_snapshot(
        MatchSnapshot {
            state: sim.snapshot(),
            npc_ai: npc.state().clone(),
            policy_rng: rng,
        },
        vec![Box::new(Capital), Box::new(Capital)],
        false,
    );
    runner.run_until(501).unwrap();
    assert_eq!(runner.sim.state().turn(), 502);
    assert_eq!(runner.sim.state().phase(), Phase::Decisions);
    assert_eq!(runner.sim.state().victory(), Some(result));
}
