use super::*;
use c6_core::{BuildingKind, UnitKind};
fn assault(sim: &mut Simulator, city: CityId, units: Vec<UnitId>) -> NpcDriver {
    attach_expedition(sim, city, plot(8), units, true);
    NpcDriver::new()
}

fn walled(w: &mut WorldMut<'_>) -> CityId {
    let city = found(w, A, 8);
    found(w, B, 21);
    w.edit_city(city, |c| {
        c.outer_max_hp = 100;
        c.outer_hp = 100;
        c.strikes_remaining = 0;
    });
    w.edit_player(A, |player| player.highest_ranged_strength = 35);
    w.set_active_player(C);
    city
}

#[test]
fn assault_disk_includes_armed_encampments_at_three_and_skips_damaged_or_far_sites() {
    for (range, armed) in [(3, true), (4, true), (3, false)] {
        let site = plot(8 + range);
        let (mut sim, (city, attacker)) = scenario(BARBS, |w| {
            let city = walled(w);
            let center = w.state().board().district(plot(8)).unwrap();
            let template = *w.state().districts().get(center).unwrap();
            w.claim_plot_for_city(city, site);
            w.insert_district(District {
                city,
                plot: site,
                kind: c6_core::DistrictKind::Encampment,
                hp: 100,
                max_hp: 100,
                outer_max_hp: 100,
                outer_hp: if armed { 100 } else { 0 },
                ..template
            });
            (city, spawn(w, C, UnitKind::Catapult, 10 + range))
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(v.assault_site(site).is_some(), armed);
        assert!(v.assault_site(plot(8)).is_none());
        assert_eq!(v.visible_siege(plot(8)), None);
        assert!(
            v.own_unit(attacker)
                .and_then(|u| v.projected_site_return_at(attacker, plot(8), u.plot))
                .is_none()
        );
        let mut ai = assault(&mut sim, city, vec![attacker]);
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            matches!(cmd,Command::Combat(CombatOrder::Attack{mode:AttackMode::Bombard,plot,..}) if plot==site),
            range == 3 && armed,
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn projected_return_checks_a_spent_battery_but_full_encirclement_triggers_the_siege_volley() {
    for closed in [false, true] {
        let (mut sim, (city, attacker)) = scenario(BARBS, |w| {
            let city = walled(w);
            if closed {
                spawn(w, C, UnitKind::Warrior, 7);
                spawn(w, C, UnitKind::Warrior, 9);
            }
            let attacker = spawn(w, C, UnitKind::Catapult, 10);
            w.edit_unit(attacker, |u| u.hp = 1);
            (city, attacker)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(v.visible_siege(plot(8)), Some(closed));
        assert!(
            v.own_unit(attacker)
                .and_then(|u| v.projected_site_return_at(attacker, plot(8), u.plot))
                .unwrap()
                .defender_damage
                > 1
        );
        let mut ai = assault(&mut sim, city, vec![attacker]);
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            matches!(
                cmd,
                Command::Combat(CombatOrder::Attack {
                    mode: AttackMode::Bombard,
                    ..
                })
            ),
            closed,
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn ram_approaches_before_any_exchange_but_urban_defenses_block_support() {
    for urban in [false, true] {
        let (mut sim, (city, ram, attacker)) = scenario(BARBS, |w| {
            let city = walled(w);
            spawn(w, C, UnitKind::Warrior, 7);
            spawn(w, C, UnitKind::Warrior, 9);
            if urban {
                w.edit_player_facts(A, |facts| {
                    facts
                        .techs
                        .insert(stock_rules().urban_defenses.unwrap().0.index())
                });
            }
            (
                city,
                spawn(w, C, UnitKind::BatteringRam, 10),
                spawn(w, C, UnitKind::Catapult, 10),
            )
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(v.assault_site(plot(8)).unwrap().allows_support, !urban);
        let mut ai = assault(&mut sim, city, vec![attacker, ram]);
        let cmd = npc_order(&sim, &mut ai);
        if urban {
            assert!(
                matches!(cmd, Command::Combat(CombatOrder::Attack { .. })),
                "{cmd:?}"
            );
        } else {
            assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}) if unit==ram),
                "{cmd:?}"
            );
        }
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn two_mounted_approaches_reserve_distinct_sides_and_resume_the_remaining_orders() {
    let (mut sim, (city, left, right)) = scenario(BARBS, |w| {
        let city = walled(w);
        (
            city,
            spawn(w, C, UnitKind::Horseman, 6),
            spawn(w, C, UnitKind::Horseman, 10),
        )
    });
    let mut ai = assault(&mut sim, city, vec![left, right]);
    for _ in 0..2 {
        let mut restored = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(cmd, npc_order(&sim, &mut restored));
        assert!(
            matches!(
                cmd,
                Command::Movement(MovementOrder::MoveUnit { .. } | MovementOrder::MoveVia { .. })
            ),
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
    }
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let sides = [left, right].map(|id| v.own_unit(id).unwrap().plot);
    assert_ne!(sides[0], sides[1]);
    assert!(sides.into_iter().all(|p| v.distance(plot(8), p) == 1));
}

#[test]
fn river_or_water_breaks_exposed_flank_coverage() {
    use c6_core::Direction;
    for water in [false, true] {
        let (mut sim, (city, attacker)) = scenario(BARBS, |w| {
            let city = walled(w);
            spawn(w, C, UnitKind::Warrior, 7);
            spawn(w, C, UnitKind::Warrior, 9);
            if water {
                let side = w
                    .state()
                    .board()
                    .geometry()
                    .neighbor(plot(8), Direction::NorthEast)
                    .unwrap();
                w.set_terrain(side, Terrain::Coast, false);
            } else {
                w.set_river(plot(9), Direction::NorthWest);
            }
            let attacker = spawn(w, C, UnitKind::Catapult, 10);
            w.edit_unit(attacker, |u| u.hp = 1);
            (city, attacker)
        });
        let mut ai = assault(&mut sim, city, vec![attacker]);
        let cmd = npc_order(&sim, &mut ai);
        assert!(
            !matches!(cmd, Command::Combat(CombatOrder::Attack { .. })),
            "water {water}, {cmd:?}"
        );
    }
}

#[test]
fn medieval_walls_admit_the_tower_but_skip_the_ram_before_the_siege_volley() {
    for support in [UnitKind::BatteringRam, UnitKind::SiegeTower] {
        let (mut sim, (city, unit, attacker)) = scenario(BARBS, |w| {
            let city = walled(w);
            w.add_city_building(city, BuildingKind::AncientWalls);
            w.add_city_building(city, BuildingKind::MedievalWalls);
            w.edit_city(city, |c| {
                c.outer_max_hp = 200;
                c.outer_hp = 200;
            });
            spawn(w, C, UnitKind::Warrior, 7);
            spawn(w, C, UnitKind::Warrior, 9);
            (
                city,
                spawn(w, C, support, 10),
                spawn(w, C, UnitKind::Catapult, 10),
            )
        });
        let mut ai = assault(&mut sim, city, vec![attacker, unit]);
        let cmd = npc_order(&sim, &mut ai);
        if support == UnitKind::SiegeTower {
            assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit:id,..}|MovementOrder::MoveVia{unit:id,..}) if id==unit),
                "{cmd:?}"
            );
        } else {
            assert!(
                matches!(cmd,Command::Combat(CombatOrder::Attack{attacker:id,..}) if id==attacker),
                "{cmd:?}"
            );
        }
        sim.execute(C, cmd).unwrap();
    }
}
