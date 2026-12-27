use super::npc_order;
use crate::*;
use PlayerKind::*;
use c6_ai::{NpcDriver, npc::NpcOperation::*};
use c6_sim::progression::{credit_culture, credit_science};

#[test]
fn founding_precedes_research_and_garrison_swap_survives_checkpoint() {
    let ids = stock_rules().1;
    let (mut sim, (settler, guard, archer)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        (
            spawn(w, C, ids.settler, 10),
            spawn(w, C, ids.warrior, 10),
            spawn(w, C, ids.archer, 11),
        )
    });
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert!(matches!(cmd, Command::Unit(UnitOrder::FoundCity{settler:id,..}) if id==settler));
    sim.execute(C, cmd).unwrap();
    let cmd = npc_order(&sim, &mut ai);
    assert!(matches!(
        cmd,
        Command::Progression(ProgressionOrder::ChooseTech { .. })
    ));
    assert!(ai.state().seats[C.index()].operations.iter().any(
        |op| matches!(op,Garrison{unit,home_plot,..}if *unit==archer && *home_plot==plot(10))
    ));
    sim.execute(C, cmd).unwrap();
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
    );
    for _ in 0..12 {
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(cmd, npc_order(&sim, &mut restored));
        let swapped = matches!(cmd,Command::Movement(MovementOrder::SwapUnits{first,second})if first==archer && second==guard);
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
        if swapped {
            assert_eq!(sim.state().units().get(archer).unwrap().plot, plot(10));
            assert_eq!(sim.state().units().get(guard).unwrap().plot, plot(11));
            return;
        }
    }
    panic!("garrison did not swap");
}

#[test]
fn separate_armies_do_not_sum_and_recon_is_not_siege_strength() {
    let ids = stock_rules().1;
    for (same, scout, expected) in [
        (false, false, false),
        (true, true, false),
        (true, false, true),
    ] {
        let (sim, reserve) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 2);
            found(w, B, 21);
            found(w, C, 10);
            w.set_active_player(C);
            w.set_war(A, C, true);
            w.set_war(B, C, true);
            spawn(w, C, ids.warrior, 10);
            spawn(w, A, ids.warrior, 8);
            spawn(
                w,
                if same { A } else { B },
                if scout { ids.scout } else { ids.warrior },
                12,
            );
            spawn(w, C, ids.warrior, 14)
        });
        let mut ai = NpcDriver::new();
        npc_order(&sim, &mut ai);
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(
            view.own_city_defense_profile(sim.state().players().get(A).unwrap().capital),
            None
        );
        assert_eq!(
            ai.state().seats[C.index()]
                .observations
                .iter()
                .filter(|s| s.owner() != C)
                .count(),
            2
        );
        assert_eq!(
            ai.state().seats[C.index()]
                .operations
                .iter()
                .any(|op| matches!(op,Relief{units,..} if units==&[reserve])),
            expected,
            "{:?}",
            ai.state()
        );
    }
}

#[test]
fn relief_uses_last_seen_for_two_turns_only_and_does_not_read_hidden_moves() {
    let ids = stock_rules().1;
    let (sim, (scout, enemy)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        spawn(w, C, ids.warrior, 10);
        spawn(w, C, ids.warrior, 15);
        (spawn(w, C, ids.scout, 7), spawn(w, A, ids.catapult, 5))
    });
    let mut ai = NpcDriver::new();
    npc_order(&sim, &mut ai);
    assert_eq!(
        ai.state().seats[C.index()]
            .observations
            .iter()
            .filter(|s| s.owner() != C)
            .count(),
        1
    );
    let restored = serde_json::to_vec(ai.state()).unwrap();
    for (elapsed, dest) in [(2, 4), (2, 5), (3, 5)] {
        let mut s = sim.snapshot();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.remove_unit(scout);
        if dest != 5 {
            w.move_unit(enemy, plot(dest));
        }
        w.set_turn(sim.state().turn() + elapsed);
        let mut rt = SimRuntime::rebuild(w.state());
        c6_sim::visibility::refresh_all(stock_rules().0, &mut w, &mut rt);
        let next = Simulator::from_snapshot(s);
        let mut ai = NpcDriver::from_state(serde_json::from_slice(&restored).unwrap());
        for step in 1..elapsed {
            let mut activation = next.snapshot();
            activation
                .world_mut(&mut DeltaLog::new())
                .set_turn(sim.state().turn() + step);
            npc_order(&Simulator::from_snapshot(activation), &mut ai);
        }
        assert!(
            !PlayerView::from_simulator(&next, C)
                .unwrap()
                .is_visible(plot(5))
        );
        npc_order(&next, &mut ai);
        assert_eq!(
            ai.state().seats[C.index()]
                .operations
                .iter()
                .any(|op| matches!(op,Relief{threat,..} if *threat==plot(5))),
            elapsed <= 2
        );
    }
}

#[test]
fn free_city_requires_an_incident_two_fighters_and_caps_retaliation_at_six() {
    let ids = stock_rules().1;
    for (n, attacked, expected) in [(1, true, 0), (2, false, 0), (2, true, 2), (7, true, 6)] {
        let (mut sim, target) = scenario(&[Major, Major, FreeCities], |w| {
            let target = found(w, A, 2);
            found(w, B, 22);
            let home = found(w, C, 13);
            w.set_active_player(C);
            let mut free = c6_state::entities::FreeCity::default();
            for i in 0..n {
                free.roster.push(spawn(
                    w,
                    C,
                    ids.warrior,
                    if i == 0 && !attacked { 4 } else { 8 + i },
                ));
            }
            w.edit_city(home, |c| c.identity.independent = Some(Box::new(free)));
            if attacked {
                w.record_aggressor(plot(13), A);
                w.record_aggressor(plot(13), B);
            }
            target
        });
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        assert!(matches!(
            cmd,
            Command::Progression(ProgressionOrder::ChooseTech { .. })
        ));
        sim.execute(C, cmd).unwrap();
        let cmd = npc_order(&sim, &mut ai);
        assert!(matches!(
            cmd,
            Command::Progression(ProgressionOrder::ChooseCivic { .. })
        ));
        sim.execute(C, cmd).unwrap();
        assert_eq!(
            ai.state().seats[C.index()]
                .operations
                .iter()
                .find_map(|op| match op {
                    FreeCityAssault {
                        target_city, units, ..
                    } if *target_city == target => Some(units.len()),
                    _ => None,
                })
                .unwrap_or(0),
            expected
        );
        if expected > 0 {
            let order = npc_order(&sim, &mut ai);
            let Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity { city, units }) = &order else {
                panic!("{order:?}")
            };
            let duplicate = Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity {
                city: *city,
                units: vec![units[0]; 2],
            });
            assert!(sim.execute(C, duplicate).is_err());
            sim.execute(C, order.clone()).unwrap();
            assert!(sim.execute(C, order).is_err());
        }
    }
}

#[test]
fn odd_living_major_quorum_assigns_one_point_short_without_completing_or_boosting() {
    let (r, ids) = stock_rules();
    let t = ids.mining;
    let k = ids.c_code_of_laws;
    let dead = PlayerId::new(3);
    let minor = PlayerId::new(4);
    let free = PlayerId::new(5);
    let barb = PlayerId::new(6);
    let (sim, ()) = scenario(
        &[Major, Major, Major, Major, CityState, FreeCities, Barbarian],
        |w| {
            w.player_mut(dead).unwrap().set_alive(false);
            w.player_mut(dead).unwrap().insert_tech(t);
            w.player_mut(dead).unwrap().insert_civic(k);
            for id in [A, B, C, minor] {
                let mut p = w.player_mut(id).unwrap();
                p.set_current_tech(Some(t));
                p.set_current_civic(Some(k));
            }
            let complete = |w: &mut WorldMut<'_>, id| {
                assert_eq!(credit_science(r, w, id, 100_000), Some(t));
                assert_eq!(credit_culture(r, w, id, 100_000), Some(k));
            };
            complete(w, A);
            assert_eq!(
                w.state().players().get(minor).unwrap().tech_progress[t.index()],
                0
            );
            assert_eq!(
                w.state().players().get(free).unwrap().civic_progress[k.index()],
                0
            );
            complete(w, B);
            let a = w.state().players().get(A).unwrap();
            let science = a.tech_progress[t.index()] - 100;
            let culture = a.civic_progress[k.index()] - 100;
            for id in [minor, free] {
                let p = w.state().players().get(id).unwrap();
                assert_eq!(p.tech_progress[t.index()], science);
                assert_eq!(p.civic_progress[k.index()], culture);
                assert_eq!(p.lifetime_culture, i64::from(culture));
                assert!(!p.has_tech(t) && !p.has_civic(k));
                assert!(!p.tech_boosts.contains(t.index()) && !p.civic_boosts.contains(k.index()));
            }
            assert_eq!(credit_science(r, w, minor, 75), None);
            assert_eq!(credit_culture(r, w, minor, 75), None);
            complete(w, C);
            let p = w.state().players().get(minor).unwrap();
            assert_eq!(p.tech_progress[t.index()], science);
            assert_eq!(p.civic_progress[k.index()], culture);
            assert_eq!(p.lifetime_culture, i64::from(culture + 75));
            assert_eq!(credit_science(r, w, minor, 100), Some(t));
            assert_eq!(credit_culture(r, w, minor, 100), Some(k));
        },
    );
    let p = sim.state().players().get(barb).unwrap();
    assert_eq!(p.tech_progress[t.index()], 0);
    assert_eq!(p.civic_progress[k.index()], 0);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn free_city_retaliates_for_combat_and_pillage_against_the_first_city_only() {
    let ids = stock_rules().1;
    for pillage in [false, true] {
        let (mut sim, (home, target, attacker)) = scenario(&[Major, Major, FreeCities], |w| {
            let target = found(w, A, 2);
            found(w, A, 7);
            found(w, B, 21);
            let home = found(w, C, 13);
            w.edit_city(home, |c| c.identity.independent = Some(Box::default()));
            w.set_improvement(plot(12), ids.farm);
            let attacker = spawn(w, A, if pillage { ids.warrior } else { ids.archer }, 12);
            (home, target, attacker)
        });
        let order = if pillage {
            CombatOrder::Pillage { unit: attacker }
        } else {
            CombatOrder::Attack {
                attacker,
                mode: AttackMode::Ranged,
                plot: plot(13),
            }
        };
        sim.execute(A, Command::Combat(order)).unwrap();
        let saved = serde_json::to_vec(sim.state()).unwrap();
        let restored: GameState = serde_json::from_slice(&saved).unwrap();
        let raid = restored
            .cities()
            .get(home)
            .unwrap()
            .identity
            .independent
            .as_ref()
            .unwrap()
            .retaliation
            .as_ref()
            .unwrap();
        assert_eq!((raid.attacker, raid.city, raid.plot), (A, target, plot(2)));
        assert_eq!(raid.members, None);
    }
}

#[test]
fn free_city_independence_inherits_and_spawns_only_eligible_guards() {
    let ids = stock_rules().1;
    let (mut sim, home) = scenario(&[CityState, Major, Major, Major], |w| {
        found(w, A, 21);
        let id = found(w, B, 6);
        found(w, B, 16);
        let rival = found(w, C, 10);
        w.edit_city(rival, |c| c.population = 30);
        w.set_met(B, C);
        found(w, PlayerId::new(3), 2);
        w.player_mut(B).unwrap().insert_tech(ids.masonry);
        w.edit_city(id, |c| c.loyalty = 1);
        id
    });
    sim.execute(A, Command::EndTurn).unwrap();
    let s = sim.state();
    let c = s.cities().get(home).unwrap();
    let f = c.identity.independent.as_ref().unwrap();
    assert_eq!(f.roster.len(), 2);
    assert!(f.walls.contains(&ids.ancient_walls));
    assert_eq!(f.turns_since_unit, 0);
    assert_eq!(f.recruits[0], Some(ids.warrior));
    assert_eq!(f.recruits[3], Some(ids.builder));
    for &uid in &f.roster {
        let u = s.units().get(uid).unwrap();
        assert_eq!((u.owner, u.kind), (c.owner, ids.warrior));
        assert!(s.board().geometry().distance(u.plot, c.plot) <= 3);
        assert_eq!(s.board().district(u.plot), None);
    }
    assert_eq!(s.players().get(c.owner).unwrap().kind, FreeCities);
    sim.runtime().verify_matches_rebuild(s).unwrap();
}

#[test]
fn free_city_fifth_activation_recruits_builder_for_pillaged_plot_and_respects_idle_cap() {
    let ids = stock_rules().1;
    for (elapsed, idle, expected) in [(3, 2, 2), (4, 2, 3), (4, 6, 6)] {
        let (mut sim, city) = scenario(&[CityState, FreeCities, Major, Major], |w| {
            found(w, A, 2);
            let city = found(w, B, 10);
            found(w, C, 18);
            found(w, PlayerId::new(3), 22);
            let roster = (0..idle).map(|i| spawn(w, B, ids.warrior, 6 + i)).collect();
            let f = c6_state::entities::FreeCity {
                roster,
                turns_since_unit: elapsed,
                recruits: [
                    Some(ids.warrior),
                    Some(ids.slinger),
                    None,
                    Some(ids.builder),
                ],
                ..Default::default()
            };
            w.edit_city(city, |c| c.identity.independent = Some(Box::new(f)));
            w.set_improvement(plot(11), ids.farm);
            w.set_improvement_pillaged(plot(11), true);
            city
        });
        sim.execute(A, Command::EndTurn).unwrap();
        let s = sim.state();
        let f = s
            .cities()
            .get(city)
            .unwrap()
            .identity
            .independent
            .as_ref()
            .unwrap();
        assert_eq!(f.roster.len(), expected);
        if expected == 3 {
            assert_eq!(
                s.units().get(*f.roster.last().unwrap()).unwrap().kind,
                ids.builder
            );
            assert_eq!(f.turns_since_unit, 0);
        } else {
            assert_eq!(f.turns_since_unit, elapsed + 1);
        }
        sim.runtime().verify_matches_rebuild(s).unwrap();
    }
}
