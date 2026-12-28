use super::*;
use c6_sim::MovementOrder;

#[test]
fn unit_dispersal_scales_only_for_human_major_players() {
    use c6_rules::Difficulty::*;
    for (human, gold) in [
        (None, 50),
        (Some(Settler), 65),
        (Some(Chieftain), 60),
        (Some(Warlord), 55),
        (Some(Prince), 50),
        (Some(King), 45),
        (Some(Emperor), 40),
        (Some(Immortal), 35),
        (Some(Deity), 30),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.player_mut(A).unwrap().set_human_difficulty(human);
            w.place_camp(plot(7), 1);
            spawn(w, A, stock_rules().1.warrior, 6)
        });
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(7) }),
        )
        .unwrap();
        assert_eq!(
            sim.state().players().get(A).unwrap().gold,
            gold * 100,
            "{human:?}"
        );
    }
}

#[test]
fn annexing_a_camp_grants_gold_and_faith_without_unit_rewards() {
    let (r, ids) = stock_rules();
    let (sim, guard) = scenario(&[PlayerKind::Major; 2], |w| {
        let rites = r
            .beliefs
            .iter()
            .find(|b| b.key == "initiation_rites")
            .unwrap()
            .id;
        w.claim_pantheon(A, rites);
        let guard = spawn(w, A, ids.warrior, 2);
        w.edit_unit(guard, |u| u.hp = 21);
        w.place_camp(plot(3), 1);
        found(w, A, 2);
        found(w, B, 18);
        guard
    });
    let p = sim.state().players().get(A).unwrap();
    assert!(!sim.state().board().has_camp(plot(3)));
    assert_eq!((p.gold, p.faith, p.ages.era_score), (5000, 5000, 0));
    assert!(!p.civic_boosts.contains(ids.c_military_tradition.index()));
    assert_eq!(sim.state().units().get(guard).unwrap().hp, 21);
}

#[test]
fn trader_and_religious_class_pass_through_without_activating_sites() {
    let (r, _) = stock_rules();
    for key in [
        "trader",
        "missionary",
        "apostle",
        "guru",
        "inquisitor",
        "great_prophet",
        "builder",
    ] {
        let eligible = matches!(key, "great_prophet" | "builder");
        let kind = r.units.iter().find(|u| u.key == key).unwrap().kind;
        for camp in [true, false] {
            let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
                found(w, A, 2);
                found(w, B, 18);
                if camp {
                    w.place_camp(plot(7), 1);
                } else {
                    w.place_village(plot(7));
                }
                spawn(w, A, kind, 6)
            });
            sim.execute(
                A,
                Command::Movement(MovementOrder::MoveUnit { unit, to: plot(7) }),
            )
            .unwrap();
            let board = sim.state().board();
            assert_eq!(
                board.has_camp(plot(7)) || board.has_village(plot(7)),
                !eligible,
                "{key} camp={camp}"
            );
        }
    }
}

#[test]
fn a_legacy_trader_escort_can_still_clear_a_camp_through_its_guard() {
    let ids = stock_rules().1;
    let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        w.place_camp(plot(7), 1);
        (spawn(w, A, ids.warrior, 6), spawn(w, A, ids.trader, 6))
    });
    // EnterFormation excludes Traders. Older snapshots could already contain this pair.
    assert!(
        sim.execute(
            A,
            Command::Movement(MovementOrder::Escort { guard, charge })
        )
        .is_err()
    );
    let mut state = sim.snapshot();
    state
        .world_mut(&mut DeltaLog::new())
        .link_escort(guard, charge);
    let mut sim = Simulator::from_snapshot(state).with_runtime_verification(true);
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit {
            unit: charge,
            to: plot(7),
        }),
    )
    .unwrap();
    let state = sim.state();
    assert!(!state.board().has_camp(plot(7)));
    assert_eq!(state.units().get(guard).unwrap().plot, plot(7));
    assert_eq!(state.players().get(A).unwrap().gold, 5000);
}

fn clan(w: &mut WorldMut<'_>, x: u32) {
    use c6_rules::barbarians::{ClanKind, TribeKind, TribeName};
    w.set_clan_claim_counter(0);
    w.place_camp(plot(x), 1);
    let id = w
        .start_tribe(
            plot(x),
            TribeName {
                kind: TribeKind::Clan(ClanKind::Open),
                number: 1,
            },
        )
        .unwrap();
    w.edit_tribe(id, |t| {
        let c = t.clan.as_mut().unwrap();
        c.conversion_points = 13;
        let i = stock_rules().1;
        for tech in [i.archery, i.sailing, i.shipbuilding, i.bronze_working] {
            c.stolen.insert(tech.index());
            t.theft_order.push(tech);
        }
    });
}

#[test]
fn clan_entry_preserves_the_choice_and_disperse_grants_only_new_eurekas() {
    let (r, i) = stock_rules();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        clan(w, 7);
        let rites = r
            .beliefs
            .iter()
            .find(|b| b.key == "initiation_rites")
            .unwrap()
            .id;
        w.claim_pantheon(A, rites);
        let mut known = w.state().players().get(A).unwrap().techs;
        known.insert(i.sailing.index());
        w.player_mut(A).unwrap().set_techs(known);
        w.player_mut(A)
            .unwrap()
            .trigger_boost(c6_rules::boosts::Reward::Eureka(i.shipbuilding));
        let unit = spawn(w, A, i.warrior, 6);
        w.edit_unit(unit, |u| u.hp = 35);
        unit
    });
    let cmd = Command::Combat(CombatOrder::DisperseClan { unit });
    assert!(sim.validate(A, &cmd).is_err());
    sim.execute(
        A,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(7) }),
    )
    .unwrap();
    assert!(sim.state().board().has_camp(plot(7)));
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .clan_options(unit)
            .unwrap()
            .raid_gold,
        Some(50)
    );
    assert!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .clan_options(unit)
            .is_none()
    );
    let before = sim.state().players().get(A).unwrap();
    assert_eq!((before.gold, before.faith), (0, 0));
    let report = sim.execute(A, cmd).unwrap();
    assert!(report.events.contains(&GameEvent::CampCleared {
        player: A,
        plot: plot(7)
    }));
    let p = sim.state().players().get(A).unwrap();
    assert_eq!((p.gold, p.faith), (0, 5000));
    assert!(p.civic_boosts.contains(i.c_military_tradition.index()));
    assert!(
        p.tech_boosts.contains(i.archery.index())
            && p.tech_boosts.contains(i.bronze_working.index())
    );
    assert!(!p.tech_boosts.contains(i.sailing.index()));
    assert_eq!(p.tech_progress_precise(i.shipbuilding.index()), 0);
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.xp, u.hp), (10, 100));
    assert!(u.movement.is_zero() && !sim.state().tribes()[0].alive);
}

#[test]
fn raid_records_the_player_and_raw_turn_across_reload() {
    let i = stock_rules().1;
    let (mut sim, unit) =
        scenario_at_speed(&[PlayerKind::Major; 2], c6_rules::GameSpeed::Online, |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.player_mut(A)
                .unwrap()
                .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
            clan(w, 7);
            spawn(w, A, i.warrior, 7)
        });
    let cmd = Command::Combat(CombatOrder::RaidClan { unit });
    sim.execute(A, cmd.clone()).unwrap();
    assert_eq!(sim.state().players().get(A).unwrap().gold, 1500);
    assert_eq!(sim.state().tribes()[0].clan.unwrap().conversion_points, 3);
    assert!(sim.state().board().has_camp(plot(7)));
    assert_eq!(sim.state().units().get(unit).unwrap().xp, 0);
    assert!(
        sim.validate(A, &Command::Combat(CombatOrder::DisperseClan { unit }))
            .is_err()
    );
    let saved = serde_json::to_vec(sim.state()).unwrap();
    for (turn, owner, can_raid) in [(10, A, false), (10, B, true), (11, A, true)] {
        let mut s: GameState = serde_json::from_slice(&saved).unwrap();
        let mut log = DeltaLog::new();
        let mut w = s.world_mut(&mut log);
        w.set_turn(turn);
        w.set_active_player(owner);
        w.remove_unit(unit);
        let fresh = spawn(&mut w, owner, i.warrior, 7);
        let mut sim = Simulator::from_snapshot(s).with_runtime_verification(true);
        assert_eq!(
            PlayerView::from_simulator(&sim, owner)
                .unwrap()
                .clan_options(fresh)
                .unwrap()
                .raid_gold
                .is_some(),
            can_raid
        );
        assert!(
            sim.validate(
                owner,
                &Command::Combat(CombatOrder::DisperseClan { unit: fresh })
            )
            .is_ok()
        );
        assert_eq!(
            sim.execute(
                owner,
                Command::Combat(CombatOrder::RaidClan { unit: fresh })
            )
            .is_ok(),
            can_raid
        );
        if can_raid {
            assert_eq!(sim.state().tribes()[0].clan.unwrap().conversion_points, 0);
        }
    }
}

#[test]
fn minor_prefers_dispersal_within_eight_tiles_and_raids_at_nine() {
    for x in [10, 11] {
        let (sim, unit) = scenario(
            &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
            |w| {
                found(w, A, 2);
                found(w, B, 18);
                found(w, C, 22);
                clan(w, x);
                spawn(w, A, stock_rules().1.warrior, x)
            },
        );
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let cmd = c6_ai::NpcDriver::new().choose_command(&v, &mut c6_core::Rng::from_seed(1));
        assert_eq!(
            cmd,
            Command::Combat(if x == 10 {
                CombatOrder::DisperseClan { unit }
            } else {
                CombatOrder::RaidClan { unit }
            })
        );
        sim.validate(A, &cmd).unwrap();
    }
}

#[test]
fn civilian_exhaustion_and_mode_gate_both_commands() {
    let i = stock_rules().1;
    for (active, kind, spent) in [
        (false, i.warrior, false),
        (true, i.builder, false),
        (true, i.warrior, true),
    ] {
        let (sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            if active {
                clan(w, 7)
            } else {
                w.place_camp(plot(7), 1)
            }
            let unit = spawn(w, A, kind, 7);
            if spent {
                w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
            }
            unit
        });
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .clan_options(unit)
                .is_none()
        );
        for order in [
            CombatOrder::DisperseClan { unit },
            CombatOrder::RaidClan { unit },
        ] {
            assert!(sim.validate(A, &Command::Combat(order)).is_err());
        }
    }
}

#[test]
fn clan_root_technology_and_promotion_limits_do_not_grant_extra_credit() {
    let (r, i) = stock_rules();
    assert!(!r.tech(i.mining).has_boost);
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        clan(w, 7);
        w.edit_tribe(c6_core::TribeId::new(0), |t| {
            t.theft_order = vec![i.mining];
            let c = t.clan.as_mut().unwrap();
            c.stolen = c6_core::BitMask128::EMPTY;
            c.stolen.insert(i.mining.index());
        });
        let unit = spawn(w, A, i.warrior, 7);
        w.edit_unit(unit, |u| u.xp = u.xp_for_next_level() - 1);
        unit
    });
    sim.execute(A, Command::Combat(CombatOrder::DisperseClan { unit }))
        .unwrap();
    let p = sim.state().players().get(A).unwrap();
    assert!(p.tech_boosts.contains(i.mining.index()));
    assert_eq!(p.tech_progress_precise(i.mining.index()), 0);
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.xp, u.xp_for_next_level());
}
