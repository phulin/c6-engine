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
    let winner = lifecycle::evaluate_victory(s).unwrap();
    assert_eq!(winner.winner, A);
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
            w.set_turn(200);
            for (id, score) in [(A, 20), (B, single), (C, 20)] {
                w.player_mut(id).unwrap().save_score(200, score)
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
