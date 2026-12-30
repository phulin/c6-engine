use super::aid::{branch, step};
use super::*;
use c6_core::{BeliefId, BuildingKind, UnitKind};
use c6_sim::state::{
    congress::{EmergencyKey, EmergencyKind as Kind, Stage},
    diplomacy::WarCause,
};
use c6_sim::{DiplomacyOrder, ReligionOrder};
const D: PlayerId = PlayerId::new(3);
const MAJOR: PlayerKind = PlayerKind::Major;
fn key(kind: Kind) -> EmergencyKey {
    EmergencyKey { kind, target: A }
}
fn proposal(kind: Kind) -> Command {
    Command::Diplomacy(DiplomacyOrder::ProposeEmergency(key(kind)))
}
fn ballot(kind: Kind, support: bool) -> Command {
    Command::Vote(Vote {
        choice: Resolution {
            target: Emergency(key(kind)),
            support,
        },
        votes: 1,
    })
}
fn setup(w: &mut WorldMut<'_>) {
    for id in [A, B, C] {
        w.edit_player(id, |player| player.diplomatic_favor = 100);
    }
    w.set_met(A, B);
    w.set_met(A, C);
    w.set_turn(30);
    w.set_world_era(Era::Medieval);
    w.edit_congress(|congress| congress.next_session = 110);
}
fn active(sim: &Simulator, kind: Kind) -> Simulator {
    let mut sim = branch(sim, A, |_| {});
    assert!(sim.execute(A, proposal(kind)).is_err());
    let mut sim = branch(&sim, B, |_| {});
    sim.execute(B, proposal(kind)).unwrap();
    let mut sim = step(&sim, 31);
    assert!(sim.execute(A, ballot(kind, true)).is_err());
    sim.execute(A, ballot(kind, false)).unwrap();
    assert!(sim.execute(D, ballot(kind, true)).is_err());
    sim.execute(B, ballot(kind, true)).unwrap();
    let mut sim = branch(&sim, C, |_| {});
    sim.execute(C, ballot(kind, true)).unwrap();
    assert_eq!(
        sim.state().congress().emergency(key(kind)).unwrap().stage,
        Stage::Approved
    );
    step(&sim, 32)
}
fn betrayal(points: i32) -> Simulator {
    let (mut sim, ()) = scenario(&[MAJOR; 4], |w| {
        found(w, A, 2);
        found(w, B, 9);
        found(w, C, 15);
        spawn(w, D, UnitKind::Settler, 21);
        setup(w);
        w.set_alliance_points(A, B, points);
        w.set_war(B, C, true);
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    sim
}
#[test]
fn betrayal_overrides_wars_and_shares_sight_until_timeout() {
    let k = key(Kind::Betrayal);
    assert!(betrayal(319).state().congress().emergency(k).is_none());
    let sim = active(&betrayal(320), k.kind);
    let s = sim.state();
    let e = s.congress().emergency(k).unwrap();
    assert_eq!(
        (e.stage, e.objective, e.end),
        (Stage::Active, Some(plot(2)), 92)
    );
    assert!(!s.congress().can_send_aid(B));
    assert!(!s.is_at_war(B, C));
    assert!(s.diplomacy().has_open_borders(B, C));
    assert!(s.diplomacy().get(B, C).shared_emergency);
    assert_eq!(s.diplomacy().war_cause(A, C), Some(WarCause::Emergency));
    assert_eq!(s.diplomacy().war_cause(A, B), Some(WarCause::Surprise));
    assert_eq!(s.diplomacy().get(C, A).grievances, 0);
    assert_eq!(s.congress().emergency_strength(A, C, true), -3);
    assert_eq!(s.congress().member_trade(B, C), 2);
    assert_eq!(s.congress().emergency_loyalty(plot(2)), 20);
    let old = s.players().get(A).unwrap().diplomatic_favor;
    let era = s.players().get(A).unwrap().ages.era_score;
    let sim = step(&sim, 92);
    assert_eq!(
        sim.state().players().get(A).unwrap().ages.era_score,
        era + 4
    );
    let s = sim.state();
    assert!(s.is_at_war(A, C));
    assert!(s.players().get(A).unwrap().diplomatic_favor >= old + 200);
    assert!(!s.diplomacy().get(B, C).shared_emergency);
    assert!(!s.diplomacy().has_open_borders(C, B));
    assert_eq!(s.congress().member_trade(B, C), 0);
    assert_eq!(s.congress().emergency_strength(A, C, true), 0);
    assert!(!s.congress().emergency(k).unwrap().success);
    assert!(step(&sim, 93).state().congress().emergency(k).is_none());
}
#[test]
fn conquest_checks_victory_ties_and_members_with_cities_on_the_continent() {
    for (ahead, disabled) in [(false, false), (true, false), (false, true)] {
        let (mut sim, unit) = scenario(&[MAJOR; 4], |w| {
            w.set_victory_options(c6_sim::state::VictoryOptions {
                science: !disabled,
                ..Default::default()
            });
            found(w, A, 2);
            found(w, B, 13);
            let city = found(w, B, 8);
            let rival = found(w, C, 19);
            w.add_city_building(rival, BuildingKind::Monument);
            found(w, C, 23);
            spawn(w, D, UnitKind::Settler, 16);
            w.edit_city(city, |c| c.hp = 1);
            setup(w);
            w.set_war(A, B, true);
            w.edit_player(C, |player| player.diplomatic_victory_points = 1);
            if ahead {
                w.edit_player(A, |player| player.diplomatic_victory_points = 2);
            }
            spawn(w, A, UnitKind::Warrior, 7)
        });
        attack(&mut sim, unit, 8);
        assert_eq!(
            sim.state()
                .congress()
                .emergency(key(Kind::Military))
                .is_some(),
            ahead || disabled
        );
    }
}
#[test]
fn city_state_loss_invites_even_former_envoys() {
    let (mut sim, unit) = scenario(&[MAJOR, MAJOR, MAJOR, PlayerKind::CityState], |w| {
        found(w, A, 2);
        found(w, B, 13);
        found(w, C, 19);
        let city = found(w, D, 8);
        w.edit_city(city, |c| c.hp = 1);
        setup(w);
        for p in [B, C] {
            w.set_met(p, D);
            w.add_envoys(p, D, 1);
            w.remove_envoys(p, D, 1);
        }
        w.set_war(A, D, true);
        spawn(w, A, UnitKind::Warrior, 7)
    });
    attack(&mut sim, unit, 8);
    assert!(sim.state().congress().emergencies.is_empty());
    let city = sim.state().pending_capture().unwrap().city;
    let mut razed = branch(&sim, A, |_| {});
    razed
        .execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: Choice::Raze,
            }),
        )
        .unwrap();
    assert!(razed.state().congress().emergencies.is_empty());
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    let e = sim
        .state()
        .congress()
        .emergency(key(Kind::CityState))
        .unwrap();
    assert_eq!(e.victim, Some(D));
    assert_eq!(e.entrants.len(), 2);
}
#[test]
fn holy_city_conversion_has_no_war_and_counts_nonconsecutive_turns() {
    let (mut sim, (unit, city, faith)) = scenario(&[MAJOR; 4], |w| {
        let mut religion = |founder, x| {
            let holy_city = found(w, founder, x);
            let faith = w.insert_religion(c6_sim::state::Religion {
                id: c6_core::ReligionId::NONE,
                founder,
                holy_city,
                founder_belief: BeliefId::Tithe,
                follower_belief: BeliefId::WorkEthic,
                worship: None,
                enhancer: None,
            });
            (holy_city, faith)
        };
        let (_, faith) = religion(A, 2);
        let (city, _) = religion(B, 9);
        religion(C, 15);
        spawn(w, D, UnitKind::Settler, 21);
        setup(w);
        let u = spawn(w, A, UnitKind::Missionary, 8);
        w.edit_unit(u, |u| u.religion = Some(faith));
        (u, city, faith)
    });
    sim.execute(A, Command::Religion(ReligionOrder::SpreadReligion { unit }))
        .unwrap();
    let k = key(Kind::Religious);
    assert_eq!(
        sim.state().cities().get(city).unwrap().majority_religion(),
        Some(faith)
    );
    let sim = active(&sim, k.kind);
    assert!(!sim.state().is_at_war(A, B));
    assert!(!sim.state().diplomacy().get(B, C).shared_emergency);
    let sim = branch(&sim, D, |w| {
        let own = w.state().players().get(B).unwrap().religion.unwrap();
        w.edit_city(city, |c| c.add_religion_pressure(own, 10000));
        w.edit_congress(|congress| {
            congress
                .emergencies
                .iter_mut()
                .find(|e| e.key == k)
                .unwrap()
                .progress = 14
        });
    });
    let sim = step(&sim, 48);
    assert_eq!(sim.state().congress().emergency(k).unwrap().progress, 15);
    let sim = branch(&sim, D, |w| {
        w.edit_city(city, |c| c.add_religion_pressure(faith, 20000))
    });
    let sim = step(&sim, 49);
    assert_eq!(sim.state().congress().emergency(k).unwrap().progress, 15);
    let sim = branch(&sim, D, |w| {
        let own = w.state().players().get(B).unwrap().religion.unwrap();
        w.edit_city(city, |c| c.add_religion_pressure(own, 30000))
    });
    let sim = step(&sim, 50);
    assert_eq!(sim.state().congress().emergency(k).unwrap().progress, 16);
    assert!(
        step(&sim, 51)
            .state()
            .congress()
            .emergency(k)
            .unwrap()
            .success
    );
}
#[test]
fn xp2_score_counts_completed_structures_and_frozen_activations() {
    let rules = stock_rules();
    let (sim, (a, b)) = scenario(&[MAJOR; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, B, 14);
        w.set_turn(199);
        (a, b)
    });
    let initial = lifecycle::victory_score(rules, sim.state(), A);
    let sim = branch(&sim, A, |w| {
        let d = *w
            .state()
            .districts()
            .get(w.state().board().district(plot(2)).unwrap())
            .unwrap();
        w.insert_district(c6_sim::state::District {
            kind: c6_core::DistrictKind::Campus,
            plot: plot(3),
            completed: true,
            pillaged: true,
            ..d
        });
        w.add_city_building(a, BuildingKind::Monument);
        w.complete_wonder(rules.wonders[0].kind, a, plot(1));
        w.edit_player_facts(A, |p| {
            p.civics.insert(c6_core::CivicKind::EarlyEmpire.index());
            p.techs.insert(c6_core::TechKind::Rocketry.index());
        });
    });
    let expected = initial + 2 + 1 + 16 + 3 + 2;
    assert_eq!(lifecycle::victory_score(rules, sim.state(), A), expected);
    let sim = branch(&sim, B, |w| {
        w.set_turn(201);
        w.edit_player(A, |player| player.save_score(201, initial));
        w.edit_city(b, |c| c.population += 1);
    });
    assert_eq!(lifecycle::evaluate_victory(sim.state()).unwrap().winner, B);
    let sim = branch(&sim, A, |w| w.set_turn(202));
    assert_eq!(lifecycle::evaluate_victory(sim.state()).unwrap().winner, A);
}

#[test]
fn xp2_score_tie_uses_lowest_id_even_with_higher_building_count() {
    let (sim, ()) = scenario(&[MAJOR; 2], |w| {
        let a = found(w, A, 2);
        let b = found(w, B, 14);
        w.edit_city(a, |c| c.population += 1);
        w.add_city_building(b, BuildingKind::Monument);
        w.set_turn(201);
    });
    let s = sim.state();
    assert_eq!(
        lifecycle::victory_score(sim.rules(), s, A),
        lifecycle::victory_score(sim.rules(), s, B)
    );
    let result = lifecycle::evaluate_victory(s).unwrap();
    assert_eq!(
        (result.winner, result.kind),
        (A, c6_sim::state::VictoryKind::Score)
    );
}

#[test]
fn capture_scores_attack_and_persistent_rewards_require_participation() {
    let k = key(Kind::Betrayal);
    let sim = active(&betrayal(320), k.kind);
    let city = sim.state().players().get(A).unwrap().capital;
    let mut sim = branch(&sim, B, |w| {
        found(w, A, 5);
        w.edit_city(city, |c| c.hp = 1);
        spawn(w, B, UnitKind::Warrior, 1);
        c6_sim::visibility::refresh_all(w);
    });
    let attacker = *sim.state().players().get(B).unwrap().units.last().unwrap();
    sim.execute(
        B,
        Command::Combat(CombatOrder::Attack {
            attacker,
            plot: plot(2),
            mode: AttackMode::Melee,
        }),
    )
    .unwrap();
    sim.execute(
        B,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    assert_eq!(
        sim.state().congress().emergency(k).unwrap().score(B),
        Some(5)
    );
    let favor = |sim: &Simulator, p| sim.state().players().get(p).unwrap().diplomatic_favor;
    let (b, c) = (favor(&sim, B), favor(&sim, C));
    let era = |s: &Simulator, p| s.state().players().get(p).unwrap().ages.era_score;
    let before = [era(&sim, B), era(&sim, C)];
    let sim = step(&sim, 33);
    assert_eq!([era(&sim, B), era(&sim, C)], before.map(|value| value + 3));
    assert!(sim.state().congress().emergency(k).unwrap().success);
    // Only B scored. The same round charges B for keeping A's original capital.
    assert_eq!(favor(&sim, B), b + 100 - 5);
    assert_eq!(favor(&sim, C), c);
    let sim = step(&sim, 34);
    let congress = sim.state().congress();
    assert!(congress.emergency(k).is_none());
    assert_eq!(congress.emergency_strength(A, B, false), -3);
    assert_eq!(congress.emergency_strength(A, C, true), 0);
}

#[test]
fn an_emergency_target_teammate_is_a_defender_without_a_ballot() {
    use c6_core::TeamId;
    let (mut sim, ()) = scenario(&[MAJOR; 4], |w| {
        w.initialize_teams(&[
            TeamId::new(1),
            TeamId::new(2),
            TeamId::new(3),
            TeamId::new(1),
        ])
        .unwrap();
        for (id, x) in [(A, 2), (B, 9), (C, 15)] {
            found(w, id, x);
        }
        spawn(w, D, UnitKind::Settler, 21);
        setup(w);
        w.set_alliance_points(A, B, 320);
    });
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::DeclareWar { target: B }),
    )
    .unwrap();
    let sim = active(&sim, Kind::Betrayal);
    let s = sim.state();
    for defender in [A, D] {
        assert_eq!(
            s.diplomacy().war_cause(C, defender),
            Some(WarCause::Emergency)
        );
        assert_eq!(
            s.diplomacy().war_cause(B, defender),
            Some(WarCause::Surprise)
        );
    }
    assert!(!s.is_at_war(A, D));
    assert!(s.diplomacy().has_met(C, D));
    assert!(s.diplomacy().get(C, B).shared_emergency);
    assert!(!s.diplomacy().get(C, D).shared_emergency);
}

#[test]
fn duplicate_betrayal_discussions_keep_only_the_first_sender_without_refunding_the_fee() {
    let kind = Kind::Betrayal;
    let mut sim = branch(&betrayal(320), B, |_| {});
    sim.execute(B, proposal(kind)).unwrap();
    let mut sim = branch(&sim, C, |_| {});
    sim.execute(C, proposal(kind)).unwrap();
    for actor in [B, C] {
        assert_eq!(
            sim.state().players().get(actor).unwrap().diplomatic_favor,
            70
        );
    }
    let sim = step(&sim, 31);
    assert_eq!(sim.state().congress().proposals, [(B, key(kind))]);
    assert_eq!(sim.state().congress().agenda, [Issue::Emergency(key(kind))]);
}

#[test]
fn returned_objective_closes_the_incident_even_on_special_session_cooldown() {
    let sim = branch(&betrayal(320), D, |w| {
        w.edit_congress(|c| {
            c.last_special_session = Some(29);
            let e = &mut c.emergencies[0];
            e.key = key(Kind::Military);
            e.objective = Some(plot(9));
        });
    });
    let sim = step(&sim, 31);
    let event = sim
        .state()
        .congress()
        .emergency(key(Kind::Military))
        .unwrap();
    assert_eq!((event.stage, event.end), (Stage::Rejected, 30));
    assert!(
        step(&sim, 32)
            .state()
            .congress()
            .emergency(key(Kind::Military))
            .is_none()
    );
}

#[path = "hostile/outcomes.rs"]
mod outcomes;
