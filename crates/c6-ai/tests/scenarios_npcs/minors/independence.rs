use crate::*;
use PlayerKind::*;
use c6_ai::{HeuristicPolicy, MatchRunner, NpcDriver, Policy};
use c6_core::{BuildingKind, CivicKind, ImprovementKind, TechKind, UnitKind};
use c6_rules::Leader;
use c6_sim::{
    MatchConfig,
    progression::{credit_culture, credit_science},
};

fn restore(sim: &Simulator) -> Simulator {
    Simulator::from_snapshot(
        bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
    )
}

// Windows 55, 542139 and 542145. The independent city requests its
// inherited wall, but can still choose a slinger immediately afterwards.
#[test]
fn wall_request_without_masonry_does_not_hold_the_queue() {
    use c6_sim::state::{ProductionItem, QueuePlacement};
    let (mut sim, city) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 1);
        found(w, B, 22);
        w.set_active_player(C);
        found(w, C, 7)
    });
    let walls = ProductionItem::Building(BuildingKind::AncientWalls);
    assert!(c6_sim::economy::can_produce(sim.state(), city, walls).is_err());
    let request = |item| {
        Command::City(CityOrder::Produce {
            city,
            item,
            placement: QueuePlacement::Exclusive,
        })
    };
    sim.execute(C, request(walls)).unwrap();
    assert!(sim.state().cities().get(city).unwrap().queue.is_empty());
    let slinger = ProductionItem::Unit(UnitKind::Slinger);
    sim.execute(C, request(slinger)).unwrap();
    assert_eq!(
        sim.state()
            .cities()
            .get(city)
            .unwrap()
            .active_order()
            .unwrap()
            .item,
        slinger
    );
}

#[test]
fn free_city_receives_old_prices_after_a_saved_era_change_and_snapshots_unbuilt_walls() {
    let (sim, city) = scenario(&[CityState, Major, Major, FreeCities], |w| {
        found(w, A, 21);
        let city = found(w, B, 10);
        found(w, B, 2);
        let rival = found(w, C, 14);
        w.set_city_loyalty(city, 1);
        w.set_city_population(rival, 18);
        w.set_met(B, C);
        w.set_current_tech(B, Some(TechKind::Mining));
        w.set_current_civic(B, Some(CivicKind::CodeOfLaws));
        w.grant_tech(B, TechKind::IronWorking);
        w.grant_tech(B, TechKind::Masonry);
        w.grant_tech(B, TechKind::Castles);
        assert_eq!(credit_science(w, B, 2500), Some(TechKind::Mining));
        assert_eq!(credit_culture(w, B, 2000), Some(CivicKind::CodeOfLaws));
        w.set_world_era(c6_rules::Era::Classical);
        city
    });
    let mut sim = restore(&sim);
    assert_eq!(sim.state().players().slot_count(), 4);
    sim.execute(A, Command::EndTurn).unwrap();
    let s = sim.state();
    let c = s.cities().get(city).unwrap();
    let p = s.players().get(c.owner).unwrap();
    assert_eq!(p.kind, FreeCities);
    assert_eq!(p.tech_progress[TechKind::Mining.index()], 2400);
    assert_eq!(p.civic_progress[CivicKind::CodeOfLaws.index()], 1900);
    assert_eq!(p.lifetime_culture, 1900);
    let f = c.identity.independent.as_ref().unwrap();
    assert_eq!(f.recruits[0], Some(UnitKind::Swordsman));
    assert_eq!(f.walls.len(), 2);
    assert!(f.walls.contains(&BuildingKind::AncientWalls));
    assert!(
        f.roster
            .iter()
            .all(|&id| s.units().get(id).unwrap().kind == UnitKind::Swordsman)
    );
}

#[test]
fn free_city_recruitment_does_not_assign_a_builder_repair_order() {
    for start in [10, 11] {
        let (mut sim, builder) = scenario(&[Major, Major, FreeCities], |w| {
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 10);
            let builder = spawn(w, C, UnitKind::Builder, start);
            w.set_city_identity_independent(
                city,
                Some(Box::new(c6_sim::state::entities::FreeCity {
                    roster: vec![builder],
                    ..Default::default()
                })),
            );
            w.set_improvement(plot(11), ImprovementKind::Farm);
            w.set_improvement_pillaged(plot(11), true);
            w.set_active_player(C);
            builder
        });
        let mut npc = NpcDriver::new();
        for _ in 0..24 {
            let cmd = super::npc_order(&sim, &mut npc);
            if cmd == Command::EndTurn {
                break;
            }
            sim.execute(C, cmd).unwrap();
        }
        assert_eq!(sim.state().units().get(builder).unwrap().plot, plot(start));
        assert!(sim.state().board().is_improvement_pillaged(plot(11)));
    }
}

// Leave combat to the NPCs and answer only mandatory major choices.
struct Orders;
impl Policy for Orders {
    fn choose_command(&mut self, v: &PlayerView<'_>, rng: &mut c6_core::Rng) -> Command {
        if v.iter_obligations().next().is_some() {
            HeuristicPolicy::new().choose_command(v, rng)
        } else {
            Command::EndTurn
        }
    }
}
fn policies() -> Vec<Box<dyn Policy>> {
    vec![Box::new(Orders), Box::new(Orders)]
}

#[test]
fn seeded_duel_free_city_patrols_reinforces_and_rejoins_across_npc_restore() {
    let sim = Simulator::new_stock(MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut runner = c6_ai::stock_heuristic_runner(sim);
    let start = runner.sim.state().turn();
    runner.run_until(start).unwrap();
    let mut state = runner.sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    let cap = w.state().players().get(B).unwrap().capital;
    let center = w.state().cities().get(cap).unwrap().plot;
    let b = w.state().board();
    let site = b
        .geometry()
        .neighborhood(center, 6)
        .find(|&p| {
            b.geometry().distance(center, p) >= 5
                && b.is_passable_land(p)
                && b.owner(p).is_none()
                && b.improvement(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
                && w.state()
                    .cities()
                    .iter()
                    .all(|(_, c)| b.geometry().distance(c.plot, p) >= 4)
        })
        .unwrap();
    let settler = spawn_at(&mut w, A, UnitKind::Settler, site);
    let city = lifecycle::apply_found_city(&mut w, A, settler, site, "Frontier".into());
    w.set_met(A, B);
    w.grant_tech(A, TechKind::IronWorking);
    w.set_city_loyalty(city, 1);
    w.set_city_population(cap, 30);
    c6_sim::visibility::refresh_all(&mut w);
    let mut run = MatchRunner::new(Simulator::from_snapshot(state), policies());
    let mut patrols = Vec::new();
    // A Free City can also pursue an intruder beyond its border. Only
    // the patrol chooses its destination with a Random Direction draw.
    crate::offline::drive(&mut run, start + 6, |_, kind, decision, forced| {
        assert!(!forced);
        if kind == FreeCities
            && decision.has_draws()
            && let Command::Movement(
                MovementOrder::MoveUnit { to, .. }
                | MovementOrder::MoveVia {
                    destination: to, ..
                },
            ) = decision.command()
        {
            patrols.push(*to);
        }
    })
    .unwrap();
    let s = run.sim.state();
    let c = s.cities().get(city).unwrap();
    let free = c.owner;
    assert_eq!(s.players().get(free).unwrap().kind, FreeCities);
    assert!(!patrols.is_empty());
    assert!(
        patrols
            .iter()
            .all(|&p| s.board().city_owner(p) == Some(city))
    );
    let f = c.identity.independent.as_ref().unwrap();
    assert_eq!(f.turns_since_unit, 0);
    assert_eq!(f.recruits[0], Some(UnitKind::Swordsman));
    assert!(c.identity.accumulated.iter().any(|&(p, n)| p == B && n > 0));
    let guards = f.roster.clone();
    let saved = bincode::serialize(&run.snapshot()).unwrap();
    let mut cold = MatchRunner::from_snapshot(bincode::deserialize(&saved).unwrap(), policies());
    for runner in [&mut run, &mut cold] {
        runner.run_until(start + 16).unwrap();
        let s = runner.sim.state();
        let c = s.cities().get(city).unwrap();
        assert_eq!(c.owner, B);
        assert!(c.identity.independent.is_none());
        // DoCityTransferred carries the identities over. The computer
        // clears the outstanding decision without issuing a Keep command.
        assert!(c.identity.rebelled_from.is_none());
        assert!(c.identity.accumulated.iter().any(|&(p, n)| p == B && n > 0));
        assert!(guards.iter().all(|&id| s.units().get(id).is_none()));
        assert!(
            s.players().get(free).unwrap().alive
                && s.players().get(free).unwrap().cities.is_empty()
        );
    }
    assert!(run.snapshot() == cold.snapshot());
}

#[test]
fn free_city_mobilizes_then_releases_the_team_on_missing_siege_enemy() {
    let (mut sim, (home, target)) = scenario(&[Major, Major, FreeCities], |w| {
        let target = found(w, A, 3);
        found(w, B, 21);
        let home = found(w, C, 8);
        // Keep sight of the Free City without offering its marching
        // swordsmen a nearby capture before the city attack node.
        spawn(w, A, UnitKind::Builder, 9);
        let force = c6_sim::state::entities::FreeCity {
            roster: vec![
                spawn(w, C, UnitKind::Swordsman, 4),
                spawn(w, C, UnitKind::Swordsman, 5),
            ],
            walls: vec![BuildingKind::AncientWalls],
            ..Default::default()
        };
        w.set_city_independent(home, Some(Box::new(force)));
        w.set_city_identity_accumulated(home, vec![(A, 100), (B, 200)]);
        w.grant_tech(C, TechKind::Masonry);
        w.record_aggressor(plot(8), A);
        w.set_active_player(B);
        (home, target)
    });
    sim.execute(B, Command::ForceEndTurn).unwrap();
    assert_eq!(
        sim.state()
            .cities()
            .get(home)
            .unwrap()
            .active_order()
            .unwrap()
            .item,
        c6_sim::state::ProductionItem::Building(BuildingKind::AncientWalls)
    );
    let mut ai = NpcDriver::new();
    for step in 0..5 {
        let mut replay = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
        let decision = ai.decide(&sim);
        assert_eq!(decision, replay.decide(&restore(&sim)));
        assert_eq!(ai.state(), replay.state());
        let cmd = decision.command();
        match step {
            0 => assert!(matches!(
                cmd,
                Command::Progression(ProgressionOrder::ChooseTech { .. })
            )),
            1 => assert!(matches!(
                cmd,
                Command::Progression(ProgressionOrder::ChooseCivic { .. })
            )),
            2 => assert!(
                matches!(cmd,Command::Raid(c6_sim::RaidOrder::MobilizeFreeCity{city,units}) if *city==home && units.len()==2)
            ),
            // SetTarget does not populate EnemyPlayer. Siege returns
            // BT_ERROR and the tree is destroyed before concurrent attacks.
            3 => assert_eq!(
                *cmd,
                Command::Raid(c6_sim::RaidOrder::EndRetaliation { city: home })
            ),
            _ => {
                assert_eq!(decision.draw_count(), 1);
                assert!(matches!(
                    cmd,
                    Command::Movement(MovementOrder::MoveTo { .. })
                ));
                assert!(ai.state().seats[C.index()].operations.is_empty());
            }
        }
        sim.execute_decision(C, decision).unwrap();
    }
    let s = sim.state();
    assert!(
        s.cities()
            .get(home)
            .unwrap()
            .identity
            .independent
            .as_ref()
            .unwrap()
            .retaliation
            .as_ref()
            .is_some_and(|r| r.cancelled && r.members.is_empty())
    );
    let c = s.cities().get(target).unwrap();
    assert_eq!(c.hp, c.max_hp);
}

#[test]
fn rejecting_a_rejoin_rebuilds_only_that_garrison_and_keeps_the_other_claim() {
    let (mut sim, (home, guard, other)) = scenario(&[CityState, FreeCities, Major, Major], |w| {
        let rival = PlayerId::new(3);
        found(w, A, 22);
        let home = found(w, B, 10);
        let neighbor = found(w, B, 18);
        w.set_human_difficulty(C, Some(c6_rules::Difficulty::Prince));
        let pressure = found(w, C, 6);
        w.set_city_population(pressure, 20);
        found(w, rival, 14);
        w.set_met(B, C);
        w.set_met(B, rival);
        let guard = spawn(w, B, UnitKind::Warrior, 10);
        let other = spawn(w, B, UnitKind::Warrior, 18);
        for (city, unit) in [(home, guard), (neighbor, other)] {
            w.set_city_identity_independent(
                city,
                Some(Box::new(c6_sim::state::entities::FreeCity {
                    roster: vec![unit],
                    ..Default::default()
                })),
            );
        }
        w.record_aggressor(plot(10), C);
        w.set_city_loyalty(home, 1);
        (home, guard, other)
    });
    sim.execute(A, Command::EndTurn).unwrap();
    assert!(sim.state().units().get(guard).is_none());
    assert!(sim.state().units().get(other).is_some());
    // A second independent city keeps this seat active until its own turn ends.
    assert_eq!(sim.state().active_player(), B);
    sim.execute(B, Command::EndTurn).unwrap();
    let mut sim = restore(&sim);
    sim.execute(
        C,
        Command::City(CityOrder::ResolveCapture {
            city: home,
            disposition: Choice::Reject,
        }),
    )
    .unwrap();
    let c = sim.state().cities().get(home).unwrap();
    assert_eq!(c.owner, B);
    assert!(c.identity.rejected.contains(C.index()));
    assert!(c.identity.accumulated.iter().all(|&(p, _)| p != C));
    assert!(
        c.identity
            .accumulated
            .iter()
            .any(|&(p, n)| p == PlayerId::new(3) && n > 0)
    );
    let f = c.identity.independent.as_ref().unwrap();
    assert!(f.retaliation.is_none());
    assert_eq!((f.roster.len(), f.turns_since_unit), (2, 0));
    assert!(!f.roster.contains(&other));
    assert!(sim.state().units().get(other).is_some());
}

#[test]
fn only_the_last_primary_arrival_can_trigger_the_independent_city_pillage_response() {
    for primary in [false, true] {
        let (sim, (home, target)) = scenario(&[Major, Major, FreeCities], |w| {
            let target = found(w, A, 2);
            found(w, B, 20);
            let home = found(w, C, 10);
            w.set_city_identity_independent(home, Some(Box::default()));
            w.set_improvement(plot(9), ImprovementKind::Farm);
            if primary {
                // A arrives last on layer zero despite having the lowest ID.
                let unit = spawn(w, A, UnitKind::Warrior, 8);
                spawn(w, B, UnitKind::Builder, 9);
                w.move_unit(unit, plot(9));
            }
            spawn(w, B, UnitKind::Trader, 9);
            spawn(w, B, UnitKind::Missionary, 9);
            (home, target)
        });
        let mut saved = restore(&sim).snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = saved.world_mut(&mut context);
        w.damage_improvement(plot(9));
        let incident = w
            .state()
            .cities()
            .get(home)
            .unwrap()
            .identity
            .independent
            .as_ref()
            .unwrap()
            .retaliation
            .as_ref();
        assert_eq!(
            incident.map(|i| (i.attacker, i.city)),
            primary.then_some((A, target))
        );
        if !primary {
            // A non-primary occupant does not consume the one-use trigger.
            w.record_aggressor(plot(10), A);
        }
        let sim = Simulator::from_snapshot(saved);
        let cold = restore(&sim);
        assert_eq!(cold.state(), sim.state());
        let response = cold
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
        assert_eq!(
            (response.attacker, response.city, response.sequence),
            (A, target, 1)
        );
    }
}

#[test]
fn idle_free_city_troops_patrol_their_source_city_including_the_center_occupant() {
    let (mut sim, (home, unit)) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 2);
        found(w, B, 21);
        let home = found(w, C, 10);
        let unit = spawn(w, C, UnitKind::Warrior, 10);
        w.set_city_identity_independent(
            home,
            Some(Box::new(c6_sim::state::entities::FreeCity {
                roster: vec![unit],
                ..Default::default()
            })),
        );
        w.set_active_player(C);
        (home, unit)
    });
    let mut driver = NpcDriver::new();
    for _ in 0..8 {
        let mut replay = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
        );
        let mut expected = sim.state().rng().gameplay;
        let decision = driver.decide(&sim);
        assert_eq!(decision, replay.decide(&restore(&sim)));
        let cmd = decision.command().clone();
        assert_eq!(driver.state(), replay.state());
        assert_eq!(sim.state().rng().gameplay, expected);
        if let Command::Movement(MovementOrder::MoveUnit { unit: id, to }) = cmd {
            assert_eq!(id, unit);
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            let mut q = v.spatial_queries(Default::default());
            let choices = q
                .planning_reach(unit)
                .iter()
                .filter(|p| {
                    p.turn == 0 && p.plot != plot(10) && v.visible_owning_city(p.plot) == Some(home)
                })
                .map(|p| p.plot)
                .collect::<Vec<_>>();
            assert_eq!(choices.len(), 6);
            assert_eq!(to, choices[expected.draw_index(choices.len())]);
            assert_eq!(decision.draw_count(), 1);
            assert!(driver.state().seats[C.index()].operations.is_empty());
            sim.execute_decision(C, decision).unwrap();
            let finish = driver.decide(&sim);
            assert!(!finish.has_draws());
            assert_eq!(
                *finish.command(),
                Command::Movement(MovementOrder::FinishMoves { unit })
            );
            sim.execute_decision(C, finish).unwrap();
            assert_eq!(sim.state().rng().gameplay, expected);
            return;
        }
        assert_ne!(cmd, Command::EndTurn);
        sim.execute_decision(C, decision).unwrap();
    }
    panic!("no patrol");
}

#[test]
fn free_city_research_orders_survive_the_last_transfer_and_restore() {
    for transfer in [false, true] {
        let (mut sim, home) = scenario(&[CityState, FreeCities, Major, Major], |w| {
            found(w, A, 21);
            let pressure = found(w, C, 6);
            found(w, PlayerId::new(3), 17);
            if !transfer {
                return None;
            }
            let home = found(w, B, 10);
            w.set_city_population(pressure, 25);
            w.set_met(B, C);
            w.set_city_loyalty(home, 1);
            w.set_current_tech(B, Some(TechKind::Mining));
            w.set_civic_queue(B, &[CivicKind::CodeOfLaws, CivicKind::CodeOfLaws]);
            w.set_science_overflow(B, 2500);
            w.set_culture_overflow(B, 2000);
            Some(home)
        });
        sim.execute(A, Command::EndTurn).unwrap();
        let s = sim.state();
        let p = s.players().get(B).unwrap();
        assert!(p.cities.is_empty() && p.units.is_empty());
        assert!(p.research_reports.is_empty());
        if let Some(city) = home {
            // Both completions choose successors at the grant. With no
            // units or cities left, this seat needs no controller action.
            assert_eq!(s.active_player(), C);
            assert_eq!(s.cities().get(city).unwrap().owner, C);
            assert!(p.has_tech(TechKind::Mining) && p.has_civic(CivicKind::CodeOfLaws));
            assert!(p.current_civic.is_some() && p.current_tech.is_some());
            assert!(s.pending_capture().is_none());
            // The transfer happened during B's activation. C clears the
            // unhandled decision at the end of its own turn.
            assert_eq!(s.cities().get(city).unwrap().identity.rebelled_from, Some(B));
            let mut restored = restore(&sim);
            assert_eq!(restored.state(), s);
            restored.execute(C, Command::ForceEndTurn).unwrap();
            let c = restored.state().cities().get(city).unwrap();
            assert_eq!(c.owner, C);
            assert!(c.identity.rebelled_from.is_none());
            continue;
        }
        assert_eq!(s.active_player(), B);
        assert!(p.current_civic.is_none() && p.current_tech.is_none());
        let banks = (p.science_overflow_precise(), p.culture_overflow_precise());
        let mut npc = NpcDriver::new();
        for science in [true, false] {
            let mut cold = restore(&sim);
            let mut other = NpcDriver::from_state(
                bincode::deserialize(&bincode::serialize(npc.state()).unwrap()).unwrap(),
            );
            let decision = npc.decide(&sim);
            assert_eq!(decision, other.decide(&cold));
            match decision.command() {
                Command::Progression(ProgressionOrder::ChooseTech { .. }) if science => (),
                Command::Progression(ProgressionOrder::ChooseCivic { .. }) if !science => (),
                cmd => panic!("unexpected research order {cmd:?}"),
            }
            cold.execute_decision(B, decision.clone()).unwrap();
            sim.execute_decision(B, decision).unwrap();
            assert_eq!(sim.state(), cold.state());
            assert_eq!(npc.state(), other.state());
        }
        let p = sim.state().players().get(B).unwrap();
        let queues = (p.current_tech.unwrap(), p.current_civic.unwrap());
        assert_eq!(
            (p.science_overflow_precise(), p.culture_overflow_precise()),
            banks
        );
        let end = npc.decide(&sim);
        assert_eq!(end.command(), &Command::EndTurn);
        sim.execute_decision(B, end).unwrap();
        assert_eq!(sim.state().active_player(), C);
        let p = sim.state().players().get(B).unwrap();
        assert!(p.research_reports.is_empty());
        assert!(p.tech_queue().eq([queues.0]) && p.civic_queue().eq([queues.1]));
        assert!(sim.state().pending_capture().is_none());
    }
}

#[test]
fn free_city_prioritizes_inherited_walls_then_queues_ordinary_builds_after_research() {
    use c6_sim::state::{ProductionItem::Building, entities::FreeCity};
    let (mut sim, (old, new)) = scenario(&[Major, Major, FreeCities], |w| {
        found(w, A, 1);
        found(w, B, 22);
        let new = found(w, C, 7);
        let old = found(w, C, 15);
        w.set_active_player(B);
        // GOTM 228 has a prior Crossbowman and the City Center
        // production resolution. Newly created Free Cities start
        // without a trained unit, which changes the competing unit bid.
        w.grant_tech(C, TechKind::Castles);
        w.set_era(C, c6_rules::Era::Modern);
        w.set_highest_melee_strength(C, 30);
        w.set_highest_ranged_strength(C, 40);

        w.add_congress_resolution(c6_sim::state::congress::Resolution {
            target: c6_sim::state::congress::Target::District(c6_core::DistrictKind::CityCenter),
            support: true,
        });
        w.set_war(A, C, true);
        w.set_war(B, C, true);
        for id in [old, new] {
            let center = w.state().cities().get(id).unwrap().plot;
            w.set_terrain(center, Terrain::Plains, true);
            for p in w.state().cities().get(id).unwrap().territory.clone() {
                w.set_terrain(p, Terrain::Plains, true);
            }
            w.add_city_building(id, BuildingKind::AncientWalls);
            w.add_city_building(id, BuildingKind::Granary);
            w.set_city_population(id, 4);
            w.set_city_independent(
                id,
                Some(Box::new(FreeCity {
                    walls: if id == old {
                        vec![BuildingKind::MedievalWalls]
                    } else {
                        vec![]
                    },
                    ..Default::default()
                })),
            );
            if id == new {
                w.set_city_inherited_urban_defenses(id, 400);
            }
            let walls = if id == old { 100 } else { 400 };
            w.set_city_walls(id, walls, walls);
        }
        (old, new)
    });
    sim.execute(B, Command::ForceEndTurn).unwrap();
    let cities = sim.state().cities();
    assert_eq!(
        cities.get(old).unwrap().active_order().unwrap().item,
        Building(BuildingKind::MedievalWalls)
    );
    assert!(cities.get(new).unwrap().queue.is_empty());
    let mut ai = NpcDriver::new();
    let mut builds = Vec::new();
    let mut research = false;
    for _ in 0..18 {
        let decision = ai.decide(&sim);
        match *decision.command() {
            Command::City(CityOrder::Produce {
                placement: c6_sim::state::QueuePlacement::Replace(0),
                city,
                item,
            }) => {
                builds.push((city, item, research));
            }
            Command::Progression(_) => research = true,
            Command::EndTurn => break,
            _ => {}
        }
        sim.execute_decision(C, decision).unwrap();
        sim = restore(&sim);
        ai = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
    }
    assert_eq!(builds, [(new, Building(BuildingKind::MedievalWalls), true)]);
}
