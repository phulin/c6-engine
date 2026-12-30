use super::*;
use c6_core::{CivicKind, TechKind, UnitKind};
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
            spawn(w, A, UnitKind::Warrior, 6)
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
    let r = stock_rules();
    let (sim, guard) = scenario(&[PlayerKind::Major; 2], |w| {
        let rites = r
            .beliefs
            .iter()
            .find(|b| b.key == "initiation_rites")
            .unwrap()
            .id;
        w.claim_pantheon(A, rites);
        let guard = spawn(w, A, UnitKind::Warrior, 2);
        w.edit_unit(guard, |u| u.hp = 21);
        w.place_camp(plot(3), 1);
        found(w, A, 2);
        found(w, B, 18);
        guard
    });
    let p = sim.state().players().get(A).unwrap();
    assert!(!sim.state().board().has_camp(plot(3)));
    assert_eq!((p.gold, p.faith, p.ages.era_score), (5000, 5000, 0));
    assert!(
        !p.civic_boosts
            .contains(CivicKind::MilitaryTradition.index())
    );
    assert_eq!(sim.state().units().get(guard).unwrap().hp, 21);
}

#[test]
fn religious_units_pass_through_without_activating_sites() {
    let r = stock_rules();
    for key in [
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
fn a_guard_can_escort_a_builder_into_a_camp_but_cannot_form_with_a_trader() {
    for kind in [UnitKind::Trader, UnitKind::Builder] {
        let (mut sim, (guard, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.place_camp(plot(7), 1);
            (spawn(w, A, UnitKind::Warrior, 6), spawn(w, A, kind, 6))
        });
        let escort = Command::Movement(MovementOrder::Escort { guard, charge });
        if kind == UnitKind::Trader {
            assert!(sim.execute(A, escort).is_err());
            continue;
        }
        sim.execute(A, escort).unwrap();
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
        assert_eq!(state.units().get(charge).unwrap().plot, plot(7));
        assert_eq!(state.players().get(A).unwrap().gold, 5000);
    }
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
        for tech in [
            TechKind::Archery,
            TechKind::Sailing,
            TechKind::Shipbuilding,
            TechKind::BronzeWorking,
        ] {
            c.stolen.insert(tech.index());
            t.theft_order.push(tech);
        }
    });
}

#[test]
fn clan_entry_preserves_the_choice_and_disperse_grants_only_new_eurekas() {
    let r = stock_rules();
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
        known.insert(TechKind::Sailing.index());
        w.player_mut(A).unwrap().set_techs(known);
        w.player_mut(A)
            .unwrap()
            .trigger_boost(c6_rules::boosts::Reward::Eureka(TechKind::Shipbuilding));
        let unit = spawn(w, A, UnitKind::Warrior, 6);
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
    assert!(
        p.civic_boosts
            .contains(CivicKind::MilitaryTradition.index())
    );
    assert!(
        p.tech_boosts.contains(TechKind::Archery.index())
            && p.tech_boosts.contains(TechKind::BronzeWorking.index())
    );
    assert!(!p.tech_boosts.contains(TechKind::Sailing.index()));
    let eurekas: Vec<_> = report
        .events
        .iter()
        .filter_map(|e| match *e {
            GameEvent::ResearchBoosted {
                player: A,
                reward: c6_rules::boosts::Reward::Eureka(tech),
                progress_before: 0,
            } => Some(tech),
            _ => None,
        })
        .collect();
    assert_eq!(eurekas, [TechKind::Archery, TechKind::BronzeWorking]);
    assert_eq!(p.tech_progress_precise(TechKind::Shipbuilding.index()), 0);
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!((u.xp, u.hp), (10, 100));
    assert!(u.movement.is_zero() && !sim.state().tribes()[0].alive);
}

#[test]
fn clan_orders_finish_the_guard_but_leave_the_builder_its_points() {
    for raid in [true, false] {
        let (mut sim, (unit, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 18);
            clan(w, 7);
            let guard = spawn(w, A, UnitKind::Warrior, 7);
            let charge = spawn(w, A, UnitKind::Builder, 7);
            w.link_escort(guard, charge);
            (guard, charge)
        });
        let points = sim.state().units().get(builder).unwrap().movement;
        assert!(!points.is_zero());
        let command = if raid {
            CombatOrder::RaidClan { unit }
        } else {
            CombatOrder::DisperseClan { unit }
        };
        sim.execute(A, Command::Combat(command)).unwrap();
        let s: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let guard = s.units().get(unit).unwrap();
        let charge = s.units().get(builder).unwrap();
        assert!(guard.has_moved && guard.movement.is_zero() && !guard.acted_this_turn);
        assert!(charge.has_moved && !charge.acted_this_turn);
        assert_eq!(charge.movement, points);
    }
}

#[test]
fn raid_records_the_player_and_raw_turn_across_reload() {
    let (mut sim, unit) =
        scenario_at_speed(&[PlayerKind::Major; 2], c6_rules::GameSpeed::Online, |w| {
            found(w, A, 2);
            found(w, B, 18);
            w.player_mut(A)
                .unwrap()
                .set_human_difficulty(Some(c6_rules::Difficulty::Deity));
            clan(w, 7);
            spawn(w, A, UnitKind::Warrior, 7)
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
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        w.set_turn(turn);
        w.set_active_player(owner);
        w.remove_unit(unit);
        let fresh = spawn(&mut w, owner, UnitKind::Warrior, 7);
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
        let (mut sim, unit) = scenario(
            &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
            |w| {
                found(w, A, 2);
                found(w, B, 18);
                found(w, C, 22);
                w.edit_intelligence(|i| {
                    i.record(
                        B,
                        A,
                        c6_sim::state::intelligence::Contact {
                            since: 1,
                            level: 1,
                            source: None,
                            citizen: None,
                        },
                    )
                });
                clan(w, x);
                spawn(w, A, UnitKind::Warrior, x)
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
        sim.execute(A, cmd).unwrap();
        assert!(sim.state().intelligence().has_contacts());
        use c6_sim::state::intelligence::{Gossip, Occurrence};
        assert!(!sim.state().intelligence().occurrences().iter().any(|o| {
            matches!(o, Occurrence::Incident(i) if matches!(i.kind, Gossip::CampCleared(_)))
        }));
    }
}

#[test]
fn civilian_exhaustion_and_mode_gate_both_commands() {
    for (active, kind, spent) in [
        (false, UnitKind::Warrior, false),
        (true, UnitKind::Builder, false),
        (true, UnitKind::Warrior, true),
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
    let r = stock_rules();
    assert!(!r.tech(TechKind::Mining).has_boost);
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 18);
        clan(w, 7);
        w.edit_tribe(c6_core::TribeId::new(0), |t| {
            t.theft_order = vec![TechKind::Mining];
            let c = t.clan.as_mut().unwrap();
            c.stolen = c6_core::BitMask128::EMPTY;
            c.stolen.insert(TechKind::Mining.index());
        });
        let unit = spawn(w, A, UnitKind::Warrior, 7);
        w.edit_unit(unit, |u| u.xp = u.xp_for_next_level() - 1);
        unit
    });
    let report = sim
        .execute(A, Command::Combat(CombatOrder::DisperseClan { unit }))
        .unwrap();
    assert!(!report.events.iter().any(|e|matches!(e,GameEvent::ResearchBoosted{reward:c6_rules::boosts::Reward::Eureka(tech),..} if *tech==TechKind::Mining)));
    let p = sim.state().players().get(A).unwrap();
    assert!(p.tech_boosts.contains(TechKind::Mining.index()));
    assert_eq!(p.tech_progress_precise(TechKind::Mining.index()), 0);
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.xp, u.xp_for_next_level());
}

#[test]
fn clan_transactions_reprice_and_survive_save() {
    use c6_rules::barbarians::ClanDeal::*;
    let (mut sim, (guard, captive)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
        |w| {
            found(w, A, 2);
            found(w, B, 18);
            clan(w, 7);
            spawn(w, A, UnitKind::Warrior, 6);
            *w.player_mut(A).unwrap().gold_mut() = 100000;
            let tribe = c6_core::TribeId::new(0);
            w.set_clan_seats(vec![(
                c6_rules::CityState::Hunza,
                c6_rules::Difficulty::Prince,
            )]);
            let guard = spawn(w, C, UnitKind::Warrior, 3);
            let captive = spawn(w, C, UnitKind::Builder, 9);
            w.edit_unit(guard, |u| u.tribe = Some(tribe));
            w.edit_unit(captive, |u| {
                u.tribe = Some(tribe);
                u.charges = 1;
            });
            w.record_capture(captive, A);
            w.edit_tribe(tribe, |t| t.add_incite_target(B));
            w.set_met(A, B);
            (guard, captive)
        },
    );
    let command = |deal| {
        Command::Combat(CombatOrder::ClanDeal {
            camp: plot(7),
            deal,
        })
    };
    let quotes = |s: &Simulator, actor| {
        PlayerView::from_simulator(s, actor)
            .unwrap()
            .clan_offers(plot(7))
    };
    assert!(quotes(&sim, B).is_empty());
    let list = quotes(&sim, A);
    assert_eq!(
        list.iter().map(|o| (o.deal, o.gold)).collect::<Vec<_>>(),
        [(Hire, 143), (Bribe, 100), (Ransom, 150), (Incite(B), 260)]
    );
    assert_eq!(list[0].unit, Some(UnitKind::Archer));
    assert!(sim.validate(A, &command(Incite(A))).is_err());
    sim.execute(A, command(Bribe)).unwrap();
    assert_ne!(
        sim.state()
            .board()
            .owner(sim.state().units().get(guard).unwrap().plot),
        Some(A)
    );
    sim.execute(A, command(Hire)).unwrap();
    let hired = sim
        .state()
        .players()
        .get(A)
        .unwrap()
        .units
        .last()
        .copied()
        .unwrap();
    let u = sim.state().units().get(hired).unwrap();
    assert_eq!(u.kind, UnitKind::Archer);
    assert!(!u.movement.is_zero() && !u.has_moved);
    assert_eq!(u.plot, plot(3));
    sim.execute(A, command(Incite(B))).unwrap();
    sim.execute(A, command(Ransom)).unwrap();
    assert!(sim.state().units().get(captive).is_none());
    let recovered = *sim.state().players().get(A).unwrap().units.last().unwrap();
    let u = sim.state().units().get(recovered).unwrap();
    assert_eq!((u.plot, u.kind, u.charges), (plot(2), UnitKind::Builder, 3));
    assert!(u.movement.is_zero() && u.has_moved && u.acted_this_turn);
    assert_eq!(sim.state().players().get(A).unwrap().gold, 34700);
    let t = &sim.state().tribes()[0];
    assert_eq!(
        (
            t.protection(A),
            t.rampage_target,
            t.clan.unwrap().conversion_points
        ),
        (20, Some(B), 16)
    );
    let saved = serde_json::to_vec(sim.state()).unwrap();
    let restored = Simulator::from_snapshot(serde_json::from_slice(&saved).unwrap());
    assert_eq!(
        quotes(&restored, A)
            .iter()
            .map(|o| (o.deal, o.cooldown))
            .collect::<Vec<_>>(),
        [(Hire, 15), (Bribe, 20), (Incite(B), 15)]
    );
    for deal in [Hire, Bribe, Incite(B), Ransom] {
        assert!(restored.validate(A, &command(deal)).is_err());
    }
}

#[test]
fn clan_deals_online_prices_and_funds() {
    use c6_rules::barbarians::{ClanDeal::*, ClanKind};
    let speed = c6_rules::GameSpeed::Online;
    assert_eq!(ClanKind::Naval.incite(1, speed), 80);
    assert_eq!(ClanKind::Chariot.incite(2, speed), 137);
    assert_eq!(Hire.interval(ClanKind::Naval, speed), 10);
    let (sim, _) = scenario_at_speed(&[PlayerKind::Major, PlayerKind::Barbarian], speed, |w| {
        found(w, A, 2);
        clan(w, 7);
        spawn(w, A, UnitKind::Warrior, 6);
        *w.player_mut(A).unwrap().gold_mut() = 4999;
    });
    let offers = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .clan_offers(plot(7));
    let o = offers.iter().find(|o| o.deal == Bribe).unwrap();
    assert_eq!((o.gold, o.affordable), (50, false));
    assert!(
        sim.validate(
            A,
            &Command::Combat(CombatOrder::ClanDeal {
                camp: plot(7),
                deal: Bribe
            })
        )
        .is_err()
    );
}

#[test]
fn stacked_clan_viewers_share_unit_sight_but_only_the_scout_reports_the_farm() {
    use c6_core::TribeId;
    let r = stock_rules();
    let (mut sim, (scout, city)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
        |w| {
            w.set_active_player(C);
            found(w, A, 20);
            let city = found(w, B, 4);
            w.set_improvement(plot(5), c6_core::ImprovementKind::Farm);
            spawn(w, A, UnitKind::Trader, 5);
            clan(w, 12);
            clan(w, 17);
            let builder = spawn(w, C, UnitKind::Builder, 8);
            w.edit_unit(builder, |u| u.tribe = Some(TribeId::new(0)));
            let scout = spawn(w, C, UnitKind::Scout, 9);
            let spyglass = r
                .promotions
                .iter()
                .find(|p| p.key == "spyglass")
                .unwrap()
                .kind;
            let tribe = TribeId::new(1);
            w.edit_unit(scout, |u| {
                u.tribe = Some(tribe);
                u.promotions.insert(spyglass.index());
            });
            w.edit_tribe(tribe, |t| {
                t.scout = scout;
                t.bribes.push((B, 20));
            });
            (scout, city)
        },
    );
    assert!(
        sim.state()
            .tribes()
            .iter()
            .all(|t| t.incite_targets.is_empty())
    );
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(8),
        }),
    )
    .unwrap();
    let tribes = sim.state().tribes();
    assert_eq!(tribes[0].incite_targets, [(A, 1)]);
    assert_eq!(tribes[1].incite_targets, [(A, 1), (B, 1)]);
    assert_eq!(tribes[1].report.unwrap().city, city);
    assert_eq!(tribes[1].protection(B), 20);
    assert!(tribes[0].report.is_none());
    assert_eq!(sim.state().raid_allowed_turn(B), sim.state().turn() + 9);
}
