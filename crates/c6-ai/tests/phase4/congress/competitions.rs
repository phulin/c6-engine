use super::*;
use c6_core::{BuildingKind, DistrictKind, ResourceKind, UnitKind};
use c6_rules::{CompetitionKind as Kind, GreatPersonClass as Class, Leader};
use c6_sim::CityOrder;
use c6_sim::state::{
    ProductionItem,
    congress::{Entrant, Stage},
};

fn record(
    kind: Kind,
    stage: Stage,
    scores: &[(PlayerId, i32)],
) -> c6_sim::state::congress::Competition {
    c6_sim::state::congress::Competition {
        kind,
        stage,
        start: 30,
        end: 60,
        entrants: scores
            .iter()
            .map(|&(player, score)| Entrant { player, score })
            .collect(),
    }
}

fn restored(s: GameState) -> Simulator {
    Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap())
        .with_runtime_verification(true)
}

fn step(sim: &Simulator, turn: u32) -> (Simulator, Vec<GameEvent>) {
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn - 1);
    w.set_active_player(B);
    let mut sim = restored(state);
    let events = sim.execute(B, Command::EndTurn).unwrap().events;
    assert_eq!(sim.state().turn(), turn);
    (sim, events)
}

fn ballot(kind: Kind, support: bool, votes: u16) -> Command {
    Command::Vote(Vote {
        choice: Resolution {
            target: Competition(kind),
            support,
        },
        votes,
    })
}

fn vote_pair(kind: Kind, yes: u16, no: u16) -> Simulator {
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 15);
        w.set_turn(30);
        w.set_world_era(Era::Modern);
        for id in [A, B] {
            w.player_mut(id).unwrap().diplomatic_favor = 100;
        }
        {
            let c = w.congress_mut();
            c.next_session = 60;
            c.competitions
                .push(record(kind, Stage::Proposed, &[(A, 0), (B, 0)]));
            c.agenda.push(Issue::Competition(kind));
        };
    });
    let invalid = if kind == Kind::WorldGames {
        Kind::SpaceStation
    } else {
        Kind::WorldGames
    };
    assert!(sim.execute(A, ballot(invalid, true, 1)).is_err());
    sim.execute(A, ballot(kind, true, yes)).unwrap();
    let mut sim = restored(sim.snapshot());
    assert_eq!(sim.state().active_player(), B);
    assert!(sim.execute(B, Command::EndTurn).is_err());
    let events = sim.execute(B, ballot(kind, false, no)).unwrap().events;
    assert!(events.contains(&GameEvent::CompetitionVote {
        kind,
        passed: yes > no
    }));
    assert!(sim.state().congress().resolutions.is_empty());
    sim
}

#[test]
fn positive_member_majority_enrolls_supporters_and_a_tie_rejects_without_resolution_points() {
    let kind = Kind::WorldsFair;
    for (yes, no, stage, favors) in [
        (3, 2, Stage::Approved, [70, 100]),
        (2, 2, Stage::Rejected, [100, 90]),
    ] {
        let sim = vote_pair(kind, yes, no);
        let event = sim.state().congress().competition(kind).unwrap();
        assert_eq!(event.stage, stage);
        for (id, favor) in [(A, favors[0]), (B, favors[1])] {
            let p = sim.state().players().get(id).unwrap();
            assert_eq!(p.diplomatic_victory_points, 0);
            assert_eq!(p.diplomatic_favor, favor);
        }
        let (sim, events) = step(&sim, 31);
        assert_eq!(
            events.contains(&GameEvent::CompetitionStarted(kind)),
            yes > no
        );
        assert_eq!(sim.state().congress().member(kind, A), yes > no);
        assert!(!sim.state().congress().member(kind, B));
    }
}

#[test]
fn injection_windows_use_the_living_roster_and_one_random_proposal() {
    use Kind::*;
    for (era, nobel, choices) in [
        (Era::Industrial, false, vec![]),
        (
            Era::Industrial,
            true,
            vec![NobelLiterature, NobelPeace, NobelPhysics],
        ),
        (Era::Modern, false, vec![WorldsFair]),
        (Era::Atomic, false, vec![WorldGames]),
        (Era::Information, false, vec![ClimateAccords, WorldGames]),
        (
            Era::Future,
            false,
            vec![SpaceStation, ClimateAccords, WorldGames],
        ),
    ] {
        let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 14);
            if nobel {
                w.player_mut(A).unwrap().leader = Some(Leader::Kristina);
            }
            w.set_world_era(era);
            w.set_turn(30);
            advance(w);
        });
        let c = sim.state().congress();
        assert_eq!(
            c.competitions.iter().map(|c| c.kind).collect::<Vec<_>>(),
            choices
        );
        let votes = c
            .agenda
            .iter()
            .filter_map(|i| {
                if let Issue::Competition(k) = i {
                    Some(*k)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        assert_eq!(votes.len(), usize::from(!choices.is_empty()));
        assert!(votes.iter().all(|k| choices.contains(k)));
    }
}

#[test]
fn world_games_unlocks_and_scores_projects_then_expires_before_the_next_ballot() {
    let kind = Kind::WorldGames;
    let sim = vote_pair(kind, 3, 1);
    let city = sim.state().players().get(A).unwrap().capital;
    let project = sim
        .rules()
        .projects
        .iter()
        .find(|d| d.competition == Some((kind, 50)))
        .unwrap();
    assert_eq!(project.cost, 200);
    let item = ProductionItem::Project(project.kind);
    assert!(economy::can_produce(sim.rules(), sim.state(), city, item).is_err());
    let (mut sim, _) = step(&sim, 31);
    sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert_eq!(economy::credit_production(&mut w, city, 20000), Some(item));
    assert_eq!(
        w.state().congress().competition(kind).unwrap().score(A),
        Some(50)
    );
    let (sim, events) = step(&restored(state), 60);
    assert!(
        events
            .iter()
            .position(|e| *e == GameEvent::CompetitionCompleted(kind))
            .unwrap()
            < events
                .iter()
                .position(|e| *e == GameEvent::CongressOpened)
                .unwrap()
    );
    assert!(!sim.state().congress().member(kind, A));
    assert!(economy::can_produce(sim.rules(), sim.state(), city, item).is_err());
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.diplomatic_victory_points, 1);
    assert_eq!(
        (
            p.competition_rewards.campus_tourism,
            p.competition_rewards.stadium_tourism
        ),
        (2, 2)
    );
}

#[test]
fn points_are_whole_positive_changes_by_class_and_never_spending_or_nonmember_awards() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        for kind in [Kind::NobelLiterature, Kind::NobelPhysics, Kind::WorldsFair] {
            w.congress_mut()
                .competitions
                .push(record(kind, Stage::Active, &[(A, 0)]));
        }
        for (class, n) in [
            (Class::Scientist, 375),
            (Class::Scientist, -200),
            (Class::Artist, 299),
            (Class::General, 110),
            (Class::Prophet, 700),
        ] {
            w.change_person_points(A, class, n);
        }
        w.change_person_points(B, Class::Artist, 1200);
    });
    let c = sim.state().congress();
    for (kind, n) in [
        (Kind::NobelLiterature, 2),
        (Kind::NobelPhysics, 3),
        (Kind::WorldsFair, 6),
    ] {
        let event = c.competition(kind).unwrap();
        assert_eq!(event.score(A), Some(n));
        assert_eq!(event.score(B), None);
    }
}

fn scores(kind: Kind, score_a: i32, score_b: i32) -> Simulator {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 15);
        w.set_turn(59);
        w.set_world_era(Era::Future);
        {
            let c = w.congress_mut();
            c.next_session = 90;
            c.competitions
                .push(record(kind, Stage::Active, &[(A, score_a), (B, score_b)]));
        };
    });
    step(&sim, 60).0
}

#[test]
fn tied_winners_are_independent_of_the_positive_score_brackets_and_lockout_survives_reload() {
    let sim = scores(Kind::ClimateAccords, 20, 20);
    let state = sim.state();
    for (p, award) in [(A, 100), (B, 50)] {
        let player = state.players().get(p).unwrap();
        assert_eq!(player.diplomatic_victory_points, 2);
        assert_eq!(player.diplomatic_favor, award);
    }
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .congress_mut()
        .next_session = 120;
    let (sim, _) = step(&restored(state), 118);
    assert_eq!(
        sim.state()
            .congress()
            .competition(Kind::ClimateAccords)
            .unwrap()
            .stage,
        Stage::Completed
    );
    let (sim, _) = step(&sim, 119);
    assert!(
        sim.state()
            .congress()
            .competition(Kind::ClimateAccords)
            .is_none()
    );
    let (sim, _) = step(&sim, 120);
    assert_eq!(
        sim.state()
            .congress()
            .competition(Kind::ClimateAccords)
            .unwrap()
            .stage,
        Stage::Proposed
    );
    let sim = scores(Kind::ClimateAccords, 0, 0);
    assert_eq!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .diplomatic_victory_points,
        0
    );
}

#[test]
fn climate_scoring_uses_changes_in_footprint_and_the_worst_global_increase() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 15);
        w.set_turn(30);
        w.set_world_era(Era::Information);
        {
            let c = w.congress_mut();
            c.next_session = 60;
            c.competitions.push(record(
                Kind::ClimateAccords,
                Stage::Approved,
                &[(A, 0), (B, 0)],
            ));
        };
        {
            let c = w.climate_mut();
            c.map_size = Some(c6_sim::state::climate::MapSize::Duel);
            c.account_mut(A).captured = 50_000;
            c.account_mut(B).current = -4;
        };
    });
    let (sim, _) = step(&sim, 31);
    let event = sim
        .state()
        .congress()
        .competition(Kind::ClimateAccords)
        .unwrap();
    assert_eq!(event.score(A), Some(54));
    assert_eq!(event.score(B), Some(0));
    let (sim, _) = step(&sim, 32);
    assert_eq!(
        sim.state()
            .congress()
            .competition(Kind::ClimateAccords)
            .unwrap()
            .score(A),
        Some(54)
    );
}

#[test]
fn nobel_prizes_recruit_from_the_timeline_and_apply_era_filtered_boosts() {
    let sim = scores(Kind::NobelPeace, 10, 0);
    for class in [
        Class::Musician,
        Class::Scientist,
        Class::Engineer,
        Class::Artist,
    ] {
        assert!(sim.state().great_people().received(A, class), "{class:?}");
    }
    let sim = scores(Kind::NobelPhysics, 10, 5);
    let a = sim.state().players().get(A).unwrap();
    let b = sim.state().players().get(B).unwrap();
    let techs = |p: &c6_sim::state::Player| {
        sim.rules()
            .techs
            .iter()
            .filter(|d| p.tech_boosts.contains(d.kind.index()) && d.era >= Era::Industrial)
            .count()
    };
    assert_eq!((techs(a), techs(b)), (2, 1));
    assert_eq!(
        (
            a.competition_rewards.university_accumulation,
            a.competition_rewards.lab_accumulation
        ),
        (1, 1)
    );
    let sim = scores(Kind::NobelLiterature, 10, 5);
    let rewards = sim.state().players().get(A).unwrap().competition_rewards;
    assert_eq!((rewards.band_sales, rewards.band_discount), (125, 20));
    assert_eq!(
        sim.state()
            .players()
            .get(B)
            .unwrap()
            .competition_rewards
            .band_sales,
        25
    );
    let sim = scores(Kind::WorldsFair, 10, 0);
    let a = sim.state().players().get(A).unwrap();
    assert_eq!(a.free_person_points(), 100);
    assert_eq!(a.person_points(Class::Admiral), 10000);
    assert_eq!(
        sim.rules()
            .civics
            .iter()
            .filter(|d| a.civic_boosts.contains(d.kind.index()) && d.era >= Era::Industrial)
            .count(),
        2
    );
}

#[test]
fn space_station_scores_districts_and_astronauts_and_increases_expedition_speed() {
    let r = stock_rules();
    let (sim, city) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 15);
        for (kind, x) in [(DistrictKind::Spaceport, 3), (DistrictKind::Campus, 1)] {
            economy::complete_item(
                w,
                city,
                ProductionItem::District {
                    kind,
                    plot: plot(x),
                },
            );
        }
        w.set_turn(30);
        w.set_world_era(Era::Future);
        {
            let c = w.congress_mut();
            c.next_session = 90;
            c.competitions.push(record(
                Kind::SpaceStation,
                Stage::Approved,
                &[(A, 0), (B, 0)],
            ));
        };
        city
    });
    let (mut sim, _) = step(&sim, 31);
    let project = r
        .projects
        .iter()
        .find(|p| p.competition == Some((Kind::SpaceStation, 30)))
        .unwrap();
    let item = ProductionItem::Project(project.kind);
    sim.execute(A, Command::City(CityOrder::SetProduction { city, item }))
        .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    assert_eq!(economy::credit_production(&mut w, city, 20000), Some(item));
    assert_eq!(
        w.state()
            .congress()
            .competition(Kind::SpaceStation)
            .unwrap()
            .score(A),
        Some(36)
    );
    w.player_mut(A).unwrap().space.space_stage = 4;
    w.edit_city(city, |c| c.orbital_speed = 1);
    let (sim, _) = step(&restored(state), 60);
    assert_eq!(c6_sim::progression::space::speed(r, sim.state(), A), 4);
    assert_eq!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .competition_rewards
            .space_production,
        40
    );
}

#[test]
fn nobel_peace_uses_net_favor_changes_measured_at_activation_not_positive_transfers() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 15);
        w.set_turn(30);
        w.set_world_era(Era::Industrial);
        {
            let c = w.congress_mut();
            c.next_session = 60;
            c.competitions
                .push(record(Kind::NobelPeace, Stage::Approved, &[(A, 0), (B, 0)]));
        };
        w.player_mut(A).unwrap().change_diplomatic_favor(31);
    });
    let score = |sim: &Simulator| {
        sim.state()
            .congress()
            .competition(Kind::NobelPeace)
            .unwrap()
            .score(A)
    };
    let (sim, _) = step(&sim, 31);
    assert_eq!(score(&sim), Some(0));
    let mut state = sim.snapshot();
    {
        let mut context = c6_sim::SimRuntime::setup();
        let mut world = state.world_mut(&mut context);
        let mut p = world.player_mut(A).unwrap();
        p.change_diplomatic_favor(-21);
        p.change_diplomatic_favor(10);
    }
    let (sim, _) = step(&restored(state), 32);
    assert_eq!(score(&sim), Some(31));
    let (sim, _) = step(&sim, 33);
    assert_eq!(score(&sim), Some(31));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(
        (p.lifetime_favor_received, p.lifetime_favor_gained),
        (41, 31)
    );
}

#[test]
fn physics_prize_improves_extraction_only_where_the_science_buildings_operate() {
    let r = stock_rules();
    let sim = scores(Kind::NobelPhysics, 1, 0);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let home = w.state().players().get(A).unwrap().capital;
    w.set_resource(plot(3), ResourceKind::Iron);
    w.set_improvement(plot(3), c6_core::ImprovementKind::Mine);
    w.player_mut(A)
        .unwrap()
        .insert_tech(r.resource(ResourceKind::Iron).reveal_tech.unwrap());
    let measure = |w: &mut WorldMut<'_>| {
        let before = w
            .state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Iron);
        economy::collect_strategic_resources(w, A);
        w.state()
            .players()
            .get(A)
            .unwrap()
            .strategic_amount(ResourceKind::Iron)
            - before
    };
    let base = measure(&mut w);
    assert!(base > 0);
    w.add_city_building(home, BuildingKind::University);
    w.add_city_building(home, BuildingKind::ResearchLab);
    assert_eq!(measure(&mut w), base + 2);
    w.pillage_building(home, BuildingKind::ResearchLab);
    assert_eq!(measure(&mut w), base + 1);
}

#[test]
fn games_prize_adds_live_campus_tourism_and_stadiums_score_each_round() {
    let r = stock_rules();
    let (sim, home) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 15);
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: DistrictKind::Campus,
                plot: plot(3),
            },
        );
        w.add_city_building(
            city,
            r.buildings
                .iter()
                .find(|b| b.key == "stadium")
                .unwrap()
                .kind,
        );
        w.set_turn(30);
        w.set_world_era(Era::Atomic);
        {
            let c = w.congress_mut();
            c.next_session = 90;
            c.competitions
                .push(record(Kind::WorldGames, Stage::Approved, &[(A, 0), (B, 0)]));
        };
        city
    });
    let tourism =
        |s: &Simulator| c6_sim::progression::culture::player_tourism_per_turn(r, s.state(), A);
    let (sim, _) = step(&sim, 31);
    assert_eq!(
        sim.state()
            .congress()
            .competition(Kind::WorldGames)
            .unwrap()
            .score(A),
        Some(1)
    );
    assert_eq!(sim.state().players().get(A).unwrap().capital, home);
    let before = tourism(&sim);
    let (sim, _) = step(&sim, 60);
    assert_eq!(tourism(&sim), before + 2);
}

#[test]
fn last_member_eliminated_ends_competition_early_without_awarding_a_prize() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 3], |w| {
        found(w, A, 2);
        spawn(w, B, UnitKind::Settler, 15);
        w.set_turn(35);
        let settler = spawn(w, C, UnitKind::Settler, 21);
        w.remove_unit(settler);
        {
            let c = w.congress_mut();
            c.next_session = 60;
            c.competitions
                .push(record(Kind::WorldGames, Stage::Active, &[(C, 100)]));
        };
        assert_eq!(c6_sim::lifecycle::reconcile_defeats(w), vec![C]);
        assert!(!w.state().congress().member(Kind::WorldGames, C));
    });
    let (sim, _) = step(&sim, 36);
    let c = sim
        .state()
        .congress()
        .competition(Kind::WorldGames)
        .unwrap();
    assert_eq!((c.stage, c.end), (Stage::Completed, 35));
    assert_eq!(
        sim.state()
            .players()
            .get(C)
            .unwrap()
            .competition_rewards
            .campus_tourism,
        0
    );
}
