//! Targeted emergencies require two *other* living majors. Targetless
//! competitions can use both Duel seats. Stage incidents on the README map.
use c6_core::{BeliefId, ImprovementKind, UnitKind};
#[path = "sessions/accords.rs"]
mod accords;
#[path = "sessions/competitions.rs"]
mod competitions;
#[path = "sessions/review.rs"]
mod review;
use super::*;
use c6_core::StockRng;
use c6_rules::{CompetitionKind as Kind, Device, GreatPersonClass};
use c6_sim::state::{
    ProductionItem,
    congress::{EmergencyKey, EmergencyKind, Stage},
};
use c6_sim::{
    DiplomacyOrder, ReligionOrder,
    combat::weapons::{Launcher, Strike},
};

const D: PlayerId = PlayerId::new(3);

fn opening() -> GameState {
    let mut sim = restore(&duel());
    for owner in [A, B, C, D] {
        let p = sim.state().players().get(owner).unwrap();
        let settler = *p
            .units
            .iter()
            .find(|&&u| sim.state().units().get(u).unwrap().kind == UnitKind::Settler)
            .unwrap();
        sim.execute(
            owner,
            Command::Unit(UnitOrder::FoundCity {
                settler,
                name: p.name.clone(),
            }),
        )
        .unwrap();
        if owner == A || owner == B {
            let city = capital(sim.state(), owner);
            for command in [
                Command::Progression(ProgressionOrder::ChooseTech {
                    tech: c6_core::TechKind::Pottery,
                }),
                Command::Progression(ProgressionOrder::ChooseCivic {
                    civic: c6_core::CivicKind::CodeOfLaws,
                }),
                Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item: ProductionItem::Unit(UnitKind::Warrior),
                }),
            ] {
                sim.execute(owner, command).unwrap();
            }
        }
        sim.execute(owner, Command::EndTurn).unwrap();
    }
    while sim.state().active_player() != A {
        sim.execute(sim.state().active_player(), Command::EndTurn)
            .unwrap();
    }
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(120);
    w.set_world_era(Era::Medieval);
    w.set_met(A, B);
    for actor in [A, B] {
        w.set_diplomatic_favor(actor, 100);
        for minor in [C, D] {
            if !w.state().diplomacy().has_met(actor, minor) {
                w.set_met(actor, minor);
            }
        }
    }
    w.set_congress_next_session(121);
    state
}

fn capital(s: &GameState, actor: PlayerId) -> CityId {
    s.players().get(actor).unwrap().capital
}

fn nearby(s: &GameState, city: CityId, lo: u32, hi: u32) -> PlotId {
    let b = s.board();
    b.geometry()
        .in_radius(s.cities().get(city).unwrap().plot, hi)
        .find(|&(p, d)| {
            d >= lo
                && b.is_passable_land(p)
                && b.district(p).is_none()
                && !s.units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap()
        .0
}

fn refresh(w: &mut WorldMut<'_>) {
    c6_sim::visibility::refresh_all(w);
}

fn no_session(s: &GameState, actor: PlayerId, key: EmergencyKey) {
    let mut replay = restore(s);
    assert!(s.congress().emergencies.is_empty());
    assert!(s.congress().proposals.is_empty());
    assert_eq!(s.congress().last_special_session, None);
    let view = PlayerView::from_simulator(&replay, actor).unwrap();
    assert!(
        c6_sim::diplomacy::congress::emergency::proposals(replay.state(), actor)
            .next()
            .is_none()
    );
    assert!(view.emergencies().next().is_none());
    assert!(!s.congress().can_send_aid(actor));
    assert_eq!(s.active_player(), actor);
    assert!(
        replay
            .execute(
                actor,
                Command::Diplomacy(DiplomacyOrder::ProposeEmergency(key))
            )
            .is_err()
    );
    assert!(
        replay
            .execute(actor, ballot(Target::Emergency(key), true))
            .is_err()
    );
    assert_eq!(replay.state(), s);
}

fn boundary(mut state: GameState, turn: u32) -> Simulator {
    let last = state
        .players()
        .iter()
        .find_map(|(id, p)| (p.kind == PlayerKind::Barbarian).then_some(id))
        .unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(turn - 1);
    w.set_active_player(last);
    let mut sim = restore(&state);
    sim.execute(last, Command::EndTurn).unwrap();
    assert_eq!(sim.state().turn(), turn);
    let mut state = sim.snapshot();
    congress::advance(&mut state.world_mut(&mut context));
    restore(&state)
}

#[test]
fn betrayal_and_military_aid_cannot_displace_the_regular_duel_session() {
    let mut state = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_alliance_points(A, B, 320);
    w.add_grievances(A, B, 200);
    let mut sim = restore(&state);
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    assert_eq!(sim.state().diplomacy().get(A, B).grievances, 350);
    let mut state = sim.snapshot();
    state.world_mut(&mut context).set_active_player(B);
    for (kind, target) in [
        (EmergencyKind::MilitaryAid, B),
        (EmergencyKind::Betrayal, A),
    ] {
        no_session(&state, B, EmergencyKey { kind, target });
    }
    let sim = boundary(state, 121);
    assert_eq!(sim.state().congress().agenda.len(), 2);
    assert_eq!(sim.state().congress().next_session, 151);
    assert_eq!(sim.state().congress().last_special_session, None);
    assert_eq!(sim.state().players().get(B).unwrap().diplomatic_favor, 100);
}

#[test]
fn both_city_states_can_be_taken_and_liberated_without_forming_a_coalition() {
    let base = opening();
    for minor in [C, D] {
        let city = capital(&base, minor);
        let plot = base.cities().get(city).unwrap().plot;
        let mut state = base.clone();
        for (actor, enemy, disposition) in [(A, minor, Choice::Keep), (B, A, Choice::Liberate)] {
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            w.set_active_player(actor);
            w.set_human_difficulty(actor, Some(c6_rules::Difficulty::Prince));
            w.set_war(actor, enemy, true);
            if actor == A {
                w.add_envoys(B, minor, 1);
            }
            w.set_city_hp(city, 1);
            let from = nearby(w.state(), city, 1, 1);
            let attacker = spawn_at(&mut w, actor, UnitKind::Horseman, from);
            refresh(&mut w);
            let mut sim = restore(&state);
            sim.execute(
                actor,
                Command::Combat(CombatOrder::Attack {
                    attacker,
                    plot,
                    mode: AttackMode::Melee,
                }),
            )
            .unwrap();
            let mut sim = restore(sim.state());
            sim.execute(
                actor,
                Command::City(CityOrder::ResolveCapture { city, disposition }),
            )
            .unwrap();
            state = sim.snapshot();
            if actor == A {
                assert!(!state.players().get(minor).unwrap().alive);
                assert_eq!(state.cities().get(city).unwrap().owner, A);
                assert_eq!(state.diplomacy().get(A, B).grievances, 50);
                state.world_mut(&mut context).set_active_player(B);
            }
            no_session(
                &state,
                B,
                EmergencyKey {
                    kind: EmergencyKind::CityState,
                    target: A,
                },
            );
        }
        assert_eq!(capital(&state, minor), city);
        assert_eq!(state.suzerain(minor), Some(B));
        assert_eq!(state.diplomacy().get(B, minor).envoys_sent, 3);
        assert_eq!(state.players().get(B).unwrap().diplomatic_favor, 200);
    }
}

#[test]
fn detonation_and_foreign_holy_city_conversion_each_lack_a_second_member() {
    let base = opening();
    let home = capital(&base, A);
    let city = capital(&base, B);
    let target = base.cities().get(city).unwrap().plot;
    for kind in [EmergencyKind::Nuclear, EmergencyKind::Religious] {
        let mut state = base.clone();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        let command = if kind == EmergencyKind::Nuclear {
            let site = nearby(w.state(), city, 3, 6);
            w.claim_plot_for_city(home, site);
            w.set_improvement(site, ImprovementKind::MissileSilo);
            w.set_war(A, B, true);
            w.set_weapon_counts(A, [1, 0]);
            w.set_plot_discovered(A, target, true);
            Command::Launch(Strike {
                device: Device::Nuclear,
                launcher: Launcher::Silo {
                    city: home,
                    plot: site,
                },
                target,
            })
        } else {
            for (founder, holy_city) in [(A, home), (B, city)] {
                w.insert_religion(c6_sim::state::Religion {
                    id: c6_core::ReligionId::NONE,
                    founder,
                    holy_city,
                    founder_belief: BeliefId::Tithe,
                    follower_belief: BeliefId::WorkEthic,
                    worship: None,
                    enhancer: None,
                });
            }
            let faith = w.state().players().get(A).unwrap().religion;
            let site = nearby(w.state(), city, 1, 1);
            let unit = spawn_at(&mut w, A, UnitKind::Missionary, site);
            w.set_unit_religion(unit, faith);
            Command::Religion(ReligionOrder::SpreadReligion { unit })
        };
        refresh(&mut w);
        let mut sim = restore(&state);
        let mut replay = restore(&state);
        let saved = bincode::serialize(&command).unwrap();
        let result = sim.execute(A, command).unwrap();
        assert_eq!(
            replay
                .execute(A, bincode::deserialize(&saved).unwrap())
                .unwrap(),
            result
        );
        assert_eq!(replay.state(), sim.state());
        let mut state = sim.snapshot();
        if kind == EmergencyKind::Nuclear {
            assert!(state.fallout(target) > 0);
            assert!(state.victory().is_none());
        } else {
            assert_eq!(
                state.victory().map(|v| (v.winner, v.kind)),
                Some((A, VictoryKind::Religion))
            );
            assert_eq!(state.diplomacy().get(B, A).history.converted_on, Some(120));
            assert_eq!(
                state.cities().get(city).unwrap().majority_religion(),
                state.players().get(A).unwrap().religion
            );
        }
        state.world_mut(&mut context).set_active_player(B);
        no_session(&state, B, EmergencyKey { kind, target: A });
    }
}

#[test]
fn eight_damaged_farms_do_not_count_the_beneficiary_as_a_donor() {
    use c6_core::Direction;
    let mut s = opening();
    let city = capital(&s, A);
    let center = s.cities().get(city).unwrap().plot;
    let b = s.board();
    let farms: Vec<_> = b
        .geometry()
        .neighborhood(center, 3)
        .filter(|&p| {
            b.is_passable_land(p)
                && b.district(p).is_none()
                && b.owner(p).is_none_or(|id| id == A)
                && b.natural_wonder(p).is_none()
        })
        .take(8)
        .collect();
    assert_eq!(farms.len(), 8);
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for plot in farms {
        if w.state().board().owner(plot).is_none() {
            w.claim_plot_for_city(city, plot);
        }
        w.set_river(plot, Direction::East);
        w.set_floodplain(plot, 10000, Direction::East.bit());
        w.set_feature(plot, c6_rules::Feature::Floodplains);
        w.set_improvement(plot, ImprovementKind::Farm);
    }
    w.set_congress_next_session(151);
    {
        let rivers = w
            .state()
            .climate()
            .disasters
            .rivers
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>();
        for id in rivers {
            w.set_river_named(id, id == 10000);
        }
        w.set_all_volcanoes_named(false);
    };
    w.set_gameplay_rng(StockRng::from_seed(0));
    let sim = boundary(s, 121);
    let event = sim.state().climate().disasters.history.last().unwrap();
    assert_eq!((event.turn, event.tiles_damaged), (121, 8));
    no_session(
        sim.state(),
        A,
        EmergencyKey {
            kind: EmergencyKind::DisasterAid,
            target: A,
        },
    );
}

fn vote_all(sim: &mut Simulator) {
    let agenda = sim.state().congress().agenda.clone();
    for actor in [A, B] {
        for &issue in &agenda {
            let target = congress::choices(sim.state(), actor, issue)[0];
            let cmd = ballot(
                target,
                !matches!(issue, Issue::Sovereignty | Issue::DiplomaticVictory),
            );
            let mut replay = restore(sim.state());
            let report = sim.execute(actor, cmd.clone()).unwrap();
            assert_eq!(replay.execute(actor, cmd).unwrap(), report);
            assert_eq!(sim.state(), replay.state());
        }
    }
}

#[test]
fn modern_draws_and_fair_awards_precede_atomic_voting_and_resolution_expiry() {
    let mut s = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Modern);
    w.set_turn(301);
    // The first two of three draws from the 14 eligible normal issues.
    w.set_gameplay_rng(StockRng::from_seed(96));
    congress::advance(&mut w);
    assert_eq!(w.state().rng().gameplay.call_count(), 5);
    assert_eq!(
        s.congress().agenda,
        [
            Issue::Sovereignty,
            Issue::PublicRelations,
            Issue::DiplomaticVictory,
            Issue::Competition(Kind::WorldsFair)
        ]
    );
    let mut sim = restore(&s);
    vote_all(&mut sim);
    assert_eq!(
        sim.state().congress().outcome(Target::Grievances(A)),
        Some(true)
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.change_person_points(A, GreatPersonClass::Scientist, 299);
    w.change_person_points(B, GreatPersonClass::Writer, 100);
    w.change_person_points(B, GreatPersonClass::Prophet, 500);
    let sim = boundary(s, 302);
    let fair = sim
        .state()
        .congress()
        .competition(Kind::WorldsFair)
        .unwrap();
    assert_eq!(
        (fair.stage, fair.score(A), fair.score(B)),
        (Stage::Active, Some(2), Some(1))
    );
    let mut s = sim.snapshot();
    let before = points(&sim, A);
    let favor = s.players().get(A).unwrap().diplomatic_favor;
    s.world_mut(&mut context).set_world_era(Era::Atomic);
    let mut sim = boundary(s, 331);
    let c = sim.state().congress();
    assert_eq!(
        c.competition(Kind::WorldsFair).unwrap().stage,
        Stage::Completed
    );
    assert_eq!(c.agenda.last(), Some(&Issue::Competition(Kind::WorldGames)));
    assert!(!c.agenda.contains(&Issue::Sovereignty));
    assert_eq!(c.outcome(Target::Grievances(A)), Some(true));
    assert_eq!(points(&sim, A), before + 1);
    let winner = sim.state().players().get(A).unwrap();
    assert_eq!(winner.free_person_points(), 100);
    assert_eq!(winner.diplomatic_favor, favor + 50);
    vote_all(&mut sim);
    assert!(
        !sim.state()
            .congress()
            .resolutions
            .iter()
            .any(|r| r.target.issue() == Issue::Sovereignty)
    );
    assert_eq!(sim.state().congress().next_session, 361);
}

#[test]
fn world_games_expiry_clears_active_waiting_and_suspended_work_before_the_next_vote() {
    let mut s = opening();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_world_era(Era::Atomic);
    w.set_turn(331);
    congress::advance(&mut w);
    let mut sim = restore(&s);
    vote_all(&mut sim);
    let mut sim = boundary(sim.snapshot(), 332);
    let project = sim
        .rules()
        .projects
        .iter()
        .find(|p| p.competition == Some((Kind::WorldGames, 50)))
        .unwrap();
    let item = ProductionItem::Project(project.kind);
    let next = ProductionItem::Unit(UnitKind::Warrior);
    for actor in [A, B] {
        let mut s = sim.snapshot();
        s.world_mut(&mut context).set_active_player(actor);
        sim = restore(&s);
        let city = capital(sim.state(), actor);
        sim.execute(
            actor,
            Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            }),
        )
        .unwrap();
        let mut s = sim.snapshot();
        let mut w = s.world_mut(&mut context);
        if actor == A {
            assert_eq!(economy::credit_production(&mut w, city, 20000), Some(item));
            sim = restore(&s);
            sim.execute(
                actor,
                Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item,
                }),
            )
            .unwrap();
            s = sim.snapshot();
        }
        assert_eq!(
            economy::credit_production(&mut s.world_mut(&mut context), city, 1500),
            None
        );
        sim = restore(&s);
        if actor == A {
            sim.execute(
                actor,
                Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Append,
                    city,
                    item: next,
                }),
            )
            .unwrap();
        } else {
            sim.execute(
                actor,
                Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Replace(0),
                    city,
                    item: next,
                }),
            )
            .unwrap();
            assert!(
                sim.state()
                    .cities()
                    .get(city)
                    .unwrap()
                    .suspended
                    .iter()
                    .any(|o| o.item == item)
            );
            sim.execute(
                actor,
                Command::City(CityOrder::Produce {
                    placement: c6_sim::state::QueuePlacement::Append,
                    city,
                    item,
                }),
            )
            .unwrap();
        }
    }
    let before = [points(&sim, A), points(&sim, B)];
    let sim = boundary(sim.snapshot(), 361);
    let s = sim.state();
    let game = s.congress().competition(Kind::WorldGames).unwrap();
    assert_eq!(
        (game.stage, game.end, game.score(A), game.score(B)),
        (Stage::Completed, 360, Some(50), Some(0))
    );
    assert_eq!(
        [points(&sim, A), points(&sim, B)],
        [before[0] + 1, before[1]]
    );
    assert!(!s.congress().agenda.is_empty());
    for actor in [A, B] {
        let id = capital(s, actor);
        let c = s.cities().get(id).unwrap();
        assert_eq!(c.queue[0].item, next);
        assert!(!c.queue.iter().chain(&c.suspended).any(|o| o.item == item));
        assert!(economy::can_produce(s, id, item).is_err());
    }
}

#[path = "sessions/operations.rs"]
mod operations;
