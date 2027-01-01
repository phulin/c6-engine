use super::*;
use c6_core::{DistrictKind, ImprovementKind, TechKind, UnitKind};

fn replay(sim: &Simulator, ai: &mut NpcDriver) -> Command {
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let copy = Simulator::from_snapshot(sim.snapshot());
    let cmd = npc_order(sim, ai);
    assert_eq!(cmd, npc_order(&copy, &mut restored));
    cmd
}

fn ship(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}

#[test]
fn field_privateer_moves_offshore_and_rechecks_the_visible_defender_before_raiding() {
    let (mut sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 4);
        found(w, B, 21);
        w.claim_plot_for_city(city, plot(9));
        w.set_improvement(plot(9), ImprovementKind::Mine);
        for x in 10..=19 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        w.set_active_player(C);
        spawn(w, C, ship("privateer"), 11)
    });
    let mut ai = NpcDriver::new();
    let cmd = replay(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(10) })
    );
    sim.execute(C, cmd).unwrap();
    // A forced relocation can leave the same target legal from another
    // origin. The raid request still targets the original improvement.
    let mut displaced = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = displaced.world_mut(&mut context);
    w.set_terrain(plot(8), Terrain::Coast, false);
    w.move_unit(unit, plot(8));
    let displaced = Simulator::from_snapshot(displaced);
    assert!(
        PlayerView::from_simulator(&displaced, C)
            .unwrap()
            .iter_coastal_raid_targets(unit)
            .any(|p| p == plot(9))
    );
    let mut other = NpcDriver::from_state(ai.state().clone());
    assert_eq!(
        replay(&displaced, &mut other),
        Command::Combat(CombatOrder::CoastalRaid {
            unit,
            plot: plot(9)
        })
    );
    let mut defended = sim.snapshot();
    spawn(
        &mut defended.world_mut(&mut c6_sim::SimRuntime::setup()),
        A,
        UnitKind::Warrior,
        9,
    );
    let defended = Simulator::from_snapshot(defended);
    let mut other = NpcDriver::from_state(ai.state().clone());
    let invalidated = replay(&defended, &mut other);
    assert!(!matches!(
        invalidated,
        Command::Combat(CombatOrder::CoastalRaid { .. })
    ));
    let cmd = replay(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::CoastalRaid {
            unit,
            plot: plot(9)
        })
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().board().is_improvement_pillaged(plot(9)));
    let ship = sim.state().units().get(unit).unwrap();
    assert_eq!(ship.plot, plot(10));
    assert!(ship.movement.is_zero());
}

#[test]
fn wounded_corsair_uses_free_raid_then_shelters_outside_the_archers_range() {
    let (mut sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 3);
        found(w, B, 21);
        w.claim_plot_for_city(city, plot(9));
        w.set_improvement(plot(9), ImprovementKind::Mine);
        for x in 10..=19 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        spawn(w, A, UnitKind::Archer, 8);
        w.set_active_player(C);
        let unit = spawn(w, C, ship("ottoman_barbary_corsair"), 10);
        w.set_unit_hp(unit, 40);
        unit
    });
    let mut ai = NpcDriver::new();
    let cmd = replay(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::CoastalRaid {
            unit,
            plot: plot(9)
        })
    );
    sim.execute(C, cmd).unwrap();
    assert!(!sim.state().units().get(unit).unwrap().movement.is_zero());
    let cmd = replay(&sim, &mut ai);
    assert!(
        matches!(&cmd,Command::Movement(MovementOrder::MoveUnit{unit:id,..}|MovementOrder::MoveVia{unit:id,..}) if *id==unit),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.distance(v.own_unit(unit).unwrap().plot, plot(8)) > 2);
}

#[test]
fn district_precedes_earlier_mine_and_arrival_rechecks_pillage() {
    let (mut sim, (unit, district)) = scenario(BARBS, |w| {
        let city = found(w, A, 4);
        found(w, B, 21);
        for x in [9, 11] {
            w.claim_plot_for_city(city, plot(x));
        }
        w.set_improvement(plot(9), ImprovementKind::Mine);
        let center = *w
            .state()
            .districts()
            .get(w.state().board().district(plot(4)).unwrap())
            .unwrap();
        let district = w.insert_district(District {
            city,
            plot: plot(11),
            kind: DistrictKind::Campus,
            hp: 0,
            max_hp: 0,
            ..center
        });
        w.set_active_player(C);
        (spawn(w, C, UnitKind::Horseman, 10), district)
    });
    let mut ai = NpcDriver::new();
    let cmd = replay(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = replay(&sim, &mut ai);
    assert_eq!(cmd, Command::Combat(CombatOrder::Pillage { unit }));
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().districts().get(district).unwrap().pillaged);
    assert!(!sim.state().board().is_improvement_pillaged(plot(9)));
}

#[test]
fn field_pillager_requires_a_live_enemy_owner_on_a_revealed_mine() {
    let (sim, (city, unit)) = scenario(BARBS, |w| {
        let city = found(w, A, 4);
        found(w, B, 21);
        w.set_improvement(plot(9), ImprovementKind::Mine);
        w.set_active_player(C);
        (city, spawn(w, C, UnitKind::Horseman, 10))
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    state
        .world_mut(&mut context)
        .set_plot_visible(C, plot(9), false);
    let neutral = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&neutral, C).unwrap();
    let memory = v.remembered_plot(plot(9)).unwrap();
    assert!(memory.owner().is_none());
    assert!(!v.npc_improvement_target(plot(9)));

    let mut state = neutral.snapshot();
    let mut w = state.world_mut(&mut context);
    w.claim_plot_for_city(city, plot(9));
    w.remember_plot(C, plot(9), memory);
    let enemy = Simulator::from_snapshot(state);
    let v = PlayerView::from_simulator(&enemy, C).unwrap();
    assert!(!v.is_visible(plot(9)));
    assert!(v.remembered_plot(plot(9)).unwrap().owner().is_none());
    assert!(v.npc_improvement_target(plot(9)));
    assert_eq!(
        replay(&enemy, &mut NpcDriver::new()),
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
    );
}

#[test]
fn field_pillager_checks_live_damage_on_a_revealed_mine_in_fog() {
    let (sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 4);
        found(w, B, 21);
        w.claim_plot_for_city(city, plot(9));
        w.set_improvement(plot(9), ImprovementKind::Mine);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Horseman, 10)
    });
    for destroyed in [false, true] {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_plot_visible(C, plot(9), false);
        if destroyed {
            w.set_improvement_pillaged(plot(9), true);
        }
        let mut hidden = Simulator::from_snapshot(s);
        let mut ai = NpcDriver::new();
        let view = PlayerView::from_simulator(&hidden, C).unwrap();
        assert_eq!(view.npc_improvement_target(plot(9)), !destroyed);
        let cmd = replay(&hidden, &mut ai);
        if destroyed {
            assert_ne!(
                cmd,
                Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
            );
            continue;
        }
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
        );
        hidden.execute(C, cmd).unwrap();
        let cmd = replay(&hidden, &mut ai);
        assert_eq!(
            matches!(cmd, Command::Combat(CombatOrder::Pillage { .. })),
            !destroyed,
            "{cmd:?}"
        );
    }
}

#[test]
fn ranged_capture_preserves_attacks_and_only_melee_finishes_its_tactical_turn() {
    for (kind, spotter) in [
        (UnitKind::Archer, true),
        (UnitKind::Archer, false),
        (UnitKind::Warrior, true),
    ] {
        let (mut sim, (unit, target)) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            // The entry exposes tile 7. Only an opening sighting gives
            // the archer an activation forecast from the captured tile.
            if spotter {
                let watcher = spawn(w, C, UnitKind::Builder, 6);
                w.set_unit_movement(watcher, MovementPoints::ZERO);
            }
            let target = spawn(w, A, UnitKind::Builder, 9);
            let enemy = spawn(w, A, UnitKind::Warrior, 7);
            w.set_unit_hp(enemy, 1);
            w.set_active_player(C);
            (spawn(w, C, kind, 10), target)
        });
        let mut ai = NpcDriver::new();
        let cmd = replay(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(target).is_none());
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!(u.attacks_remaining, 1);
        assert!(!u.movement.is_zero());
        if kind == UnitKind::Warrior {
            let finish = replay(&sim, &mut ai);
            assert_eq!(
                finish,
                Command::Movement(MovementOrder::FinishMoves { unit })
            );
            sim.execute(C, finish).unwrap();
            assert!(sim.state().units().get(unit).unwrap().movement.is_zero());
        }
        // The formation survives the failure to find an outpost.
        let event = sim.state().barbarian_captures()[0];
        let escort = replay(&sim, &mut ai);
        assert_eq!(
            escort,
            Command::Movement(MovementOrder::Escort {
                guard: unit,
                charge: event.civilian
            })
        );
        sim.execute(C, escort).unwrap();
        let end = replay(&sim, &mut ai);
        assert_eq!(
            end,
            Command::Raid(c6_sim::RaidOrder::EndEscort {
                captor: unit,
                civilian: event.civilian,
            })
        );
        sim.execute(C, end).unwrap();
        assert!(sim.state().barbarian_captures().is_empty());
        assert!(sim.state().units().get(unit).unwrap().escort.is_some());
        let cmd = replay(&sim, &mut ai);
        assert_eq!(
            matches!(cmd,Command::Combat(CombatOrder::Attack{attacker,mode:AttackMode::Ranged,..}) if attacker==unit),
            kind == UnitKind::Archer && spotter,
            "{cmd:?}"
        );
    }
}

#[test]
fn unified_capture_keeps_civilian_then_loot_then_support_priority() {
    for (civilian, loot, destination) in [(true, true, 11), (false, true, 11), (false, false, 9)] {
        let (mut sim, unit) = scenario(BARBS, |w| {
            let city = found(w, A, 2);
            found(w, B, 21);
            spawn(w, A, UnitKind::BatteringRam, 9);
            if civilian {
                spawn(w, A, UnitKind::Builder, 11);
            }
            if loot {
                w.claim_plot_for_city(city, plot(11));
                w.set_improvement(plot(11), ImprovementKind::Mine);
            }
            w.set_active_player(C);
            spawn(w, C, UnitKind::Warrior, 10)
        });
        let cmd = replay(&sim, &mut NpcDriver::new());
        let expected = Command::Movement(if !civilian && !loot {
            MovementOrder::AttackMove {
                unit,
                destination: plot(destination),
            }
        } else {
            MovementOrder::MoveUnit {
                unit,
                to: plot(destination),
            }
        });
        assert_eq!(
            bincode::serialize(&cmd).unwrap(),
            bincode::serialize(&expected).unwrap(),
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn coastal_radius_includes_target_one_beyond_last_second_turn_stop() {
    let (mut sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 2);
        found(w, B, 21);
        w.claim_plot_for_city(city, plot(9));
        w.set_improvement(plot(9), ImprovementKind::Mine);
        for x in 10..=19 {
            w.set_terrain(plot(x), Terrain::Coast, false);
        }
        for x in [9, 12, 15] {
            spawn(w, C, UnitKind::Builder, x + 24);
        }
        w.set_active_player(C);
        spawn(w, C, ship("privateer"), 18)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    let stop = q
        .reach(unit, 2)
        .iter()
        .find(|a| a.can_stop && v.distance(a.plot, plot(9)) == 1)
        .unwrap()
        .plot;
    assert_eq!(stop, plot(10));
    let path = q.take_path_to(unit, stop).unwrap();
    let expected = Command::Movement(MovementOrder::MoveVia {
        unit,
        via: path.iter().take(3).map(|a| a.plot).collect(),
        destination: plot(14),
    });
    let cmd = replay(&sim, &mut NpcDriver::new());
    assert_eq!(cmd, expected);
    sim.execute(C, cmd).unwrap();
}

#[test]
fn equal_loot_uses_unit_order_and_a_fresh_pool_can_enter_an_expensive_last_hex() {
    let (mut sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 2);
        found(w, B, 21);
        w.claim_plot_for_city(city, plot(9));
        w.set_terrain(plot(9), Terrain::Grassland, true);
        w.set_improvement(plot(9), ImprovementKind::Mine);
        let unit = spawn(w, C, UnitKind::Warrior, 10);
        w.set_unit_movement(unit, MovementPoints::ONE);
        w.set_unit_movement_start(unit, MovementPoints::ONE);
        spawn(w, C, UnitKind::Warrior, 8);
        w.set_active_player(C);
        unit
    });
    let cmd = replay(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn movement_bound_tracks_discovery_pillage_observer_and_rollback() {
    let (mut sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 6);
        found(w, B, 21);
        w.claim_plot_for_city(city, plot(8));
        w.set_improvement(plot(8), ImprovementKind::Mine);
        w.set_active_player(C);
        let unit = spawn(w, C, UnitKind::Horseman, 13);
        w.set_unit_movement(unit, MovementPoints::from_whole(10));
        w.set_unit_movement_start(unit, w.unit(unit).movement);
        unit
    });
    let mut scratch = Default::default();
    let mut check = |sim: &Simulator, actor| {
        let v = PlayerView::from_simulator(sim, actor).unwrap();
        let mut q = v.spatial_queries(std::mem::take(&mut scratch));
        if actor == C {
            let mut cold = v.spatial_queries(Default::default());
            assert_eq!(q.step_bound(unit, 1), cold.step_bound(unit, 1));
        }
        scratch = q.into_scratch(None);
        v.remembered_plot(plot(8))
            .is_some_and(|m| m.improvement.is_some() && !m.improvement_pillaged)
    };
    assert!(check(&sim, A));
    assert!(!check(&sim, C));
    for x in (8..13).rev() {
        sim.execute(
            C,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) }),
        )
        .unwrap();
        check(&sim, C);
    }
    assert!(check(&sim, C));
    let prior = sim.snapshot();
    sim.execute(C, Command::Combat(CombatOrder::Pillage { unit }))
        .unwrap();
    assert!(!check(&sim, C));
    assert!(check(&Simulator::from_snapshot(prior), C));
}

#[test]
fn barbarian_campus_discovery_requeues_before_the_next_raid_without_refreshing_units() {
    let (mut sim, units) = scenario(BARBS, |w| {
        found(w, B, 21);
        w.set_active_player(C);
        {
            w.grant_tech(C, TechKind::AnimalHusbandry);
            w.grant_tech(C, TechKind::Mining);
            w.set_current_tech(C, Some(TechKind::Pottery));
        }
        [4, 13].map(|x| {
            let city = found(w, A, x);
            let center = w.state().board().district(plot(x)).unwrap();
            let template = *w.state().districts().get(center).unwrap();
            w.claim_plot_for_city(city, plot(x + 1));
            w.insert_district(District {
                city,
                plot: plot(x + 1),
                kind: DistrictKind::Campus,
                hp: 0,
                max_hp: 0,
                ..template
            });
            spawn(w, C, UnitKind::Warrior, x + 1)
        })
    });
    let pillage = |unit| Command::Combat(CombatOrder::Pillage { unit });
    sim.execute(C, pillage(units[0])).unwrap();
    let p = sim.state().players().get(C).unwrap();
    assert!(p.has_tech(TechKind::Pottery));
    assert_eq!(p.science_overflow, 400);
    assert!(p.current_tech.is_none());
    assert_eq!(p.research_reports.len(), 1);
    let snapshot = bincode::serialize(sim.state()).unwrap();
    let mut restored = Simulator::from_snapshot(bincode::deserialize(&snapshot).unwrap());
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let legal = view.iter_available_techs().collect::<Vec<_>>();
    let mut driver = NpcDriver::new();
    let decision = driver.decide_from_view(&view);
    assert_eq!(decision.draw_count(), 1);
    sim.validate_decision(C, &decision).unwrap();
    assert_eq!(snapshot, bincode::serialize(sim.state()).unwrap());
    assert!(
        restored
            .execute(
                C,
                Command::Progression(ProgressionOrder::ChooseTech {
                    tech: TechKind::Pottery
                })
            )
            .is_err()
    );
    let replay =
        NpcDriver::new().decide_from_view(&PlayerView::from_simulator(&restored, C).unwrap());
    assert_eq!(decision, replay);
    assert_eq!(decision.command(), replay.command());
    let before = sim.state().rng().gameplay.call_count();
    sim.execute_decision(C, decision).unwrap();
    restored.execute_decision(C, replay).unwrap();
    assert_eq!(
        bincode::serialize(sim.state()).unwrap(),
        bincode::serialize(restored.state()).unwrap()
    );
    assert_eq!(sim.state().rng().gameplay.call_count(), before + 1);
    assert!(
        sim.state()
            .units()
            .get(units[0])
            .unwrap()
            .movement
            .is_zero()
    );
    let p = sim.state().players().get(C).unwrap();
    assert!(p.research_reports.is_empty());
    let next = p.current_tech.unwrap();
    assert!(legal.contains(&next));
    sim.execute(C, pillage(units[1])).unwrap();
    let p = sim.state().players().get(C).unwrap();
    assert_eq!(p.tech_progress[next.index()], 3100);
    assert_eq!(p.science_overflow, 400);
    assert!(p.research_reports.is_empty());
}
