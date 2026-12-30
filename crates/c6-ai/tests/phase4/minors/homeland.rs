use super::npc_order;
use crate::*;
use PlayerKind::*;
use c6_ai::{NpcDriver, npc::NpcOperation::*};
use c6_core::{ImprovementKind, TechKind, UnitKind};
use c6_sim::progression::{credit_culture, credit_science};

#[test]
fn opening_roster_holds_before_research_then_garrison_swap_survives_next_turn_checkpoint() {
    let (mut sim, (settler, guard, archer)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        (
            spawn(w, C, UnitKind::Settler, 10),
            spawn(w, C, UnitKind::Warrior, 10),
            spawn(w, C, UnitKind::Archer, 11),
        )
    });
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert!(matches!(cmd, Command::Unit(UnitOrder::FoundCity{settler:id,..}) if id==settler));
    sim.execute(C, cmd).unwrap();
    for unit in [guard, archer] {
        let mut restored = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(cmd, npc_order(&sim, &mut restored));
        assert_eq!(cmd, Command::Movement(MovementOrder::SkipUnit { unit }));
        assert_eq!(
            ai.state().seats[C.index()].activation.phase(),
            c6_ai::npc::ActivationPhase::Setup
        );
        sim.execute(C, cmd).unwrap();
    }
    let cmd = npc_order(&sim, &mut ai);
    assert!(matches!(
        cmd,
        Command::Progression(ProgressionOrder::ChooseTech { .. })
    ));
    assert!(ai.state().seats[C.index()].operations.is_empty());
    sim.execute(C, cmd).unwrap();
    loop {
        let order = npc_order(&sim, &mut ai);
        if order == Command::EndTurn {
            break;
        }
        assert!(!matches!(order, Command::Movement(_)));
        sim.execute(C, order).unwrap();
    }
    let mut next = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = next.world_mut(&mut context);
    w.set_turn(sim.state().turn() + 1);
    w.set_war(A, C, true);
    spawn(&mut w, A, UnitKind::Catapult, 8);
    for unit in [guard, archer] {
        w.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
    }
    let mut sim = Simulator::from_snapshot(next);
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
            assert!(ai.state().seats[C.index()].operations.iter().any(
                |op| matches!(op,Garrison{unit,home_plot,..}if *unit==archer && *home_plot==plot(10))
            ));
            assert_eq!(sim.state().units().get(archer).unwrap().plot, plot(10));
            assert_eq!(sim.state().units().get(guard).unwrap().plot, plot(11));
            return;
        }
    }
    panic!("garrison did not swap");
}

#[test]
fn separate_armies_do_not_sum_and_recon_is_not_siege_strength() {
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
            spawn(w, C, UnitKind::Warrior, 10);
            spawn(w, A, UnitKind::Warrior, 8);
            spawn(
                w,
                if same { A } else { B },
                if scout {
                    UnitKind::Scout
                } else {
                    UnitKind::Warrior
                },
                12,
            );
            spawn(w, C, UnitKind::Warrior, 14)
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
    let (sim, (scout, enemy)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        w.set_war(A, C, true);
        spawn(w, C, UnitKind::Warrior, 10);
        spawn(w, C, UnitKind::Warrior, 15);
        (
            spawn(w, C, UnitKind::Scout, 7),
            spawn(w, A, UnitKind::Catapult, 5),
        )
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
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.remove_unit(scout);
        if dest != 5 {
            w.move_unit(enemy, plot(dest));
        }
        w.set_turn(sim.state().turn() + elapsed);
        c6_sim::visibility::refresh_all(&mut w);
        let next = Simulator::from_snapshot(s);
        let mut ai = NpcDriver::from_state(serde_json::from_slice(&restored).unwrap());
        for step in 1..elapsed {
            let mut activation = next.snapshot();
            activation
                .world_mut(&mut c6_sim::SimRuntime::setup())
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
fn free_city_requires_an_incident_and_two_fighters_before_retaliation() {
    for (n, attacked, expected) in [(1, true, 1), (2, false, 0), (2, true, 2), (7, true, 2)] {
        let (mut sim, target) = scenario(&[Major, Major, FreeCities], |w| {
            let target = found(w, A, 2);
            found(w, B, 22);
            let home = found(w, C, 13);
            w.set_active_player(C);
            let mut free = c6_sim::state::entities::FreeCity::default();
            for i in 0..n {
                free.roster.push(spawn(
                    w,
                    C,
                    UnitKind::Warrior,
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
        if expected >= 2 {
            let order = npc_order(&sim, &mut ai);
            let Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity { city, units }) = &order else {
                panic!("{order:?}")
            };
            if n == 7 {
                let locations: Vec<_> = units
                    .iter()
                    .map(|&id| sim.state().units().get(id).unwrap().plot)
                    .collect();
                assert_eq!(locations, vec![plot(13), plot(12)]);
            }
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
fn free_city_recruits_to_observed_district_strength_and_keeps_approach_across_restore() {
    // Seven warriors can be selected at once. MaxNumber is checked
    // against the roster before RecruitmentToStrength, not after each pick.
    for (visible, expected) in [(false, 2), (true, 7)] {
        let (mut sim, (home, target, scout)) = scenario(&[Major, Major, FreeCities], |w| {
            let target = found(w, A, 3);
            found(w, B, 22);
            let home = found(w, C, 9);
            w.set_active_player(C);
            w.player_mut(A).unwrap().highest_melee_strength = 75;
            let mut free = c6_sim::state::entities::FreeCity::default();
            let scout = spawn(w, C, UnitKind::Scout, 9);
            free.roster.push(scout);
            for x in [7, 8, 10, 11, 12, 15, if visible { 5 } else { 14 }] {
                free.roster.push(spawn(w, C, UnitKind::Warrior, x));
            }
            w.edit_city(home, |c| c.identity.independent = Some(Box::new(free)));
            w.record_aggressor(plot(9), A);
            (home, target, scout)
        });
        let mut ai = NpcDriver::new();
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(
            view.visible_city_defenses(target)
                .any(|(p, _, base)| p == plot(3) && base == 65),
            visible
        );
        let cmd = npc_order(&sim, &mut ai);
        sim.execute(C, cmd).unwrap();
        let cmd = npc_order(&sim, &mut ai);
        sim.execute(C, cmd).unwrap();
        let mut restored = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(cmd, npc_order(&sim, &mut restored));
        let Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity { city, units }) = &cmd else {
            panic!("{cmd:?}")
        };
        assert_eq!(*city, home);
        assert_eq!(units.len(), expected);
        assert!(!units.contains(&scout));
        let invalid = Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity {
            city: home,
            units: vec![units[0], scout],
        });
        assert!(sim.execute(C, invalid).is_err());
        sim.execute(C, cmd).unwrap();
        assert!(
            ai.state().seats[C.index()]
                .operations
                .iter()
                .any(|op| matches!(op,FreeCityAssault{at_target,..} if *at_target==visible))
        );
        assert_eq!(npc_order(&sim, &mut ai), npc_order(&sim, &mut restored));
    }
}

#[test]
fn odd_living_major_quorum_assigns_one_point_short_without_completing_or_boosting() {
    let r = stock_rules();
    let t = TechKind::Mining;
    let k = c6_core::CivicKind::CodeOfLaws;
    let dead = PlayerId::new(3);
    let minor = PlayerId::new(4);
    let free = PlayerId::new(5);
    let barb = PlayerId::new(6);
    let (sim, ()) = scenario(
        &[Major, Major, Major, Major, CityState, FreeCities, Barbarian],
        |w| {
            w.set_alive(dead, false);
            w.player_mut(dead).unwrap().techs.insert(t.index());
            w.player_mut(dead).unwrap().civics.insert(k.index());
            for id in [A, B, C, minor] {
                let p = w.player_mut(id).unwrap();
                p.set_current_tech(Some(t));
                p.set_current_civic(Some(k));
            }
            let complete = |w: &mut WorldMut<'_>, id| {
                assert_eq!(credit_science(w, id, 100_000), Some(t));
                assert_eq!(credit_culture(w, id, 100_000), Some(k));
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
            let science = r.tech(t).cost * 100 - 100;
            let culture = r.civic(k).cost * 100 - 100;
            for id in [minor, free] {
                let p = w.state().players().get(id).unwrap();
                assert_eq!(p.tech_progress[t.index()], science);
                assert_eq!(p.civic_progress[k.index()], culture);
                assert_eq!(p.lifetime_culture, i64::from(culture));
                assert!(!p.has_tech(t) && !p.has_civic(k));
                assert!(!p.tech_boosts.contains(t.index()) && !p.civic_boosts.contains(k.index()));
            }
            assert_eq!(credit_science(w, minor, 75), None);
            assert_eq!(credit_culture(w, minor, 75), None);
            complete(w, C);
            let p = w.state().players().get(minor).unwrap();
            assert_eq!(p.tech_progress[t.index()], science);
            assert_eq!(p.civic_progress[k.index()], culture);
            assert_eq!(p.lifetime_culture, i64::from(culture + 75));
            assert_eq!(credit_science(w, minor, 100), Some(t));
            assert_eq!(credit_culture(w, minor, 100), Some(k));
        },
    );
    let p = sim.state().players().get(barb).unwrap();
    assert_eq!(p.tech_progress[t.index()], 0);
    assert_eq!(p.civic_progress[k.index()], 0);
    sim.runtime().verify_matches_rebuild(sim.state()).unwrap();
}

#[test]
fn free_city_retaliates_for_combat_and_pillage_against_the_first_city_only() {
    for pillage in [false, true] {
        let (mut sim, (home, target, attacker)) = scenario(&[Major, Major, FreeCities], |w| {
            let target = found(w, A, 2);
            found(w, A, 7);
            found(w, B, 21);
            let home = found(w, C, 13);
            w.edit_city(home, |c| c.identity.independent = Some(Box::default()));
            w.set_improvement(plot(12), ImprovementKind::Farm);
            let attacker = spawn(
                w,
                A,
                if pillage {
                    UnitKind::Warrior
                } else {
                    UnitKind::Archer
                },
                12,
            );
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
    let (mut sim, home) = scenario(&[CityState, Major, Major, Major], |w| {
        found(w, A, 21);
        let id = found(w, B, 6);
        found(w, B, 16);
        let rival = found(w, C, 10);
        w.edit_city(rival, |c| c.population = 30);
        w.set_met(B, C);
        found(w, PlayerId::new(3), 2);
        w.player_mut(B)
            .unwrap()
            .techs
            .insert(TechKind::Masonry.index());
        w.edit_city(id, |c| c.loyalty = 1);
        id
    });
    sim.execute(A, Command::EndTurn).unwrap();
    let s = sim.state();
    let c = s.cities().get(home).unwrap();
    let f = c.identity.independent.as_ref().unwrap();
    assert_eq!(f.roster.len(), 2);
    assert!(f.walls.contains(&c6_core::BuildingKind::AncientWalls));
    assert_eq!(f.turns_since_unit, 0);
    assert_eq!(f.recruits[0], Some(UnitKind::Warrior));
    assert_eq!(f.recruits[3], Some(UnitKind::Builder));
    for &uid in &f.roster {
        let u = s.units().get(uid).unwrap();
        assert_eq!((u.owner, u.kind), (c.owner, UnitKind::Warrior));
        assert!(s.board().geometry().distance(u.plot, c.plot) <= 3);
        assert_eq!(s.board().district(u.plot), None);
    }
    assert_eq!(s.players().get(c.owner).unwrap().kind, FreeCities);
    sim.runtime().verify_matches_rebuild(s).unwrap();
}

#[test]
fn free_city_fifth_activation_recruits_builder_for_pillaged_plot_and_respects_idle_cap() {
    for (elapsed, idle, expected) in [(3, 2, 2), (4, 2, 3), (4, 6, 6)] {
        let (mut sim, city) = scenario(&[CityState, FreeCities, Major, Major], |w| {
            found(w, A, 2);
            let city = found(w, B, 10);
            found(w, C, 18);
            found(w, PlayerId::new(3), 22);
            let roster = (0..idle)
                .map(|i| spawn(w, B, UnitKind::Warrior, 6 + i))
                .collect();
            let f = c6_sim::state::entities::FreeCity {
                roster,
                turns_since_unit: elapsed,
                recruits: [
                    Some(UnitKind::Warrior),
                    Some(UnitKind::Slinger),
                    None,
                    Some(UnitKind::Builder),
                ],
                ..Default::default()
            };
            w.edit_city(city, |c| c.identity.independent = Some(Box::new(f)));
            w.set_improvement(plot(11), ImprovementKind::Farm);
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
        // RestoreMovement has already run when the controller adds the builder.
        for (index, &id) in f.roster.iter().enumerate() {
            assert_eq!(
                s.units().get(id).unwrap().eligible_to_heal,
                index < idle as usize
            );
        }
        if expected == 3 {
            assert_eq!(
                s.units().get(*f.roster.last().unwrap()).unwrap().kind,
                UnitKind::Builder
            );
            assert_eq!(f.turns_since_unit, 0);
        } else {
            assert_eq!(f.turns_since_unit, elapsed + 1);
        }
        sim.runtime().verify_matches_rebuild(s).unwrap();
    }
}

#[test]
fn minor_settler_fallback_replaces_short_moves_and_consumes_one_gameplay_draw() {
    let r = stock_rules();
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 20);
        w.set_active_player(C);
        for x in 0..24 {
            for y in [2, 4] {
                w.set_terrain(PlotId::new(y * 24 + x), Terrain::Mountain, false);
            }
        }
        for x in [8, 9, 10, 11, 12] {
            w.set_feature(plot(x), c6_rules::Feature::Oasis);
        }
        w.set_terrain(plot(7), Terrain::Mountain, false);
        w.set_terrain(plot(14), Terrain::Mountain, false);
        let seen = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), C, plot(13));
        w.remember_plot(C, plot(13), seen);
        spawn(w, C, UnitKind::Settler, 10)
    });
    let mut ai = NpcDriver::new();
    let mut expected = sim.state().rng().gameplay;
    let decision = ai.decide(&sim);
    assert_eq!(decision.draws(), &[(50, expected.below(50) as u16)]);
    assert_eq!(
        *decision.command(),
        Command::Movement(MovementOrder::MoveTo {
            unit,
            destination: plot(13)
        })
    );
    sim.execute_decision(C, decision).unwrap();
    assert_eq!(sim.state().rng().gameplay, expected);
    assert_eq!(sim.state().units().get(unit).unwrap().plot, plot(12));
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    assert_eq!(npc_order(&sim, &mut restored), Command::EndTurn);
    assert_eq!(npc_order(&sim, &mut ai), Command::EndTurn);
}

#[test]
fn minor_uses_home_instead_of_founding_another_city() {
    let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        found(w, C, 10);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Settler, 14)
    });
    let mut ai = NpcDriver::new();
    for _ in 0..15 {
        let cmd = npc_order(&sim, &mut ai);
        assert!(!matches!(cmd, Command::Unit(UnitOrder::FoundCity { .. })));
        if let Command::Movement(MovementOrder::MoveTo {
            unit: id,
            destination,
        }) = cmd
        {
            assert_eq!((id, destination), (unit, plot(10)));
            sim.execute(C, cmd).unwrap();
            return;
        }
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
    }
    panic!("no homeland move");
}

#[test]
fn city_spacing_uses_landmass_and_rehomes_a_center_from_friendly_territory() {
    let r = stock_rules();
    for island in [false, true] {
        let (sim, unit) = scenario(&[Major, Major], |w| {
            found(w, A, 4);
            w.set_continent(plot(7), if island { 0 } else { 1 });
            if island {
                for y in 0..8 {
                    w.set_terrain(PlotId::new(y * 24 + 6), Terrain::Coast, false);
                }
            }
            spawn(w, A, UnitKind::Settler, 7)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        assert_eq!(v.can_found_city(unit), island);
        assert_eq!(v.observed_found_site(plot(7)), island);
    }
    let (mut sim, (old, id)) = scenario(&[Major, Major], |w| {
        let old = found(w, A, 4);
        w.claim_plot_for_city(old, plot(8));
        (old, spawn(w, A, UnitKind::Settler, 8))
    });
    assert_eq!(
        lifecycle::can_found_city(r, sim.state(), A, id),
        Ok(plot(8))
    );
    sim.execute(
        A,
        Command::Unit(UnitOrder::FoundCity {
            settler: id,
            name: "Second".into(),
        }),
    )
    .unwrap();
    let (new, city) = sim.state().city_at_plot(plot(8)).unwrap();
    assert_ne!(old, new);
    assert!(city.territory.contains(&plot(8)));
    assert!(
        !sim.state()
            .cities()
            .get(old)
            .unwrap()
            .territory
            .contains(&plot(8))
    );
}

#[test]
fn trapped_minor_consumes_the_zero_weight_draw_only_once() {
    let (sim, ()) = scenario(&[Major, Major, CityState], |w| {
        w.set_active_player(C);
        for n in w.state().board().geometry().neighbors_raw(plot(10)) {
            w.set_terrain(n, Terrain::Mountain, false);
        }
        w.set_feature(plot(10), c6_rules::Feature::Oasis);
        spawn(w, C, UnitKind::Settler, 10);
    });
    let mut ai = NpcDriver::new();
    let decision = ai.decide(&sim);
    assert_eq!(*decision.command(), Command::EndTurn);
    assert_eq!(decision.draws(), &[(0, 0)]);
    let cached = ai.decide(&sim);
    assert_eq!(*cached.command(), Command::EndTurn);
    assert!(cached.draws().is_empty());
}

#[test]
fn opening_priorities_issue_one_hold_per_starting_guard_and_finish_within_budget() {
    use c6_rules::Difficulty::{Deity, Prince};
    for difficulty in [Prince, Deity] {
        let (mut sim, (settler, guards)) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 2);
            found(w, B, 21);
            w.set_active_player(C);
            w.player_mut(C)
                .unwrap()
                .set_computer_difficulty(Some(difficulty));
            let settler = spawn(w, C, UnitKind::Settler, 10);
            let guards = w
                .state()
                .board()
                .geometry()
                .neighbors_raw(plot(10))
                .into_iter()
                .take(difficulty.ancient_minor().0 as usize)
                .map(|p| {
                    let id = spawn(w, C, UnitKind::Warrior, 10);
                    w.move_unit(id, p);
                    id
                })
                .collect::<Vec<_>>();
            (settler, guards)
        });
        let mut ai = NpcDriver::new();

        let mut ended = false;
        for index in 0..128 {
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            let decision = ai.decide_from_view(&v);
            let cmd = decision.command().clone();
            if index == 0 {
                assert!(
                    matches!(cmd,Command::Unit(UnitOrder::FoundCity{settler:id,..}) if id==settler)
                );
            } else if index <= guards.len() {
                assert_eq!(
                    cmd,
                    Command::Movement(MovementOrder::SkipUnit {
                        unit: guards[index - 1]
                    })
                );
            } else if cmd == Command::EndTurn {
                ended = true;
                break;
            } else {
                assert!(
                    !matches!(cmd, Command::Movement(_) | Command::Unit(_)),
                    "{cmd:?}"
                );
            }
            if index <= guards.len() {
                assert!(decision.draws().is_empty());
            }
            sim.execute_decision(C, decision).unwrap();
        }
        assert!(ended);
    }
}

#[test]
fn opening_promotes_recon_before_holds_and_defers_city_work_until_next_activation() {
    let (mut sim, (scout, builder)) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Settler, 10);
        w.set_resource(plot(11), c6_core::ResourceKind::Silk);
        w.player_mut(C)
            .unwrap()
            .techs
            .insert(TechKind::Irrigation.index());
        let guard = spawn(w, C, UnitKind::Warrior, 10);
        w.edit_unit(guard, |u| u.standing_order = StandingOrder::Skip);
        let builder = spawn(w, C, UnitKind::Builder, 11);
        let scout = spawn(w, C, UnitKind::Scout, 9);
        w.edit_unit(scout, |u| u.xp = 15);
        (scout, builder)
    });
    let mut ai = NpcDriver::new();
    for index in 0..128 {
        let decision = ai.decide_from_view(&PlayerView::from_simulator(&sim, C).unwrap());
        let cmd = decision.command().clone();
        match index {
            0 => assert!(matches!(cmd, Command::Unit(UnitOrder::FoundCity { .. }))),
            1 => assert!(
                matches!(cmd,Command::Unit(UnitOrder::PromoteUnit{unit,..}) if unit==scout),
                "{cmd:?}"
            ),
            2 => assert_eq!(
                cmd,
                Command::Movement(MovementOrder::SkipUnit { unit: builder })
            ),
            _ if cmd == Command::EndTurn => break,
            _ => assert!(
                !matches!(cmd, Command::Movement(_) | Command::Unit(_)),
                "{cmd:?}"
            ),
        }
        sim.execute_decision(C, decision).unwrap();
    }
    let mut next = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = next.world_mut(&mut context);
    w.set_turn(sim.state().turn() + 1);
    w.edit_unit(builder, |u| u.standing_order = StandingOrder::None);
    let mut sim = Simulator::from_snapshot(next);
    for _ in 0..128 {
        let decision = ai.decide_from_view(&PlayerView::from_simulator(&sim, C).unwrap());
        let cmd = decision.command().clone();
        assert_ne!(cmd, Command::EndTurn);
        let built =
            matches!(cmd,Command::Unit(UnitOrder::ImproveTile{builder:id,..}) if id==builder);
        sim.execute_decision(C, decision).unwrap();
        if built {
            return;
        }
    }
    panic!("worker did not improve the luxury");
}

#[test]
fn competing_free_cities_share_available_fighters_and_end_a_transferred_objective() {
    use c6_sim::state::entities::FreeCity;
    let (mut sim, (a, first, second, units)) = scenario(&[Major, Major, FreeCities], |w| {
        let a = found(w, A, 1);
        found(w, B, 22);
        let first = found(w, C, 8);
        let second = found(w, C, 16);
        let units = [8, 9, 15, 16].map(|x| spawn(w, C, UnitKind::Warrior, x));
        w.set_active_player(C);
        for (city, roster) in [(first, vec![units[0]]), (second, units[1..].to_vec())] {
            w.edit_city(city, |c| {
                c.identity.independent = Some(Box::new(FreeCity {
                    roster,
                    ..Default::default()
                }))
            });
        }
        w.record_aggressor(plot(8), A);
        w.record_aggressor(plot(16), B);
        (a, first, second, units)
    });
    let mut ai = NpcDriver::new();
    loop {
        let cmd = npc_order(&sim, &mut ai);
        if let Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity {
            city,
            units: ref team,
        }) = cmd
        {
            assert_eq!(city, first);
            assert_eq!(team, &units[..2]);
            sim.execute(C, cmd).unwrap();
            break;
        }
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
    }
    let duplicate = Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity {
        city: second,
        units: vec![units[1], units[2]],
    });
    assert!(sim.execute(C, duplicate).is_err());
    let mut copy = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.transfer_city(a, B);
    w.transfer_city(a, A);
    w.remove_unit(units[0]);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    let mut second_started = false;
    for _ in 0..64 {
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(cmd, npc_order(&sim, &mut copy));
        assert_eq!(ai.state(), copy.state());
        assert!(
            !ai.state().seats[C.index()]
                .operations
                .iter()
                .any(|op| matches!(op,FreeCityAssault{home_city,..} if *home_city==first))
        );
        if let Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity {
            city,
            units: ref team,
        }) = cmd
        {
            assert_eq!(city, second);
            assert_eq!(team, &units[2..]);
            second_started = true;
        }
        if cmd == Command::EndTurn {
            break;
        }
        sim.execute(C, cmd).unwrap();
    }
    assert!(second_started);
}
