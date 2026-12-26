use super::*;
use c6_state::{District, Expedition, ExpeditionProgress};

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
        w.player_mut(C)
            .unwrap()
            .insert_tech(stock_rules().1.sailing);
        w.set_terrain(plot(7), Terrain::Coast, false);
        let u = spawn(w, C, stock_rules().1.galley, 7);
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
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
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
    let ids = stock_rules().1;
    for hp in [34, 35] {
        let (mut sim, (tribe, unit)) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 9);
            w.set_improvement(plot(10), ids.farm);
            let unit = spawn(w, C, ids.warrior, 10);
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
    let ids = stock_rules().1;
    for kind in [ids.campus, ids.aqueduct] {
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
            let unit = spawn(w, C, ids.warrior, 4);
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
            kind == ids.campus,
            "{cmd:?}"
        );
    }
}

#[test]
fn coastal_raider_moves_off_the_target_then_rechecks_the_original_plot_after_restore() {
    let (r, ids) = stock_rules();
    let ship = r.units.iter().find(|u| u.key == "privateer").unwrap().kind;
    let (mut sim, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        w.set_terrain(plot(4), Terrain::Coast, false);
        w.set_terrain(plot(5), Terrain::Coast, false);
        w.set_improvement(plot(4), ids.fishing_boats);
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
        Command::Combat(CombatOrder::CoastalRaid { .. })
    ));
    assert!(!sim.state().board().is_improvement_pillaged(plot(4)));
}
