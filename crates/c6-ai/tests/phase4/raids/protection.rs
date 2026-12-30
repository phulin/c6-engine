use super::*;
use c6_core::{DistrictKind, ImprovementKind, UnitKind};
use c6_sim::state::{District, Expedition, ExpeditionProgress};

fn operation(w: &mut WorldMut<'_>, unit: UnitId, city: CityId, assault: bool) -> TribeId {
    let (id, _) = camp(w, 14, 15);
    w.edit_unit(unit, |u| u.tribe = Some(id));
    w.edit_tribe(id, |t| {
        t.expedition = Some(Expedition {
            members: vec![unit],
            assault,
            target: ScoutReport {
                city,
                owner: A,
                plot: plot(3),
                difficulty: Difficulty::Prince,
            },
            progress: if assault {
                ExpeditionProgress::Recruited
            } else {
                ExpeditionProgress::AtTarget { since: 1 }
            },
        })
    });
    id
}
fn ship(assault: bool, hp: i16) -> (Simulator, (TribeId, UnitId)) {
    scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        w.edit_player_facts(C, |facts| {
            facts.techs.insert(c6_core::TechKind::Sailing.index())
        });
        w.set_terrain(plot(7), Terrain::Coast, false);
        let u = spawn(w, C, UnitKind::Galley, 7);
        w.edit_unit(u, |u| u.hp = hp);
        let id = operation(w, u, city, assault);
        w.edit_tribe(id, |t| t.name.kind = TribeKind::Naval);
        camp(w, 18, 17);
        (id, u)
    })
}
#[test]
fn damaged_ship_leaves_operation_at_the_damage_threshold_but_keeps_its_tribe() {
    for (assault, hp) in [(false, 67), (true, 34)] {
        let (healthy, (tribe, unit)) = ship(assault, hp + 1);
        let cmd = Command::Raid(RaidOrder::ReleaseRaider { tribe, unit });
        assert!(healthy.validate(C, &cmd).is_err());
        let (mut sim, _) = ship(assault, hp);
        let foreign = Command::Raid(RaidOrder::ReleaseRaider {
            tribe: TribeId::new(1),
            unit,
        });
        assert!(sim.validate(C, &foreign).is_err());
        assert!(sim.validate(A, &cmd).is_err());
        let mut ai = NpcDriver::new();
        assert_eq!(choose(&sim, &mut ai), cmd);
        sim.execute(C, cmd.clone()).unwrap();
        assert!(sim.state().tribes()[tribe.index()].expedition.is_none());
        assert_eq!(sim.state().units().get(unit).unwrap().tribe, Some(tribe));
        assert!(sim.validate(C, &cmd).is_err());
        let mut restored = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
        assert_eq!(
            choose(&sim, &mut ai),
            choose(&resume(sim.snapshot()), &mut restored)
        );
    }
}

#[test]
fn returning_approaching_exhausted_and_unassigned_ships_cannot_be_released() {
    let (sim, (tribe, unit)) = ship(false, 20);
    let cmd = Command::Raid(RaidOrder::ReleaseRaider { tribe, unit });
    for variant in 0..4 {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        match variant {
            0 => w.edit_tribe(tribe, |t| t.raid_score = 10),
            1 => w.edit_tribe(tribe, |t| {
                t.expedition.as_mut().unwrap().progress = ExpeditionProgress::Recruited
            }),
            2 => w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO),
            _ => w.edit_tribe(tribe, |t| t.expedition = None),
        }
        let sim = resume(s);
        assert!(sim.validate(C, &cmd).is_err());
        assert!(
            !PlayerView::from_simulator(&sim, C)
                .unwrap()
                .can_release_raider(tribe, unit)
        );
    }
}

#[test]
fn protection_can_plunder_a_different_city_during_assembly_but_never_releases_land_units() {
    for hp in [34, 35] {
        let (mut sim, (tribe, unit)) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 9);
            w.set_improvement(plot(10), ImprovementKind::Farm);
            let unit = spawn(w, C, UnitKind::Warrior, 10);
            w.edit_unit(unit, |u| u.hp = hp);
            (operation(w, unit, city, true), unit)
        });
        assert!(
            sim.validate(C, &Command::Raid(RaidOrder::ReleaseRaider { tribe, unit }))
                .is_err()
        );
        let cmd = choose(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd == Command::Combat(CombatOrder::Pillage { unit }),
            hp == 34,
            "{cmd:?}"
        );
        if hp == 34 {
            sim.execute(C, cmd).unwrap();
            assert!(sim.state().board().is_improvement_pillaged(plot(10)));
        }
    }
}

#[test]
fn pillage_operations_only_target_active_specialty_districts() {
    for kind in [DistrictKind::Campus, DistrictKind::Aqueduct] {
        let (sim, unit) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 22);
            let center = *w
                .state()
                .districts()
                .get(w.state().board().district(plot(3)).unwrap())
                .unwrap();
            w.insert_district(District {
                city,
                plot: plot(4),
                kind,
                hp: 0,
                max_hp: 0,
                ..center
            });
            let unit = spawn(w, C, UnitKind::Warrior, 4);
            operation(w, unit, city, false);
            unit
        });
        assert!(
            PlayerView::from_simulator(&sim, C)
                .unwrap()
                .can_pillage(unit)
        );
        let cmd = choose(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd == Command::Combat(CombatOrder::Pillage { unit }),
            kind == DistrictKind::Campus,
            "{cmd:?}"
        );
    }
}

#[test]
fn coastal_raider_moves_off_the_target_then_rechecks_the_original_plot_after_restore() {
    let r = stock_rules();
    let ship = r.units.iter().find(|u| u.key == "privateer").unwrap().kind;
    let (mut sim, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        w.set_terrain(plot(4), Terrain::Coast, false);
        w.set_terrain(plot(5), Terrain::Coast, false);
        w.set_improvement(plot(4), ImprovementKind::FishingBoats);
        // Even with a second objective at the arrival tile the processed
        // ship must not be assigned another pillage after its raid fails.
        w.claim_plot_for_city(city, plot(5));
        w.set_improvement(plot(5), ImprovementKind::FishingBoats);
        let unit = spawn(w, C, ship, 4);
        operation(w, unit, city, false);
        unit
    });
    let mut driver = NpcDriver::new();
    let cmd = choose(&sim, &mut driver);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(5) })
    );
    sim.execute(C, cmd).unwrap();
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
    );
    let next = choose(&sim, &mut driver);
    assert_eq!(next, choose(&resume(sim.snapshot()), &mut restored));
    assert!(!matches!(
        next,
        Command::Combat(CombatOrder::CoastalRaid { .. } | CombatOrder::Pillage { .. })
    ));
    assert!(!sim.state().board().is_improvement_pillaged(plot(4)));
}

fn exposed(hp: i16, support: bool, battery: bool) -> (Simulator, (UnitId, Option<UnitId>)) {
    scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        let south = found(w, B, 9);
        w.set_improvement(plot(10), ImprovementKind::Farm);
        if battery {
            w.edit_city(south, |c| {
                c.outer_hp = 100;
                c.outer_max_hp = 100;
                c.strikes_remaining = 0;
            });
            w.edit_player(B, |player| player.highest_ranged_strength = 20);
        }
        let unit = spawn(w, C, UnitKind::Warrior, 10);
        w.edit_unit(unit, |u| u.hp = hp);
        operation(w, unit, city, true);
        spawn(w, A, UnitKind::Warrior, 11);
        let ally = support.then(|| spawn(w, C, UnitKind::Builder, 10 + 24));
        (unit, ally)
    })
}

#[test]
fn forecast_must_exceed_remaining_health_before_it_preempts_plunder() {
    for hp in [29, 30] {
        let (mut sim, (unit, _)) = exposed(hp, false, false);
        let mut ai = NpcDriver::new();
        let cmd = choose(&sim, &mut ai);
        if hp == 30 {
            assert_eq!(cmd, Command::Combat(CombatOrder::Pillage { unit }));
            continue;
        }
        assert!(
            matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit:id,..}|MovementOrder::MoveVia{unit:id,..}) if id==unit),
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
        assert!(!sim.state().board().is_improvement_pillaged(plot(10)));
        let mut restored = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
        let next = choose(&sim, &mut ai);
        assert_eq!(next, choose(&resume(sim.snapshot()), &mut restored));
        assert_eq!(ai.state(), restored.state());
        if !sim.state().units().get(unit).unwrap().movement.is_zero() {
            assert_eq!(next, Command::Movement(MovementOrder::FinishMoves { unit }));
        }
    }
}

#[test]
fn support_is_measured_when_battle_lines_are_drawn_and_survives_restore() {
    let (sim, (unit, ally)) = exposed(29, true, false);
    let mut ai = NpcDriver::new();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.own_layer_support(unit));
    assert_eq!(
        choose(&sim, &mut ai),
        Command::Combat(CombatOrder::Pillage { unit })
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.move_unit(ally.unwrap(), plot(10 + 48));
    w.edit_unit(ally.unwrap(), |u| u.has_moved = true);
    let sim = resume(s);
    assert!(
        !PlayerView::from_simulator(&sim, C)
            .unwrap()
            .own_layer_support(unit)
    );
    let mut saved = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    // The retreat list was set when the ally was still next to the unit.
    let cmd = choose(&sim, &mut ai);
    assert_eq!(cmd, Command::Combat(CombatOrder::Pillage { unit }));
    assert_eq!(cmd, choose(&resume(sim.snapshot()), &mut saved));
    let mut next = sim.snapshot();
    next.world_mut(&mut context)
        .set_turn(sim.state().turn() + 1);
    let cmd = choose(&resume(next), &mut saved);
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit:id,..}|MovementOrder::MoveVia{unit:id,..}) if id==unit),
        "{cmd:?}"
    );
}

#[test]
fn battery_still_counts_next_attack_despite_support_and_spent_shot() {
    for (support, hp, retreat) in [(true, 29, true), (true, 30, false), (false, 30, true)] {
        let (sim, (unit, _)) = exposed(hp, support, true);
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(v.threatening_batteries(unit).collect::<Vec<_>>(), [20]);
        let cmd = choose(&sim, &mut NpcDriver::new());
        assert_eq!(
            matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit:id,..}|MovementOrder::MoveVia{unit:id,..}) if id==unit),
            retreat,
            "{cmd:?}"
        );
    }
}

#[test]
fn pillaging_raid_takes_its_assigned_target_before_operation_defense() {
    let (sim, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 21);
        w.set_improvement(plot(4), ImprovementKind::Farm);
        let unit = spawn(w, C, UnitKind::Warrior, 4);
        w.edit_unit(unit, |u| u.hp = 10);
        operation(w, unit, city, false);
        spawn(w, A, UnitKind::Warrior, 5);
        unit
    });
    assert_eq!(
        choose(&sim, &mut NpcDriver::new()),
        Command::Combat(CombatOrder::Pillage { unit })
    );
}

#[test]
fn saved_retreat_only_finishes_for_the_same_expedition_and_phase() {
    let (mut sim, (unit, _)) = exposed(29, false, false);
    let mut driver = NpcDriver::new();
    let cmd = choose(&sim, &mut driver);
    assert!(
        matches!(&cmd, Command::Movement(MovementOrder::MoveUnit {unit: id, ..} | MovementOrder::MoveVia {unit: id, ..}) if *id == unit)
    );
    sim.execute(C, cmd).unwrap();
    let tribe = sim.state().units().get(unit).unwrap().tribe.unwrap();
    let saved = bincode::serialize(driver.state()).unwrap();
    for phase in [
        Some(ExpeditionProgress::Recruited),
        Some(ExpeditionProgress::Assembled),
        None,
    ] {
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.edit_unit(unit, |u| u.movement = MovementPoints::ONE);
        w.edit_tribe(tribe, |t| {
            if let Some(p) = phase {
                t.expedition.as_mut().unwrap().progress = p;
            } else {
                t.expedition = None;
            }
        });
        let sim = resume(state);
        let mut restored = NpcDriver::from_state(bincode::deserialize(&saved).unwrap());
        let cmd = choose(&sim, &mut restored);
        assert_eq!(
            cmd == Command::Movement(MovementOrder::FinishMoves { unit }),
            phase == Some(ExpeditionProgress::Recruited),
            "{phase:?} {cmd:?}"
        );
    }
}

#[test]
fn lethal_contact_later_in_the_team_preempts_an_earlier_healing_pillage() {
    let (sim, (exposed, _)) = exposed(29, false, false);
    let mut state = sim.snapshot();
    let tribe = state.units().get(exposed).unwrap().tribe.unwrap();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_improvement(plot(8), ImprovementKind::Farm);
    let wounded = spawn(&mut w, C, UnitKind::Warrior, 8);
    w.edit_unit(wounded, |u| {
        u.hp = 34;
        u.tribe = Some(tribe)
    });
    w.edit_tribe(tribe, |t| {
        t.expedition.as_mut().unwrap().members.insert(0, wounded)
    });
    let sim = resume(state);
    assert!(
        sim.validate(C, &Command::Combat(CombatOrder::Pillage { unit: wounded }))
            .is_ok()
    );
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}) if unit==exposed),
        "{cmd:?}"
    );
}

#[test]
fn fast_raider_finishes_on_plunder_but_a_recovery_pillage_keeps_the_balance() {
    for assault in [false, true] {
        let (mut sim, unit) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 21);
            w.set_improvement(plot(4), ImprovementKind::Farm);
            let unit = spawn(w, C, UnitKind::Horseman, 4);
            w.edit_unit(unit, |u| u.hp = 34);
            operation(w, unit, city, assault);
            unit
        });
        let mut driver = NpcDriver::new();
        let cmd = choose(&sim, &mut driver);
        assert_eq!(cmd, Command::Combat(CombatOrder::Pillage { unit }));
        sim.execute(C, cmd).unwrap();
        let mut restored = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
        );
        let next = choose(&sim, &mut driver);
        assert_eq!(next, choose(&resume(sim.snapshot()), &mut restored));
        assert_eq!(driver.state(), restored.state());
        assert!(!sim.state().units().get(unit).unwrap().movement.is_zero());
        assert_eq!(
            next == Command::Movement(MovementOrder::FinishMoves { unit }),
            !assault,
            "{next:?}"
        );
        sim.execute(C, next).unwrap();
        if !assault {
            let u = sim.state().units().get(unit).unwrap();
            assert!(u.movement.is_zero());
            assert_eq!(u.standing_order, StandingOrder::None);
        }
    }
}
