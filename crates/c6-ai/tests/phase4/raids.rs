use c6_core::{ImprovementKind, UnitKind};
#[path = "raids/concurrent.rs"]
mod concurrent;
#[path = "raids/controllers.rs"]
mod controllers;
#[path = "raids/scheduler.rs"]
mod scheduler;
#[path = "raids/team_actions.rs"]
mod team_actions;
use c6_sim::{CombatOrder, MovementOrder, RaidOrder};
#[path = "raids/deployment.rs"]
mod deployment;
#[path = "raids/home.rs"]
mod home;
#[path = "raids/naval_contacts.rs"]
mod naval_contacts;
#[path = "raids/projection.rs"]
mod projection;
#[path = "raids/protection.rs"]
mod protection;
#[path = "raids/rampage.rs"]
mod rampage;
#[path = "raids/scouting.rs"]
mod scouting;
#[path = "raids/timing.rs"]
mod timing;
use super::*;
use c6_ai::NpcDriver;
use c6_core::{Rng, TribeId};
use c6_rules::{
    Difficulty,
    barbarians::{TribeKind, TribeName},
};
use c6_sim::state::ScoutReport;

const PLAYERS: &[PlayerKind] = &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian];

fn camp(w: &mut WorldMut<'_>, x: u32, scout_x: u32) -> (TribeId, UnitId) {
    w.place_camp(plot(x), 1);
    let t = w
        .start_tribe(
            plot(x),
            TribeName {
                kind: TribeKind::Melee,
                number: 1,
            },
        )
        .unwrap();
    let u = spawn(w, C, UnitKind::Scout, scout_x);
    w.edit_unit(u, |u| u.tribe = Some(t));
    w.edit_tribe(t, |t| t.scout = u);
    (t, u)
}

#[test]
fn spotting_an_improvement_starts_a_shared_cooldown_without_revealing_the_center() {
    for (difficulty, delay) in [
        (Difficulty::Settler, 18),
        (Difficulty::Prince, 9),
        (Difficulty::Emperor, 3),
        (Difficulty::Immortal, 0),
        (Difficulty::Deity, 0),
    ] {
        let (mut sim, (city, scout, other)) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            w.player_mut(A)
                .unwrap()
                .set_human_difficulty(Some(difficulty));
            let city = found(w, A, 3);
            found(w, A, 15);
            found(w, B, 22);
            w.set_improvement(plot(4), ImprovementKind::Farm);
            let (_, scout) = camp(w, 9, 7);
            let (_, other) = camp(w, 19, 12);
            (city, scout, other)
        });
        sim.execute(
            C,
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(6),
            }),
        )
        .unwrap();
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.is_visible(plot(4)));
        assert!(!v.is_visible(plot(3)));
        assert_eq!(sim.state().tribes()[0].report.unwrap().city, city);
        assert_eq!(sim.state().raid_allowed_turn(A), sim.state().turn() + delay);
        sim.execute(
            C,
            Command::Movement(MovementOrder::MoveUnit {
                unit: other,
                to: plot(13),
            }),
        )
        .unwrap();
        assert_eq!(sim.state().tribes()[1].report.is_some(), delay == 0);
    }
}

#[test]
fn sight_needs_a_visibility_transition_and_an_owned_site() {
    for (improved, shared) in [(false, false), (true, true), (true, false)] {
        let (mut sim, scout) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            found(w, A, 3);
            found(w, B, 22);
            if improved {
                w.set_improvement(plot(4), ImprovementKind::Farm);
            }
            if shared {
                spawn(w, C, UnitKind::Warrior, 5);
            }
            let (_, u) = camp(w, 11, 7);
            let m =
                c6_sim::visibility::snapshot_plot_for_player(stock_rules(), w.state(), C, plot(4));
            w.remember_plot(C, plot(4), m);
            u
        });
        assert!(sim.state().tribes()[0].report.is_none());
        sim.execute(
            C,
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(6),
            }),
        )
        .unwrap();
        assert_eq!(
            sim.state().tribes()[0].report.is_some(),
            improved && !shared
        );
    }
}

#[test]
fn reporting_scout_keeps_first_city_while_spotting_another_player() {
    let (mut sim, (city, scout)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 10);
        let (t, scout) = camp(w, 15, 7);
        w.edit_tribe(t, |t| {
            t.report = Some(ScoutReport {
                owner: A,
                city,
                plot: plot(3),
                difficulty: Difficulty::Prince,
            })
        });
        (city, scout)
    });
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(8),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().tribes()[0].report.unwrap().city, city);
    assert_eq!(sim.state().raid_allowed_turn(B), sim.state().turn() + 9);
}

#[test]
fn recruitment_uses_boldness_available_tags_and_first_weaker_replacement() {
    let (mut sim, (t, units)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 21);
        let (t, _) = camp(w, 11, 12);
        w.edit_tribe(t, |t| {
            t.boldness = 9;
            t.delivered.push(ScoutReport {
                city,
                plot: plot(3),
                owner: A,
                difficulty: Difficulty::Prince,
            });
        });
        let units = [
            (UnitKind::Warrior, 70),
            (UnitKind::Warrior, 40),
            (UnitKind::Warrior, 90),
            (UnitKind::Spearman, 100),
            (UnitKind::Archer, 100),
        ]
        .map(|(kind, hp)| {
            let u = spawn(w, C, kind, 11);
            w.edit_unit(u, |u| {
                u.hp = hp;
                u.tribe = Some(t);
            });
            u
        });
        (t, units)
    });
    let request = |recruits| Command::Raid(RaidOrder::MusterRaid { tribe: t, recruits });
    assert!(sim.validate(C, &request(vec![])).is_err());
    let mut state = sim.snapshot();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_tribe(t, |t| t.boldness = 10);
    sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let before = sim.snapshot();
    for recruits in [
        vec![units[0], units[0]],
        vec![units[3]],
        vec![units[0], units[1], units[2]],
        vec![UnitId::NONE],
    ] {
        assert!(sim.execute(C, request(recruits)).is_err());
        assert!(sim.state() == &before);
    }
    let mut driver = NpcDriver::new();
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let decision = driver.decide_from_view(&view);
    let command = decision.command().clone();
    assert_eq!(command, request(vec![units[2], units[1], units[4]]));
    sim.execute_decision(C, decision).unwrap();
    // Recruitment replaces the first weaker warrior. GetMyUnits reads
    // the resulting controller in player order, not slot order.
    assert_eq!(
        sim.state().tribes()[t.index()]
            .expedition
            .as_ref()
            .unwrap()
            .members,
        [units[1], units[2], units[4]]
    );
    assert!(sim.validate(C, &request(vec![])).is_err());
}

#[test]
fn target_transfer_cancels_sightings_deliveries_and_musters_but_keeps_other_targets() {
    let (sim, (first, second)) = scenario(PLAYERS, |w| {
        let first = found(w, A, 3);
        let second = found(w, B, 21);
        let (id, _) = camp(w, 11, 12);
        let target = ScoutReport {
            city: first,
            owner: A,
            plot: plot(3),
            difficulty: Difficulty::Prince,
        };
        let other = ScoutReport {
            city: second,
            owner: B,
            plot: plot(21),
            difficulty: Difficulty::Prince,
        };
        w.edit_tribe(id, |t| {
            t.report = Some(target);
            t.delivered.extend([target, other, target]);
            t.muster = Some(c6_sim::state::Muster {
                target,
                started: 1,
                assault: false,
            });
        });
        (first, second)
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    s.world_mut(&mut context).transfer_city(first, B);
    let t = &s.tribes()[0];
    assert!(t.report.is_none() && t.muster.is_none());
    // Cancelled records keep their LIFO position until OnTurnActivate.
    assert_eq!(
        t.delivered.iter().map(|r| r.city).collect::<Vec<_>>(),
        [CityId::NONE, second, CityId::NONE]
    );
    s.world_mut(&mut context).remove_city(second);
    assert!(s.tribes()[0].delivered.iter().all(|r| r.city.is_none()));
}

fn resume(mut state: GameState) -> Simulator {
    c6_sim::visibility::refresh_all(
        &mut state.world_with_rules(stock_rules(), &mut c6_sim::SimRuntime::setup()),
    );
    Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(&state).unwrap()).unwrap())
        .with_runtime_verification(true)
}

fn choose(sim: &Simulator, ai: &mut NpcDriver) -> Command {
    let v = PlayerView::from_simulator(sim, C).unwrap();
    let decision = ai.decide_from_view(&v);
    assert!(decision.draws().is_empty(), "{decision:?}");
    decision.command().clone()
}

#[test]
fn two_pillages_recall_the_survivors_then_unlock_a_separate_assault_after_regrouping() {
    use c6_ai::npc::{RaidPhase, TacticalOrder};
    let (mut sim, (id, members, city)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 21);
        w.set_improvement(plot(4), ImprovementKind::Farm);
        w.set_improvement(plot(2), ImprovementKind::Farm);
        let (id, _) = camp(w, 13, 14);
        let members = [
            (UnitKind::Warrior, 4),
            (UnitKind::Warrior, 2),
            (UnitKind::Archer, 5),
        ]
        .map(|(kind, x)| {
            let u = spawn(w, C, kind, x);
            w.edit_unit(u, |u| u.tribe = Some(id));
            u
        });
        w.edit_tribe(id, |t| {
            t.boldness = 24;
            t.raid_score = 15;
            t.delivered.push(ScoutReport {
                owner: A,
                city,
                plot: plot(3),
                difficulty: Difficulty::Prince,
            });
        });
        (id, members, city)
    });
    let mut driver = NpcDriver::new();
    let cmd = choose(&sim, &mut driver);
    assert_eq!(
        cmd,
        Command::Raid(RaidOrder::MusterRaid {
            tribe: id,
            recruits: members.to_vec()
        })
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().tribes()[0].raid_score, 0);
    // A seeded Duel can launch only naval raids. Exercise the same live
    // membership checks on a guaranteed land launch and its restored state.
    assert_eq!(sim.state().tribes()[id.index()].name.kind, TribeKind::Melee);
    team_actions::assert_live_expedition(sim.state(), id);
    sim = resume(sim.snapshot());
    team_actions::assert_live_expedition(sim.state(), id);
    let arrival = choose(&sim, &mut driver);
    assert_eq!(
        arrival,
        Command::Raid(RaidOrder::AdvanceExpedition { tribe: id })
    );
    sim.execute(C, arrival).unwrap();
    // Targets::Update enumerates improvements in plot order, x=2
    // before x=4, independent of the order in which warriors spawned.
    for (i, unit) in members[..2].iter().rev().enumerate() {
        let cmd = choose(&sim, &mut driver);
        assert_eq!(cmd, Command::Combat(CombatOrder::Pillage { unit: *unit }));
        sim.execute(C, cmd).unwrap();
        assert_eq!(sim.state().tribes()[0].raid_score, 5 * (i as i32 + 1));
        driver = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
        );
        sim = resume(sim.snapshot());
    }
    let _ = choose(&sim, &mut driver);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(matches!(
        TacticalOrder::for_unit(&v, &[], members[0]),
        Some(TacticalOrder::RaidCity {
            phase: RaidPhase::Return,
            ..
        })
    ));
    let return_order = Command::Raid(RaidOrder::ReturnRaid { tribe: id });
    assert!(sim.validate(C, &return_order).is_err());
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(2);
    w.move_unit(members[0], plot(12));
    // A single returning member is short of a strict majority.
    sim = resume(s);
    assert!(sim.validate(C, &return_order).is_err());
    let mut s = sim.snapshot();
    s.world_mut(&mut context).move_unit(members[1], plot(8));
    // The second member is five from the camp, but only four from the first.
    sim = resume(s);
    assert_eq!(choose(&sim, &mut driver), return_order);
    sim.execute(C, return_order.clone()).unwrap();
    assert!(sim.validate(C, &return_order).is_err());
    let t = &sim.state().tribes()[0];
    assert!(t.expedition.is_none());
    assert_eq!(t.raided[0].city, city);
    assert!(t.raid_target(2).is_none());
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.set_turn(3);
    w.edit_tribe(id, |t| t.boldness = 25);
    for uid in members {
        w.edit_unit(uid, |u| u.acted_this_turn = false);
    }
    sim = resume(s);
    let cmd = choose(&sim, &mut driver);
    assert_eq!(
        cmd,
        Command::Raid(RaidOrder::MusterRaid {
            tribe: id,
            recruits: members.to_vec()
        })
    );
    sim.execute(C, cmd).unwrap();
    let t = &sim.state().tribes()[0];
    assert!(t.muster.unwrap().assault);
    assert_eq!(t.needed, [1, 1, 0, 0]);
}

#[test]
fn losing_the_last_member_cancels_the_force_and_preserves_waiting_reports() {
    let (mut sim, (id, u)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 21);
        let (id, _) = camp(w, 11, 12);
        let u = spawn(w, C, UnitKind::Warrior, 6);
        w.edit_unit(u, |u| u.tribe = Some(id));
        w.edit_tribe(id, |t| {
            let target = ScoutReport {
                owner: A,
                city,
                plot: plot(3),
                difficulty: Difficulty::Settler,
            };
            t.delivered.extend([target, target]);
            t.boldness = 10;
        });
        (id, u)
    });
    sim.execute(
        C,
        Command::Raid(RaidOrder::MusterRaid {
            tribe: id,
            recruits: vec![u],
        }),
    )
    .unwrap();
    let mut s = sim.snapshot();
    assert!(s.tribes()[0].raid_target(2).is_none());
    let mut context = c6_sim::SimRuntime::setup();
    s.world_mut(&mut context).remove_unit(u);
    assert!(s.tribes()[0].expedition.is_none());
    assert!(s.tribes()[0].raid_target(2).is_some());
}

#[test]
fn raid_clock_requires_a_verified_approach_and_survives_detaching_the_driver() {
    use c6_ai::npc::{RaidPhase, TacticalOrder};
    use c6_sim::state::ExpeditionProgress;
    let (mut sim, (id, u)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 21);
        let (id, _) = camp(w, 13, 14);
        let u = spawn(w, C, UnitKind::Warrior, 12);
        w.edit_unit(u, |u| u.tribe = Some(id));
        w.edit_tribe(id, |t| {
            t.boldness = 25;
            t.delivered.push(ScoutReport {
                owner: A,
                city,
                plot: plot(3),
                difficulty: Difficulty::Settler,
            });
        });
        (id, u)
    });
    let arrival = Command::Raid(RaidOrder::AdvanceExpedition { tribe: id });
    let recall = Command::Raid(RaidOrder::ReturnRaid { tribe: id });
    sim.execute(
        C,
        Command::Raid(RaidOrder::MusterRaid {
            tribe: id,
            recruits: vec![u],
        }),
    )
    .unwrap();
    let before = sim.snapshot();
    for cmd in [arrival.clone(), recall.clone()] {
        assert!(sim.execute(C, cmd).is_err());
        assert!(sim.state() == &before);
    }
    let mut s = before;
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Time spent on the approach does not run down the pillage timer.
    w.set_turn(20);
    w.edit_tribe(id, |t| t.raid_score = 10);
    sim = resume(s);
    assert!(sim.validate(C, &recall).is_err());
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.edit_tribe(id, |t| t.raid_score = 0);
    w.move_unit(u, plot(7));
    // Reaching the ring with zero movement is not an early arrival.
    w.edit_unit(u, |u| u.movement = u.movement_start);
    sim = resume(s);
    assert!(sim.validate(C, &arrival).is_err());
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.move_unit(u, plot(6));
    w.edit_unit(u, |u| u.movement = MovementPoints::ONE);
    sim = resume(s);
    assert!(sim.validate(C, &arrival).is_err());
    let mut s = sim.snapshot();
    s.world_mut(&mut context)
        .edit_unit(u, |u| u.movement = u.movement_start);
    sim = resume(s);
    // One step to the second ring now leaves one movement point.
    assert_eq!(choose(&sim, &mut NpcDriver::new()), arrival);
    sim.execute(C, arrival.clone()).unwrap();
    assert!(sim.validate(C, &arrival).is_err());
    assert_eq!(
        sim.state().tribes()[0]
            .expedition
            .as_ref()
            .unwrap()
            .progress,
        ExpeditionProgress::AtTarget { since: 20 }
    );
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.move_unit(u, plot(12));
    w.set_turn(30);
    sim = resume(s);
    let mut ai = NpcDriver::new();
    let _ = choose(&sim, &mut ai);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(matches!(
        TacticalOrder::for_unit(&v, &[], u),
        Some(TacticalOrder::RaidCity {
            phase: RaidPhase::Pillage { since: 20 },
            ..
        })
    ));
    assert!(sim.validate(C, &recall).is_err());
    let mut s = sim.snapshot();
    s.world_mut(&mut context).set_turn(31);
    sim = resume(s);
    assert_eq!(choose(&sim, &mut NpcDriver::new()), recall);
    sim.execute(C, recall).unwrap();
    assert_eq!(sim.state().tribes()[0].raided.len(), 1);
}

#[test]
fn city_assault_must_assemble_before_target_arrival_and_never_counts_as_a_return() {
    use c6_sim::state::ExpeditionProgress;
    let (mut sim, (id, units)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 21);
        let (id, _) = camp(w, 13, 14);
        let units = [
            (UnitKind::Warrior, 4),
            (UnitKind::Warrior, 8),
            (UnitKind::Archer, 12),
        ]
        .map(|(kind, x)| {
            let u = spawn(w, C, kind, x);
            w.edit_unit(u, |u| u.tribe = Some(id));
            u
        });
        w.edit_tribe(id, |t| {
            t.boldness = 25;
            t.raided.push(ScoutReport {
                owner: A,
                city,
                plot: plot(3),
                difficulty: Difficulty::Settler,
            });
        });
        (id, units)
    });
    let advance = Command::Raid(RaidOrder::AdvanceExpedition { tribe: id });
    sim.execute(
        C,
        Command::Raid(RaidOrder::MusterRaid {
            tribe: id,
            recruits: units.to_vec(),
        }),
    )
    .unwrap();
    assert!(sim.validate(C, &advance).is_err());
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    s.world_mut(&mut context).move_unit(units[1], plot(10));
    sim = resume(s);
    for milestone in [
        ExpeditionProgress::Assembled,
        ExpeditionProgress::AtTarget {
            since: sim.state().turn(),
        },
    ] {
        assert_eq!(choose(&sim, &mut NpcDriver::new()), advance);
        sim.execute(C, advance.clone()).unwrap();
        sim = resume(sim.snapshot());
        assert_eq!(
            sim.state().tribes()[0]
                .expedition
                .as_ref()
                .unwrap()
                .progress,
            milestone
        );
    }
    let mut s = sim.snapshot();
    let mut w = s.world_mut(&mut context);
    w.edit_tribe(id, |t| t.raid_score = 20);
    w.set_turn(22);
    sim = resume(s);
    assert!(sim.validate(C, &advance).is_err());
    assert!(
        sim.validate(C, &Command::Raid(RaidOrder::ReturnRaid { tribe: id }))
            .is_err()
    );
}

#[test]
fn scouting_route_survives_a_checkpoint_and_new_activation() {
    let r = stock_rules();
    let (sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let (_, scout) = camp(w, 2, 4);
        for y in 0..8 {
            for x in 0..=17 {
                let p = PlotId::new(y * 24 + x);
                let m = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), C, p);
                w.remember_plot(C, p, m);
            }
        }
        scout
    });
    let mut ai = NpcDriver::new();
    let mut rng = Rng::from_seed(72);
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let first = ai.choose_command(&view, &mut rng);
    assert!(
        matches!(first,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==scout),
        "{first:?}"
    );
    // Only discovered stops for the current turn are published. The
    // next activation must independently choose the same exploration line.
    let mut q = view.spatial_queries();
    let next = q.barbarian_scout_regional_stop(scout).unwrap();
    assert_eq!(next, plot(7));
    assert!(q.take_path_to(scout, plot(18)).is_none());
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    assert_eq!(ai.state(), restored.state());
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(2);
    w.move_unit(scout, next);
    c6_sim::visibility::refresh_all(&mut w);
    let sim = Simulator::from_snapshot(state);
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let mut copy = rng.clone();
    let second = ai.choose_command(&view, &mut rng);
    assert_eq!(second, restored.choose_command(&view, &mut copy));
    assert!(
        matches!(second,Command::Movement(MovementOrder::MoveUnit{unit,to}) if unit==scout && to == plot(8))
    );
}

#[test]
fn naval_scout_carrying_a_report_stays_reserved_after_local_operation_is_lost() {
    let (sim, (tribe, scout)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        w.player_mut(C)
            .unwrap()
            .techs
            .insert(c6_core::TechKind::Sailing.index());
        let city = found(w, A, 3);
        let other = found(w, B, 16);
        w.place_camp(plot(13), 1);
        w.set_terrain(plot(10), Terrain::Coast, false);
        let tribe = w
            .start_tribe(
                plot(13),
                TribeName {
                    kind: TribeKind::Naval,
                    number: 1,
                },
            )
            .unwrap();
        // A visible land outpost would immediately cancel the report.
        // Annex the site so the messenger stays reserved in fog.
        w.claim_plot_for_city(other, plot(13));
        let scout = spawn(w, C, UnitKind::Galley, 10);
        w.edit_unit(scout, |u| u.tribe = Some(tribe));
        w.edit_tribe(tribe, |t| {
            t.scout = scout;
            t.boldness = 40;
            let report = ScoutReport {
                owner: A,
                city,
                plot: plot(3),
                difficulty: Difficulty::Settler,
            };
            t.delivered.push(report);
            t.report = Some(report);
        });
        (tribe, scout)
    });
    assert!(
        !PlayerView::from_simulator(&sim, C)
            .unwrap()
            .is_visible(plot(13))
    );
    let mut ai = NpcDriver::new();
    let muster = Command::Raid(RaidOrder::MusterRaid {
        tribe,
        recruits: Vec::new(),
    });
    assert_eq!(choose(&sim, &mut ai), muster);
    let mut ai = NpcDriver::new();
    assert_eq!(choose(&sim, &mut ai), muster);
    let staffed = Command::Raid(RaidOrder::MusterRaid {
        tribe,
        recruits: vec![scout],
    });
    assert!(sim.validate(C, &staffed).is_err());
    let mut snapshot = sim.snapshot();
    snapshot
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_tribe(tribe, |t| t.report = None);
    let mut sim = resume(snapshot);
    assert_eq!(choose(&sim, &mut ai), staffed);
    sim.execute(C, staffed).unwrap();
}

#[path = "raids/response.rs"]
mod response;

#[path = "raids/decision_draws.rs"]
mod decision_draws;
