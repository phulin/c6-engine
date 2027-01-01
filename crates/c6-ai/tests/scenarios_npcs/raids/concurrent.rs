use super::*;
use PlayerKind::{FreeCities, Major};
use c6_core::UnitKind;
use c6_sim::combat::occupation::Action as Occupation;
use c6_sim::state::entities::FreeCity;

fn reload(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

fn target(city: CityId) -> ScoutReport {
    ScoutReport {
        city,
        owner: A,
        plot: plot(3),
        difficulty: Difficulty::Prince,
    }
}

#[test]
fn reports_are_scheduled_by_sighting_instead_of_camp_foundation() {
    let (sim, [first, second]) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let late = camp(w, 8, 9);
        let early = camp(w, 15, 16);
        [early, late].map(|(id, scout)| {
            w.set_tribe_report(id, Some(target(city)));
            scout
        })
    });
    let mut sim = resume(sim.snapshot());
    let mut ai = NpcDriver::new();
    for scout in [first, second] {
        let cmd = choose(&sim, &mut ai);
        assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
        sim.execute(C, cmd).unwrap();
        ai = reload(&ai);
    }
}

#[test]
fn recycled_unit_slot_controls_recruitment_and_team_priority() {
    let (mut sim, (tribe, members)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (tribe, _) = camp(w, 10, 11);
        let lost = spawn(w, C, UnitKind::Warrior, 7);
        let old = spawn(w, C, UnitKind::Warrior, 8);
        let spare = spawn(w, C, UnitKind::Warrior, 9);
        let archer = spawn(w, C, UnitKind::Archer, 12);
        w.remove_unit(lost);
        let replacement = spawn(w, C, UnitKind::Warrior, 7);
        for id in [replacement, old, spare, archer] {
            w.set_unit_tribe(id, Some(tribe));
        }
        w.set_tribe_boldness(tribe, 12);
        w.add_tribe_delivered_report(tribe, target(city));
        (tribe, vec![replacement, old, archer])
    });
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Raid(RaidOrder::MusterRaid {
            tribe,
            recruits: members.clone()
        })
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(
        sim.state().tribes()[tribe.index()]
            .expedition
            .as_ref()
            .unwrap()
            .members,
        members
    );
}

#[test]
fn only_a_started_return_reserves_the_messenger_from_an_existing_muster() {
    let (mut sim, (tribe, scout)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        w.grant_tech(C, c6_core::TechKind::Sailing);
        w.set_terrain(plot(9), Terrain::Coast, false);
        w.place_camp(plot(10), 1);
        let tribe = w
            .start_tribe(
                plot(10),
                TribeName {
                    kind: TribeKind::Naval,
                    number: 1,
                },
            )
            .unwrap();
        let scout = spawn(w, C, UnitKind::Galley, 9);
        w.set_unit_tribe(scout, Some(tribe));
        w.set_tribe_scout(tribe, scout);
        w.set_tribe_report(tribe, Some(target(city)));
        w.set_tribe_boldness(tribe, 20);
        w.begin_tribe_muster(tribe, target(city), 1, false);
        (tribe, scout)
    });
    let cmd = Command::Raid(RaidOrder::MusterRaid {
        tribe,
        recruits: vec![scout],
    });
    // A muster in an earlier slot can recruit the scout until the
    // report tree takes control. A blocked report skips that step.
    assert!(sim.validate(C, &cmd).is_ok());
    assert!(
        sim.validate(C, &Command::Raid(RaidOrder::DeliverScoutReport { scout }))
            .is_err()
    );
    let mut returning = resume(sim.snapshot());
    returning
        .execute(C, Command::Raid(RaidOrder::ReturnScout { scout }))
        .unwrap();
    assert!(returning.validate(C, &cmd).is_err());
    sim.execute(C, Command::Raid(RaidOrder::AbandonScoutReport { scout }))
        .unwrap();
    assert!(sim.validate(C, &cmd).is_ok());
}

#[test]
fn unassigned_patrol_can_plunder_beyond_four_hexes_after_checkpoint() {
    let (mut sim, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let origin = found(w, A, 3);
        let destination = found(w, B, 22);
        let (tribe, scout) = camp(w, 16, 17);
        w.set_unit_movement(scout, MovementPoints::ZERO);
        let unit = spawn(w, C, UnitKind::Warrior, 10);
        w.set_unit_tribe(unit, Some(tribe));
        for _ in 0..2 {
            let trader_unit = spawn(w, A, UnitKind::Trader, 9);
            w.add_trade_route(c6_sim::state::TradeRoute {
                owner: A,
                origin,
                destination,
                trader_unit,
                path: vec![],
                started_turn: 1,
                turns_remaining: 5,
            });
        }
        unit
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
    );
    sim.execute(C, cmd).unwrap();
    let mut sim = resume(sim.snapshot());
    let cmd = choose(&sim, &mut reload(&ai));
    assert_eq!(cmd, choose(&sim, &mut ai));
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::Occupy(unit, Occupation::Plunder))
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().trade_routes().is_empty());
}

fn independent(w: &mut WorldMut<'_>, x: u32) -> CityId {
    let home = found(w, C, x);
    w.set_city_identity_independent(home, Some(Box::new(FreeCity::default())));
    home
}

#[test]
fn later_city_reporting_first_claims_the_only_team_even_across_reload() {
    let (mut sim, (home, units)) = scenario(&[Major, Major, FreeCities], |w| {
        w.set_active_player(C);
        found(w, A, 1);
        found(w, B, 22);
        independent(w, 7);
        let home = independent(w, 16);
        let units = vec![
            spawn(w, C, UnitKind::Warrior, 10),
            spawn(w, C, UnitKind::Warrior, 11),
        ];
        w.record_aggressor(plot(16), B);
        w.record_aggressor(plot(7), A);
        (home, units)
    });
    let mut ai = NpcDriver::new();
    for _ in 0..8 {
        let cmd = choose(&sim, &mut ai);
        if matches!(cmd, Command::Raid(_)) {
            assert_eq!(
                cmd,
                Command::Raid(RaidOrder::MobilizeFreeCity { city: home, units })
            );
            sim.execute(C, cmd).unwrap();
            return;
        }
        sim.execute(C, cmd).unwrap();
        ai = reload(&ai);
    }
    panic!("no mobilization");
}

#[test]
fn retaliation_recruits_across_domains_and_captures_nearby_civilian() {
    let (mut sim, (home, unit, ship, victim)) = scenario(&[Major, Major, FreeCities], |w| {
        w.set_active_player(C);
        found(w, A, 3);
        found(w, B, 22);
        let home = independent(w, 14);
        w.set_terrain(plot(13), Terrain::Coast, false);
        let unit = spawn(w, C, UnitKind::Warrior, 10);
        let ship = spawn(w, C, UnitKind::Galley, 13);
        let victim = spawn(w, A, UnitKind::Builder, 9);
        w.record_aggressor(plot(14), A);
        (home, unit, ship, victim)
    });
    let mut ai = NpcDriver::new();
    let mut mobilized = false;
    for _ in 0..12 {
        let cmd = choose(&sim, &mut ai);
        if matches!(cmd, Command::Raid(_)) {
            assert_eq!(
                cmd,
                Command::Raid(RaidOrder::MobilizeFreeCity {
                    city: home,
                    units: vec![unit, ship]
                })
            );
            mobilized = true;
        }
        if matches!(cmd, Command::Movement(_)) {
            assert!(mobilized);
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::AttackMove {
                    unit,
                    destination: plot(9)
                })
            );
            sim.execute(C, cmd).unwrap();
            assert!(sim.state().units().get(victim).is_none());
            return;
        }
        sim.execute(C, cmd).unwrap();
        ai = reload(&ai);
    }
    panic!("no capture");
}

#[test]
fn fresh_notice_launches_a_raid_while_an_older_assault_waits_for_boldness() {
    let (mut sim, (tribe, scout, old, new)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let new = found(w, A, 3);
        let old = found(w, B, 22);
        let (tribe, scout) = camp(w, 12, 13);
        w.set_tribe_boldness(tribe, 16);
        w.add_tribe_raid_report(
            tribe,
            ScoutReport {
                city: old,
                plot: plot(22),
                owner: B,
                difficulty: Difficulty::Prince,
            },
        );
        w.set_tribe_report(tribe, Some(target(new)));
        (tribe, scout, old, new)
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
    sim.execute(C, cmd).unwrap();
    let mut sim = resume(sim.snapshot());
    let cmd = choose(&sim, &mut reload(&ai));
    assert_eq!(
        cmd,
        Command::Raid(RaidOrder::MusterRaid {
            tribe,
            recruits: vec![]
        })
    );
    sim.execute(C, cmd).unwrap();
    let t = &sim.state().tribes()[tribe.index()];
    assert_eq!(t.raided[0].city, old);
    let m = t.muster.unwrap();
    assert_eq!(m.target.city, new);
    assert!(!m.assault);
}

#[test]
fn incident_uses_recycled_first_enemy_city_slot_and_does_not_retarget_after_transfer() {
    let (sim, (home, replacement)) = scenario(&[Major, Major, FreeCities], |w| {
        w.set_active_player(C);
        let old = found(w, A, 2);
        found(w, A, 8);
        found(w, B, 22);
        let home = independent(w, 15);
        w.remove_city(old);
        let replacement = found(w, A, 4);
        w.record_aggressor(plot(15), A);
        (home, replacement)
    });
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.transfer_city(replacement, B);
    w.record_aggressor(plot(15), B);
    let sim = resume(state);
    let raid = sim
        .state()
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
    assert_eq!(raid.city, replacement);
    assert_eq!(raid.attacker, A);
    assert!(raid.members.is_empty());
}

#[test]
fn cityless_aggressor_does_not_block_a_later_retaliation() {
    let (sim, home) = scenario(&[Major, Major, FreeCities], |w| {
        let home = independent(w, 14);
        spawn(w, A, UnitKind::Warrior, 13);
        found(w, B, 22);
        w.record_aggressor(plot(14), A);
        w.record_aggressor(plot(14), B);
        home
    });
    let city = sim.state().cities().get(home).unwrap();
    let raid = city
        .identity
        .independent
        .as_ref()
        .unwrap()
        .retaliation
        .as_ref()
        .unwrap();
    assert_eq!(raid.attacker, B);
    assert_eq!(raid.plot, plot(22));
    assert!(!raid.cancelled);
}

#[test]
fn ten_unstaffed_incidents_fill_capacity_and_an_eleventh_can_retry_after_release() {
    let (sim, (homes, enemy)) = scenario(&[Major, Major, FreeCities], |w| {
        w.set_active_player(C);
        let enemy = found(w, A, 0);
        found(w, B, 23);
        let homes: Vec<_> = (1..=11).map(|x| independent(w, x * 2)).collect();
        for x in 1..=11 {
            w.record_aggressor(plot(x * 2), if x == 1 { A } else { B });
        }
        (homes, enemy)
    });
    let active = |s: &GameState, id| {
        s.cities()
            .get(id)
            .unwrap()
            .identity
            .independent
            .as_ref()
            .unwrap()
            .retaliation
            .is_some()
    };
    assert!(homes[..10].iter().all(|&id| active(sim.state(), id)));
    assert!(!active(sim.state(), homes[10]));
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.transfer_city(enemy, B);
    w.record_aggressor(plot(22), B);
    assert!(!active(w.state(), homes[10]));
    w.remove_city(enemy);
    w.record_aggressor(plot(22), B);
    // The approach still owns its slot after the objective vanishes.
    assert!(!active(w.state(), homes[10]));
    w.clear_city_independent_retaliation(homes[0]);
    w.record_aggressor(plot(22), B);
    assert!(active(&state, homes[10]));
}

#[test]
fn retaliation_keeps_activation_damage_bids_until_the_team_is_assigned() {
    let (mut sim, (archer, left, right)) = scenario(&[Major, Major, FreeCities], |w| {
        w.set_active_player(C);
        found(w, A, 3);
        found(w, B, 22);
        independent(w, 14);
        let archer = spawn(w, C, UnitKind::Archer, 10);
        spawn(w, C, UnitKind::Warrior, 15);
        let left = spawn(w, A, UnitKind::Warrior, 8);
        let right = spawn(w, A, UnitKind::Warrior, 12);
        w.set_unit_hp(right, 40);
        w.record_aggressor(plot(14), A);
        (archer, left, right)
    });
    let mut driver = NpcDriver::new();
    let mut mobilized = false;
    for _ in 0..12 {
        let cmd = choose(&sim, &mut driver);
        mobilized = matches!(cmd, Command::Raid(RaidOrder::MobilizeFreeCity { .. }));
        sim.execute(C, cmd).unwrap();
        if mobilized {
            break;
        }
    }
    assert!(mobilized);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_unit_hp(left, 40);
    w.set_unit_hp(right, 100);
    let mut sim = resume(state);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let damage = |x| {
        v.projected_attack(archer, AttackMode::Ranged, plot(x))
            .unwrap()
            .forecast
            .defender_damage
    };
    assert!(damage(8) > damage(12));
    let mut restored = reload(&driver);
    for _ in 0..16 {
        let cmd = choose(&sim, &mut driver);
        assert_eq!(cmd, choose(&sim, &mut restored));
        assert_eq!(driver.state(), restored.state());
        if matches!(cmd,Command::Combat(CombatOrder::Attack{attacker,..}) if attacker==archer) {
            assert_eq!(
                cmd,
                Command::Combat(CombatOrder::Attack {
                    attacker: archer,
                    mode: AttackMode::Ranged,
                    plot: plot(12)
                })
            );
            sim.execute(C, cmd).unwrap();
            return;
        }
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
    }
    panic!("missing assault shot")
}

#[test]
fn partial_retaliation_holds_the_first_fighter_and_recruits_from_its_advanced_rally() {
    let (mut sim, (home, other, first)) = scenario(&[Major, Major, FreeCities], |w| {
        w.set_active_player(C);
        found(w, A, 1);
        found(w, B, 22);
        let home = independent(w, 14);
        let other = independent(w, 19);
        let first = spawn(w, C, UnitKind::Warrior, 9);
        w.record_aggressor(plot(14), A);
        (home, other, first)
    });
    let mut ai = NpcDriver::new();
    let hold = Command::Raid(RaidOrder::MobilizeFreeCity {
        city: home,
        units: vec![first],
    });
    for _ in 0..12 {
        let cmd = choose(&sim, &mut ai);
        if cmd == hold {
            sim.execute(C, cmd).unwrap();
            break;
        }
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
    }
    assert!(sim.execute(C, hold).is_err());
    ai = reload(&ai);
    sim = resume(sim.snapshot());
    for _ in 0..12 {
        let cmd = choose(&sim, &mut ai);
        if cmd == Command::EndTurn {
            break;
        }
        assert!(
            !matches!(cmd, Command::Raid(_) | Command::Combat(_)),
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
    }
    assert_eq!(sim.state().units().get(first).unwrap().plot, plot(9));
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.set_turn(w.state().turn() + 1);
    w.record_aggressor(plot(19), B);
    let near_home = spawn(&mut w, C, UnitKind::Warrior, 14);
    let near_rally = spawn(&mut w, C, UnitKind::Warrior, 10);
    sim = resume(state);
    ai = reload(&ai);
    for (city, units) in [
        (home, vec![near_home, near_rally]),
        (other, vec![first, near_home]),
    ] {
        assert!(
            sim.execute(
                C,
                Command::Raid(RaidOrder::MobilizeFreeCity { city, units })
            )
            .is_err()
        );
    }
    for _ in 0..12 {
        let cmd = choose(&sim, &mut ai);
        if matches!(cmd, Command::Raid(_)) {
            assert_eq!(
                cmd,
                Command::Raid(RaidOrder::MobilizeFreeCity {
                    city: home,
                    units: vec![first, near_rally]
                })
            );
            sim.execute(C, cmd).unwrap();
            let f = sim
                .state()
                .cities()
                .get(home)
                .unwrap()
                .identity
                .independent
                .as_ref()
                .unwrap();
            let raid = f.retaliation.as_ref().unwrap();
            assert!(raid.deployed);
            assert_eq!(raid.members, vec![first, near_rally]);
            return;
        }
        assert_ne!(cmd, Command::EndTurn);
        sim.execute(C, cmd).unwrap();
    }
    panic!("no second recruit");
}

#[test]
fn an_empty_marching_team_keeps_its_operation_slot_when_the_target_changes_owner() {
    let (sim, (home, target)) = scenario(&[Major, Major, FreeCities], |w| {
        w.set_active_player(C);
        let target = found(w, A, 1);
        found(w, B, 22);
        let home = independent(w, 14);
        w.record_aggressor(plot(14), A);
        w.set_city_independent_retaliation_members(home, vec![]);
        (home, target)
    });
    let mut ai = NpcDriver::new();
    let _ = choose(&sim, &mut ai);
    assert!(ai.state().seats[C.index()].operations.iter().any(|op| matches!(op,
        c6_ai::npc::NpcOperation::FreeCityAssault{home_city,units,..} if *home_city==home && units.is_empty())));
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    for x in [2, 4, 6, 8, 10, 12, 16, 18, 20] {
        independent(&mut w, x);
        w.record_aggressor(plot(x), B);
    }
    let last = independent(&mut w, 23);
    w.record_aggressor(plot(23), B);
    let incident = |s: &GameState| {
        s.cities()
            .get(last)
            .unwrap()
            .identity
            .independent
            .as_ref()
            .unwrap()
            .retaliation
            .is_some()
    };
    assert!(!incident(w.state()));
    w.transfer_city(target, B);
    w.record_aggressor(plot(23), B);
    assert!(!incident(w.state()));
    w.remove_city(target);
    w.record_aggressor(plot(23), B);
    assert!(!incident(w.state()));
    w.clear_city_independent_retaliation(home);
    w.record_aggressor(plot(23), B);
    assert!(incident(w.state()));
}
