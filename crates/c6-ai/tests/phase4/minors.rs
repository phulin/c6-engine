use super::*;
use c6_core::{BuildingKind, TechKind, UnitKind};
use c6_sim::diplomacy::levy;
use c6_sim::{CityOrder, CombatOrder, DiplomacyOrder, MovementOrder, RaidOrder};

#[test]
fn levy_replaces_ids_and_returns_survivors_after_thirty_turns_or_lost_suzerainty() {
    let (mut sim, (warrior, archer, builder)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            for (id, x) in [(A, 2), (B, 10), (C, 19)] {
                found(w, id, x);
            }
            w.set_met(A, C);
            w.add_envoys(A, C, 3);
            w.set_gold(A, 20000);
            (
                spawn(w, C, UnitKind::Warrior, 18),
                spawn(w, C, UnitKind::Archer, 17),
                spawn(w, C, UnitKind::Builder, 20),
            )
        },
    );
    let price = c6_sim::diplomacy::levy::cost(sim.state(), A, C).unwrap();
    assert_eq!(c6_sim::diplomacy::levy::cost(sim.state(), B, C), None);
    assert_eq!(
        price,
        100 * i64::from(
            sim.rules().unit(UnitKind::Warrior).cost + sim.rules().unit(UnitKind::Archer).cost
        )
    );
    sim.execute(
        A,
        Command::Diplomacy(DiplomacyOrder::Levy { city_state: C }),
    )
    .unwrap();
    assert!(
        sim.execute(
            A,
            Command::Diplomacy(DiplomacyOrder::Levy { city_state: C })
        )
        .is_err()
    );
    assert_eq!(sim.state().players().get(A).unwrap().gold, 20000 - price);
    assert!(
        sim.state().units().get(warrior).is_none() && sim.state().units().get(archer).is_none()
    );
    let levy = &sim.state().diplomacy().levies()[0];
    let [warrior, archer]: [UnitId; 2] = levy.units.as_slice().try_into().unwrap();
    assert_eq!(sim.state().units().get(warrior).unwrap().owner, A);
    assert_eq!(sim.state().units().get(builder).unwrap().owner, C);
    for mode in 0..3 {
        let mut state: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let turn = state.turn();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.remove_unit(archer);
        w.set_turn(turn + 29);
        levy::settle(&mut w);
        assert_eq!(w.state().units().get(warrior).unwrap().owner, A);
        match mode {
            0 => w.set_turn(turn + 30),
            1 => w.add_envoys(B, C, 3),
            _ => w.set_war(A, C, true),
        }
        levy::settle(&mut w);
        assert!(state.units().get(warrior).is_none());
        let returned = *state.players().get(C).unwrap().units.last().unwrap();
        assert_eq!(state.units().get(returned).unwrap().kind, UnitKind::Warrior);
        assert_eq!(state.captured_from(returned), None);
        assert!(state.units().get(archer).is_none());
        assert!(state.diplomacy().levies().is_empty());
    }
}

#[test]
fn barbarian_report_must_reach_home_before_guard_raids() {
    use c6_ai::{NpcDriver, npc::TacticalOrder};
    use c6_rules::barbarians::{TribeKind, TribeName};
    let (mut sim, (tribe, guard, scout, city, extra, ranged)) = scenario(BARBS, |w| {
        let city = found(w, A, 3);
        found(w, B, 21);
        w.place_camp(plot(11), 1);
        let tribe = w
            .start_tribe(
                plot(11),
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        let guard = spawn(w, C, UnitKind::Warrior, 11);
        let extra = spawn(w, C, UnitKind::Warrior, 12);
        let ranged = spawn(w, C, UnitKind::Archer, 13);
        let scout = spawn(w, C, UnitKind::Scout, 6);
        w.set_tribe_scout(tribe, scout);
        w.set_tribe_boldness(tribe, 10);
        for uid in [guard, scout, extra, ranged] {
            w.set_unit_tribe(uid, Some(tribe));
        }
        w.set_active_player(C);
        (tribe, guard, scout, city, extra, ranged)
    });
    assert!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .own_tribes()
            .next()
            .is_none()
    );
    assert!(sim.state().tribes()[0].report.is_none());
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(5),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().tribes()[0].report.unwrap().city, city);
    assert!(
        sim.validate(C, &Command::Raid(RaidOrder::DeliverScoutReport { scout }))
            .is_err()
    );
    let mut ai = NpcDriver::new();
    npc_order(&sim, &mut ai);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(
        matches!(TacticalOrder::for_unit(&v,&[],scout),Some(TacticalOrder::Scout{report:Some((id,_)),..}) if id==city)
    );
    assert!(sim.state().tribes()[0].expedition.is_none());
    for survive in [false, true] {
        let mut ai = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
        let mut state: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_turn(2);
        if survive {
            w.move_unit(scout, plot(10));
        } else {
            w.remove_unit(scout);
        }
        c6_sim::visibility::refresh_all(&mut w);
        let mut sim = Simulator::from_snapshot(state);
        assert!(
            !PlayerView::from_simulator(&sim, C)
                .unwrap()
                .is_visible(plot(3))
        );
        let decision = ai.decide(&sim);
        let cmd = decision.command().clone();
        if survive {
            assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
            sim.execute_decision(C, decision).unwrap();
            let decision = ai.decide(&sim);
            let cmd = decision.command().clone();
            assert_eq!(
                cmd,
                Command::Raid(RaidOrder::MusterRaid {
                    tribe,
                    recruits: vec![guard, extra, ranged]
                })
            );
            sim.execute_decision(C, decision).unwrap();
            assert!(sim.state().tribes()[0].muster.is_none());
            assert!(sim.state().tribes()[0].delivered.is_empty());
        } else {
            // The death callback loses the scout, not the tree slot.
            let tribe = &sim.state().tribes()[0];
            assert!(tribe.scout.is_none());
            assert!(!tribe.can_report());
            assert!(!matches!(
                cmd,
                Command::Raid(RaidOrder::DeliverScoutReport { .. })
                    | Command::Raid(RaidOrder::MusterRaid { .. })
            ));
        }
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let raiding = matches!(TacticalOrder::for_unit(&v,&[],guard),Some(TacticalOrder::RaidCity{target_city,units,..}) if target_city==city && units.contains(&guard));
        assert_eq!(raiding, survive);
    }
}

fn npc_order(sim: &Simulator, ai: &mut c6_ai::NpcDriver) -> Command {
    let view = PlayerView::from_simulator(sim, C).unwrap();
    let decision = ai.decide_from_view(&view);
    assert!(!decision.has_draws(), "{decision:?}");
    decision.command().clone()
}

const BARBS: &[PlayerKind] = &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian];

#[test]
fn ranged_guard_moves_into_range_then_fires_after_a_checkpoint() {
    let (mut sim, archer) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(10), 1);
        spawn(w, A, UnitKind::Warrior, 8);
        spawn(w, C, UnitKind::Settler, 10);
        w.set_active_player(C);
        spawn(w, C, UnitKind::Archer, 11)
    });
    let mut ai = c6_ai::NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert!(matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==archer));
    sim.execute(C, cmd).unwrap();
    let mut restored = c6_ai::NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
    );
    let cmd = npc_order(&sim, &mut restored);
    assert_eq!(cmd, npc_order(&sim, &mut ai));
    assert!(
        matches!(cmd,Command::Combat(CombatOrder::Attack{attacker,mode:AttackMode::Ranged,..}) if attacker==archer),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn ranged_fire_precedes_melee_even_if_the_warrior_spawned_first() {
    let (mut sim, (warrior, archer)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.place_camp(plot(10), 1);
        spawn(w, A, UnitKind::Warrior, 8);
        w.set_active_player(C);
        (
            spawn(w, C, UnitKind::Warrior, 9),
            spawn(w, C, UnitKind::Archer, 10),
        )
    });
    let mut ai = c6_ai::NpcDriver::new();
    // ExecuteAttack positions the whole team before the weapon passes.
    // An archer occupying a camp without UNITAI_DEFENDER is mobile.
    for unit in [warrior, archer] {
        let cmd = npc_order(&sim, &mut ai);
        assert!(
            matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit:id,..}) if id==unit),
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
    }
    assert_eq!(sim.state().units().get(archer).unwrap().plot, plot(9));
    for expected in [archer, warrior] {
        let cmd = npc_order(&sim, &mut ai);
        assert!(
            match cmd {
                Command::Combat(CombatOrder::Attack {
                    attacker,
                    mode: AttackMode::Ranged,
                    ..
                }) => attacker == archer && expected == archer,
                Command::Movement(MovementOrder::AttackMove { unit, destination }) =>
                    unit == warrior && expected == warrior && destination == plot(8),
                _ => false,
            },
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn only_the_designated_guard_holds_a_camp_during_a_lethal_exchange() {
    use c6_rules::barbarians::{TribeKind, TribeName};
    for designated in [true, false] {
        let (sim, unit) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            w.place_camp(plot(10), 1);
            let tribe = w
                .start_tribe(
                    plot(10),
                    TribeName {
                        kind: TribeKind::Melee,
                        number: 1,
                    },
                )
                .unwrap();
            spawn(w, A, UnitKind::Warrior, 9);
            w.set_active_player(C);
            let unit = spawn(w, C, UnitKind::Warrior, 10);
            w.set_unit_tribe(unit, Some(tribe));
            if designated {
                w.set_tribe_defender(tribe, unit);
            }
            w.set_unit_hp(unit, 5);
            unit
        });
        let cmd = npc_order(&sim, &mut c6_ai::NpcDriver::new());
        if designated {
            assert_eq!(cmd, Command::Movement(MovementOrder::FortifyUnit { unit }));
        } else {
            // A mobile fighter can leave camp, including for a High attack.
            assert!(
                matches!(cmd, Command::Movement(MovementOrder::MoveVia {unit:id,destination,..} | MovementOrder::MoveTo {unit:id,destination} | MovementOrder::MoveUnit {unit:id, to:destination}| MovementOrder::AttackMove{unit:id,destination}) if id==unit && destination!=plot(10)),
                "{cmd:?}"
            );
        }
    }
}

fn attach_expedition(
    sim: &mut Simulator,
    city: CityId,
    target: PlotId,
    units: Vec<UnitId>,
    assault: bool,
) {
    use c6_rules::barbarians::{TribeKind, TribeName};
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    let owner = w.state().cities().get(city).unwrap().owner;
    w.place_camp(plot(17), 1);
    let tribe = w
        .start_tribe(
            plot(17),
            TribeName {
                kind: TribeKind::Melee,
                number: 1,
            },
        )
        .unwrap();
    for &id in &units {
        w.set_unit_tribe(id, Some(tribe));
    }
    w.launch_tribe_expedition(
        tribe,
        c6_sim::state::ScoutReport {
            city,
            plot: target,
            owner,
            difficulty: c6_rules::Difficulty::Prince,
        },
        assault,
        units,
        c6_sim::state::ExpeditionProgress::AtTarget { since: 1 },
    );
    *sim = Simulator::from_snapshot(s);
}

#[test]
fn raid_matches_the_assigned_city_by_owner_local_id() {
    let (sim, (a, b, unit)) = scenario(BARBS, |w| {
        let a = found(w, A, 3);
        let b = found(w, B, 21);
        w.set_improvement(plot(4), c6_core::ImprovementKind::Farm);
        w.set_active_player(C);
        (a, b, spawn(w, C, UnitKind::Warrior, 4))
    });
    for (target_city, target_plot) in [(a, plot(3)), (b, plot(21))] {
        let mut game = Simulator::from_snapshot(sim.snapshot());
        attach_expedition(&mut game, target_city, target_plot, vec![unit], false);
        let cmd = npc_order(&game, &mut c6_ai::NpcDriver::new());
        assert_eq!(cmd, Command::Combat(CombatOrder::Pillage { unit }));
    }
}

#[test]
fn city_state_reinforcement_returns_to_garrison_over_two_steps() {
    let (mut sim, guard) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 21);
            found(w, C, 10);
            w.set_active_player(C);
            w.set_war(A, C, true);
            spawn(w, A, UnitKind::Catapult, 8);
            spawn(w, C, UnitKind::Warrior, 12)
        },
    );
    let mut ai = c6_ai::NpcDriver::new();
    for _ in 0..8 {
        let cmd = npc_order(&sim, &mut ai);
        if matches!(cmd, Command::EndTurn) {
            break;
        }
        sim.execute(C, cmd).unwrap();
    }
    assert_eq!(sim.state().units().get(guard).unwrap().plot, plot(10));
}

#[test]
fn defensive_threat_projection_refreshes_spent_enemy_movement_only_in_preview() {
    let (sim, enemy) = scenario(BARBS, |w| {
        spawn(w, C, UnitKind::Builder, 10);
        let enemy = spawn(w, A, UnitKind::Warrior, 8);
        w.set_unit_movement(enemy, MovementPoints::ZERO);
        w.set_unit_attacks_remaining(enemy, 0);
        w.set_unit_has_moved(enemy, true);
        enemy
    });
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = view.spatial_queries(Default::default());
    assert_eq!(q.danger()[plot(10).index()], 0);
    assert_eq!(q.next_turn_danger()[plot(10).index()], 1);
    assert_eq!(q.danger()[plot(10).index()], 0);
    assert_eq!(
        sim.state().units().get(enemy).unwrap().movement,
        MovementPoints::ZERO
    );
}

#[test]
fn barbarian_research_is_adopted_on_activation_without_unlocking_embarkation() {
    let (mut sim, unit) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
        |w| {
            spawn(w, A, UnitKind::Settler, 2);
            spawn(w, B, UnitKind::Settler, 21);
            w.set_terrain(plot(11), c6_rules::Terrain::Coast, false);
            w.grant_tech(A, TechKind::Archery);
            spawn(w, C, UnitKind::Warrior, 10)
        },
    );
    sim.execute(A, Command::EndTurn).unwrap();
    assert!(
        !sim.state()
            .players()
            .get(C)
            .unwrap()
            .has_tech(TechKind::Archery)
    );
    sim.execute(B, Command::EndTurn).unwrap();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.player().has_tech(TechKind::Archery));
    assert!(v.player().has_tech(TechKind::Shipbuilding));
    assert!(!v.iter_legal_step_moves(unit).any(|p| p == plot(11)));
    // TurnManager samples player era before the first Shipbuilding grant.
    assert_eq!(v.player().era, c6_rules::Era::Ancient);
    let mut resumed = Simulator::from_snapshot(sim.snapshot());
    for game in [&mut sim, &mut resumed] {
        for actor in [C, A, B] {
            game.execute(actor, Command::ForceEndTurn).unwrap();
        }
        assert_eq!(
            game.state().players().get(C).unwrap().era,
            c6_rules::Era::Classical
        );
    }
    assert_eq!(sim.state(), resumed.state());
}

#[test]
fn clearing_a_camp_uses_the_destination_and_only_friendly_cities_through_medieval() {
    use c6_rules::Era;
    for (x, era, points) in [
        (8, Era::Medieval, 3),
        (9, Era::Ancient, 2),
        (8, Era::Renaissance, 0),
    ] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 13);
            w.set_world_era(era);
            w.place_camp(plot(x), 1);
            spawn(w, A, UnitKind::Warrior, x - 1)
        });
        sim.execute(
            A,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) }),
        )
        .unwrap();
        assert_eq!(sim.state().players().get(A).unwrap().ages.era_score, points);
    }
}

#[test]
fn non_major_attackers_cannot_reduce_an_original_major_capital_below_one() {
    for kind in [
        PlayerKind::Barbarian,
        PlayerKind::CityState,
        PlayerKind::FreeCities,
    ] {
        for (unit, mode) in [
            (UnitKind::Warrior, AttackMode::Melee),
            (UnitKind::Archer, AttackMode::Ranged),
        ] {
            // A major ranged strike can leave the garrison at zero.
            for hp in [0, 1, 2] {
                let (mut sim, (city, u)) =
                    scenario(&[kind, PlayerKind::Major, PlayerKind::Major], |w| {
                        if kind != PlayerKind::Barbarian {
                            found(w, A, 2);
                        }
                        let city = found(w, B, 8);
                        found(w, C, 17);
                        w.set_war(A, B, true);
                        w.set_city_hp(city, hp);
                        (city, spawn(w, A, unit, 7))
                    });
                let v = PlayerView::from_simulator(&sim, A).unwrap();
                let attack = v
                    .iter_legal_attacks(u)
                    .find(|a| a.mode == mode && a.target_plot == plot(8))
                    .unwrap();
                assert_eq!(attack.forecast.defender_damage, i32::from(hp) - 1);
                sim.execute(
                    A,
                    Command::Combat(CombatOrder::Attack {
                        attacker: u,
                        plot: plot(8),
                        mode,
                    }),
                )
                .unwrap();
                let c = sim.state().cities().get(city).unwrap();
                assert_eq!((c.owner, c.hp), (B, 1));
                assert_eq!(sim.state().units().get(u).unwrap().plot, plot(7));
                assert!(sim.state().pending_capture().is_none());
                if mode == AttackMode::Melee && kind != PlayerKind::Barbarian {
                    assert_eq!(sim.state().units().get(u).unwrap().xp, 10);
                }
            }
        }
    }
}

#[test]
fn non_major_conquests_destroy_immediately_and_only_land_attackers_advance() {
    for kind in [
        PlayerKind::Barbarian,
        PlayerKind::CityState,
        PlayerKind::FreeCities,
    ] {
        for sea in [false, true] {
            let (mut sim, (city, u)) =
                scenario(&[kind, PlayerKind::Major, PlayerKind::Major], |w| {
                    if kind != PlayerKind::Barbarian {
                        found(w, A, 2);
                    }
                    found(w, B, 14);
                    found(w, C, 21);
                    let city = found(w, B, 8);
                    w.set_war(A, B, true);
                    w.set_city_hp(city, 1);
                    if sea {
                        w.set_terrain(plot(7), Terrain::Coast, false);
                    }
                    (
                        city,
                        spawn(
                            w,
                            A,
                            if sea {
                                UnitKind::Galley
                            } else {
                                UnitKind::Warrior
                            },
                            7,
                        ),
                    )
                });
            sim.execute(
                A,
                Command::Combat(CombatOrder::Attack {
                    attacker: u,
                    plot: plot(8),
                    mode: AttackMode::Melee,
                }),
            )
            .unwrap();
            assert!(sim.state().cities().get(city).is_none());
            assert!(sim.state().board().owner(plot(8)).is_none());
            assert!(sim.state().board().district(plot(8)).is_none());
            assert!(sim.state().pending_capture().is_none());
            assert_eq!(
                sim.state().units().get(u).unwrap().plot,
                plot(if sea { 7 } else { 8 })
            );
        }
    }
}

#[test]
fn non_major_protection_uses_founder_predecessor_and_defenders_alliances() {
    use c6_sim::state::diplomacy::{Deal, Terms};
    for (founder, previous) in [(A, B), (B, A), (C, B), (B, C)] {
        let (mut sim, (city, unit)) = scenario(
            &[PlayerKind::CityState, PlayerKind::Major, PlayerKind::Major],
            |w| {
                found(w, A, 2);
                found(w, B, 14);
                found(w, C, 21);
                let city = found(w, B, 8);
                w.set_city_hp(city, 0);
                w.set_city_original_owner(city, founder);
                w.set_city_occupied(city, previous != B);
                w.set_city_owner_before_occupation(city, Some(previous));
                w.set_met(B, C);
                w.add_deal(Deal {
                    from: B,
                    to: C,
                    active: true,
                    expires: 31,
                    terms: Terms {
                        alliance: Some(c6_rules::Alliance::Cultural),
                        ..Default::default()
                    },
                });
                w.set_war(A, B, true);
                (city, spawn(w, A, UnitKind::Warrior, 7))
            },
        );
        attack(&mut sim, unit, 8);
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!((c.owner, c.hp), (B, 1));
        assert_eq!(c.owner_before_occupation, Some(previous));
        assert!(sim.state().pending_capture().is_none());
    }
}

#[test]
fn barbarian_destruction_of_a_last_minor_capital_ends_the_seat_even_with_a_settler() {
    let (mut sim, (city, settler, unit)) = scenario(
        &[
            PlayerKind::Barbarian,
            PlayerKind::CityState,
            PlayerKind::Major,
            PlayerKind::Major,
        ],
        |w| {
            let city = found(w, B, 8);
            found(w, C, 14);
            found(w, PlayerId::new(3), 21);
            let settler = spawn(w, B, UnitKind::Settler, 10);
            w.set_city_hp(city, 1);
            w.set_war(A, B, true);
            (city, settler, spawn(w, A, UnitKind::Warrior, 7))
        },
    );
    attack(&mut sim, unit, 8);
    let s = sim.state();
    assert!(s.cities().get(city).is_none());
    assert!(s.units().get(settler).is_none());
    assert!(!s.players().get(B).unwrap().alive);
    assert!(s.players().get(A).unwrap().cities.is_empty());
    assert!(s.pending_capture().is_none());
}

#[test]
fn destroying_a_replacement_capital_does_not_transfer_it_or_relocate_the_palace() {
    let (mut sim, (second, third, unit)) = scenario(
        &[PlayerKind::Barbarian, PlayerKind::Major, PlayerKind::Major],
        |w| {
            let original = found(w, B, 14);
            found(w, C, 21);
            let second = found(w, B, 8);
            let third = found(w, B, 2);
            w.transfer_city(original, C);
            assert_eq!(w.state().players().get(B).unwrap().capital, second);
            w.add_city_building(second, BuildingKind::Palace);
            w.set_city_hp(second, 1);
            w.set_war(A, B, true);
            (second, third, spawn(w, A, UnitKind::Warrior, 7))
        },
    );
    attack(&mut sim, unit, 8);
    let s = sim.state();
    assert!(s.cities().get(second).is_none());
    let player = s.players().get(B).unwrap();
    assert!(player.alive);
    assert_eq!(player.cities.as_slice(), &[third]);
    assert_eq!(player.capital, CityId::NONE);
    assert!(
        !s.cities()
            .get(third)
            .unwrap()
            .has_building(BuildingKind::Palace)
    );
    assert!(s.pending_capture().is_none());
}

#[test]
fn occupation_predecessor_survives_wartime_recapture_and_peace_ends_occupation() {
    let (mut sim, (city, u)) = scenario(&[PlayerKind::Major; 3], |w| {
        found(w, A, 2);
        found(w, B, 14);
        let city = found(w, C, 8);
        found(w, C, 21);
        w.transfer_city(city, B);
        w.set_city_is_original_capital(city, false);
        w.set_city_hp(city, 1);
        w.set_city_occupied(city, true);
        w.set_city_owner_before_occupation(city, Some(C));
        w.set_war(A, B, true);
        w.set_war(A, C, true);
        (city, spawn(w, A, UnitKind::Warrior, 7))
    });
    attack(&mut sim, u, 8);
    sim.execute(
        A,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    )
    .unwrap();
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    c6_sim::diplomacy::apply_make_peace(&mut w, A, B);
    let c = w.state().cities().get(city).unwrap();
    assert!(c.occupied);
    assert_eq!(c.owner_before_occupation, Some(C));
    c6_sim::diplomacy::apply_make_peace(&mut w, A, C);
    assert!(!w.state().cities().get(city).unwrap().occupied);
}

#[test]
fn stationary_npc_needs_a_new_activation_to_plan_against_a_new_target() {
    let mut ai = c6_ai::NpcDriver::new();
    let (sim, guard) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        w.place_camp(plot(11), 1);
        let guard = spawn(w, C, UnitKind::Archer, 11);
        w.set_unit_orders(
            guard,
            UnitOrders::active(c6_sim::state::UnitOperation::Fortify),
        );
        spawn(w, C, UnitKind::Warrior, 15);
        guard
    });
    let _ = npc_order(&sim, &mut ai);
    let mut state = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    spawn(&mut state.world_mut(&mut context), A, UnitKind::Warrior, 9);
    c6_sim::visibility::refresh_all(&mut state.world_mut(&mut context));
    let sim = Simulator::from_snapshot(state);
    let mut fresh = c6_ai::NpcDriver::from_state(ai.state().clone());
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(cmd, npc_order(&sim, &mut fresh));
    let fire = Command::Combat(CombatOrder::Attack {
        attacker: guard,
        mode: AttackMode::Ranged,
        plot: plot(9),
    });
    sim.validate(C, &fire).unwrap();
    assert_ne!(cmd, fire);
    let mut state = sim.snapshot();
    state
        .world_mut(&mut context)
        .set_turn(sim.state().turn() + 1);
    let sim = Simulator::from_snapshot(state);
    assert_eq!(npc_order(&sim, &mut ai), fire);
}

#[path = "minors/levies.rs"]
mod levies;

#[path = "minors/attacks.rs"]
mod attacks;

#[path = "minors/field.rs"]
mod field;
#[path = "minors/homeland.rs"]
mod homeland;
#[path = "minors/positioning.rs"]
mod positioning;

#[path = "minors/dispatch.rs"]
mod dispatch;

#[path = "minors/research.rs"]
mod research;

#[path = "minors/homeland_recruitment.rs"]
mod homeland_recruitment;
#[path = "minors/promotions.rs"]
mod promotions;

#[path = "minors/independence.rs"]
mod independence;

#[path = "minors/defense.rs"]
mod defense;

#[path = "minors/protection.rs"]
mod protection;
#[path = "minors/standing.rs"]
mod standing;

#[path = "minors/city_events.rs"]
mod city_events;

#[path = "minors/rendezvous.rs"]
mod rendezvous;
