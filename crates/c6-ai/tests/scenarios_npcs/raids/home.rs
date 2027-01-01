use super::*;
use c6_ai::npc::TacticalOrder;
use c6_core::{ImprovementKind, UnitKind};
fn target(city: CityId) -> ScoutReport {
    ScoutReport {
        city,
        plot: plot(3),
        owner: A,
        difficulty: Difficulty::Prince,
    }
}
fn restore(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

#[test]
fn threatened_reporter_shelters_at_quarter_damage_before_delivery() {
    for hp in [75, 76] {
        let (mut sim, scout) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 22);
            let (t, scout) = camp(w, 14, 13);
            spawn(w, A, UnitKind::Warrior, 12);
            w.set_unit_hp(scout, hp);
            w.set_tribe_report(t, Some(target(city)));
            scout
        });
        let mut ai = NpcDriver::new();
        let cmd = choose(&sim, &mut ai);
        if hp == 76 {
            assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
            continue;
        }
        assert_eq!(cmd, Command::Raid(RaidOrder::ReturnScout { scout }));
        sim.execute(C, cmd).unwrap();
        let cmd = choose(&sim, &mut ai);
        assert!(
            matches!(cmd,Command::Movement(MovementOrder::MoveVia{unit,..}|MovementOrder::MoveUnit{unit,..}) if unit==scout),
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().tribes()[0].report.is_some());
        // ProtectUnit already chose this scout. A lost report does not
        // cancel the remaining fortify and finish requests.
        for cancelled in [true, false] {
            let mut state = sim.snapshot();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            let tribe = w.state().units().get(scout).unwrap().tribe.unwrap();
            w.set_unit_movement(scout, MovementPoints::ONE);
            if cancelled {
                w.set_tribe_report(tribe, None);
            }
            let mut branch = resume(state);
            let mut next = restore(&ai);
            let cmd = choose(&branch, &mut next);
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::FortifyUnit { unit: scout })
            );
            branch.execute(C, cmd).unwrap();
            assert_eq!(
                choose(&branch, &mut restore(&next)),
                Command::Movement(MovementOrder::FinishMoves { unit: scout })
            );
        }
        let mut restored = restore(&ai);
        let next = choose(&sim, &mut ai);
        assert_eq!(choose(&resume(sim.snapshot()), &mut restored), next);
        assert_eq!(ai.state(), restored.state());
        if !sim.state().units().get(scout).unwrap().movement.is_zero() {
            assert_eq!(
                next,
                Command::Movement(MovementOrder::FortifyUnit { unit: scout })
            );
        }
    }
}

#[test]
fn sea_messenger_rejects_a_visible_land_camp_before_selecting_a_coastal_station() {
    let (mut sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        for x in 10..13 {
            w.set_terrain(plot(x), Terrain::Coast, false)
        }
        w.place_camp(plot(13), 1);
        let t = w
            .start_tribe(
                plot(13),
                TribeName {
                    kind: TribeKind::Naval,
                    number: 1,
                },
            )
            .unwrap();
        let scout = spawn(w, C, UnitKind::Galley, 10);
        let guard = spawn(w, C, UnitKind::Spearman, 13);
        w.set_unit_tribe(scout, Some(t));
        w.set_unit_tribe(guard, Some(t));
        w.set_tribe_defender(t, guard);
        w.set_tribe_scout(t, scout);
        w.set_tribe_report(t, Some(target(city)));
        w.set_raid_cooldown(A, 13);
        scout
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(cmd, Command::Raid(RaidOrder::AbandonScoutReport { scout }));
    sim.execute(C, cmd.clone()).unwrap();
    let tribe = &sim.state().tribes()[0];
    assert!(tribe.report.is_none() && tribe.delivered.is_empty());
    assert_eq!(tribe.last_delivery, None);
    assert!(!tribe.can_report());
    assert_eq!(sim.state().raid_allowed_turn(A), 13);
    assert_eq!(sim.state().units().get(scout).unwrap().plot, plot(10));
    assert!(sim.execute(C, cmd).is_err());
}

#[test]
fn transferred_target_keeps_its_existing_raid_even_after_outpost_replacement() {
    let (sim, (city, unit)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, _) = camp(w, 16, 17);
        let unit = spawn(w, C, UnitKind::Warrior, 7);
        w.set_unit_tribe(unit, Some(t));
        w.launch_tribe_expedition(
            t,
            target(city),
            false,
            vec![unit],
            c6_sim::state::ExpeditionProgress::Recruited,
        );
        (city, unit)
    });
    let mut ai = NpcDriver::new();
    let _ = choose(&sim, &mut ai);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(matches!(
        TacticalOrder::for_unit(&v, &[], unit),
        Some(TacticalOrder::RaidCity { .. })
    ));
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .transfer_city(city, B);
    let sim = resume(s.clone());
    let _ = choose(&sim, &mut ai);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(matches!(
        TacticalOrder::for_unit(&v, &[], unit),
        Some(TacticalOrder::RaidCity { .. })
    ));
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    assert!(w.remove_camp(plot(16)));
    camp(&mut w, 16, 15);
    let sim = resume(s);
    let _ = choose(&sim, &mut ai);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(
        matches!(TacticalOrder::for_unit(&v,&[],unit),Some(TacticalOrder::RaidCity{tribe,target_plot,..}) if tribe==TribeId::new(0) && target_plot==plot(3))
    );
}

fn capture() -> (Simulator, UnitId, UnitId) {
    capture_with(UnitKind::Warrior, |_| {})
}

fn capture_with(
    kind: UnitKind,
    setup: impl FnOnce(&mut WorldMut<'_>),
) -> (Simulator, UnitId, UnitId) {
    let (mut sim, guard) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        found(w, A, 3);
        found(w, B, 22);
        let (t, _) = camp(w, 12, 13);
        let guard = spawn(w, C, kind, 8);
        w.set_unit_tribe(guard, Some(t));
        spawn(w, A, UnitKind::Builder, 9);
        setup(w);
        for x in 8..=12 {
            let p = plot(x);
            let m = c6_sim::visibility::snapshot_plot_for_player(w.state(), C, p);
            w.remember_plot(C, p, m);
        }
        guard
    });
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit {
            unit: guard,
            to: plot(9),
        }),
    )
    .unwrap();
    let event = sim.state().barbarian_captures()[0];
    assert_eq!((event.captor, event.origin), (guard, plot(9)));
    assert_eq!(
        PlayerView::from_simulator(&sim, A)
            .unwrap()
            .own_barbarian_captures()
            .count(),
        0
    );
    // These marches begin in the next controller pass, after UpdateOps.
    assert!(event.destination.is_none());
    sim.world_mut().choose_captive_camps();
    (sim, guard, event.civilian)
}

#[test]
fn a_scout_pairs_with_a_captured_builder_but_cannot_lead_the_march() {
    let (mut sim, guard, charge) = capture_with(UnitKind::Scout, |_| {});
    assert!(sim.state().barbarian_captures()[0].destination.is_none());
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::Escort { guard, charge })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Raid(c6_sim::RaidOrder::EndEscort {
            captor: guard,
            civilian: charge,
        })
    );
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().barbarian_captures().is_empty());
    assert!(
        sim.state()
            .escort_group(guard)
            .members()
            .any(|id| id == charge)
    );
}

#[test]
fn capture_guard_survives_relocation_without_rebinding_to_a_colocated_warrior() {
    let (sim, guard, charge) = capture();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_unit_movement(guard, MovementPoints::from_whole(2));
    let other = spawn(&mut w, C, UnitKind::Warrior, 8);
    let t = w.state().units().get(guard).unwrap().tribe;
    w.set_unit_tribe(other, t);
    let mut swapped = resume(s);
    swapped
        .execute(
            C,
            Command::Movement(MovementOrder::SwapUnits {
                avoid_danger: false,
                unit: guard,
                to: plot(8),
            }),
        )
        .unwrap();
    assert_eq!(swapped.state().units().get(other).unwrap().plot, plot(9));
    let mut ai = NpcDriver::new();
    // The displaced team can draw a patrol move. Replay the decision
    // including its RNG advance and check the identity of the escort.
    let mut copy = restore(&ai);
    let decision = ai.decide(&swapped);
    assert_eq!(decision, copy.decide(&resume(swapped.snapshot())));
    assert_eq!(ai.state(), copy.state());
    assert_eq!(ai.state().seats[C.index()].captives.len(), 1);
    assert_ne!(
        decision.command(),
        &Command::Movement(MovementOrder::Escort {
            guard: other,
            charge
        })
    );
    swapped.execute_decision(C, decision).unwrap();
    assert_eq!(
        PlayerView::from_simulator(&swapped, C)
            .unwrap()
            .own_barbarian_captures()
            .next()
            .unwrap()
            .captor,
        guard
    );
    let mut s = swapped.snapshot();
    s.world_mut(&mut context).transfer_unit(guard, B);
    assert!(s.barbarian_captures().is_empty());
    // Reconcile the escort roster when the tribe next activates.
    let next = s.turn() + 1;
    s.world_mut(&mut context).set_turn(next);
    ai.decide(&resume(s));
    assert!(ai.state().seats[C.index()].captives.is_empty());
}

#[test]
fn escort_moves_to_the_ring_before_detaching_with_movement_left() {
    let (sim, guard, charge) = capture();
    for start in [9, 10] {
        let mut s = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        for unit in [guard, charge] {
            w.move_unit(unit, plot(start));
            w.set_unit_movement(unit, MovementPoints::from_whole(2));
            w.set_unit_has_moved(unit, false);
            w.set_unit_acted(unit, false);
        }
        w.link_escort(guard, charge);
        let mut sim = resume(s);
        let mut ai = NpcDriver::new();
        let step = choose(&sim, &mut ai);
        if start == 9 {
            assert_eq!(
                step,
                Command::Movement(MovementOrder::MoveVia {
                    unit: guard,
                    via: vec![plot(10)],
                    destination: plot(11)
                })
            );
        } else {
            assert_eq!(
                step,
                Command::Movement(MovementOrder::MoveUnit {
                    unit: guard,
                    to: plot(11)
                })
            );
            sim.execute(C, step).unwrap();
            assert_eq!(sim.state().units().get(charge).unwrap().plot, plot(11));
            assert_eq!(
                choose(&sim, &mut ai),
                Command::Movement(MovementOrder::BreakEscort { unit: charge })
            );
        }
    }
}

#[test]
fn capture_pair_marches_then_breaks_formation_at_camp_ring_after_restore() {
    let (sim, guard, charge) = capture();
    let mut ai = NpcDriver::new();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    for unit in [guard, charge] {
        s.world_mut(&mut context)
            .set_unit_movement(unit, MovementPoints::from_whole(2));
        s.world_mut(&mut context).set_unit_has_moved(unit, false);
        s.world_mut(&mut context).set_unit_acted(unit, false);
    }
    let mut sim = resume(s);
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::Escort { guard, charge })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = choose(&sim, &mut ai);
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().units().get(charge).unwrap().plot, plot(11));
    let mut restored = restore(&ai);
    let cmd = choose(&sim, &mut ai);
    assert_eq!(cmd, choose(&resume(sim.snapshot()), &mut restored));
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::BreakEscort { unit: charge })
    );
    sim.execute(C, cmd).unwrap();
    let mut s = sim.snapshot();
    let next = s.turn() + 1;
    let mut w = s.world_mut(&mut context);
    w.set_turn(next);
    w.set_unit_movement(charge, MovementPoints::from_whole(2));
    let mut sim = resume(s);
    let cmd = choose(&sim, &mut ai);
    sim.execute(C, cmd).unwrap();
    assert_eq!(sim.state().units().get(charge).unwrap().plot, plot(12));
}

#[test]
fn field_step_interrupt_keeps_the_activation_danger_map_for_reports() {
    let (mut sim, (first, first_id, second, second_id, city, mover)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (first_id, first) = camp(w, 7, 8);
        let (second_id, second) = camp(w, 14, 13);
        // The first step is by a third actor, independent of either
        // report. Both reports arrive at the same suspension point.
        let (mover_id, mover) = camp(w, 18, 16);
        w.set_tribe_report(mover_id, Some(target(city)));
        w.set_unit_movement(first, c6_core::MovementPoints::ZERO);
        w.set_unit_movement(second, c6_core::MovementPoints::ZERO);
        (first, first_id, second, second_id, city, mover)
    });
    let mut ai = NpcDriver::new();
    let decode = choose(&sim, &mut ai);
    assert_eq!(
        decode,
        Command::Raid(RaidOrder::ReturnScout { scout: mover })
    );
    sim.execute(C, decode).unwrap();
    let cmd = choose(&sim, &mut ai);
    assert!(
        matches!(cmd, Command::Movement(MovementOrder::MoveUnit { .. })),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    // Keep the ordinary movement batch suspended, with two new reports
    // and one newly observed attacker.
    w.set_tribe_report(first_id, Some(target(city)));
    w.set_tribe_report(second_id, Some(target(city)));
    w.set_unit_hp(second, 75);
    w.set_unit_movement(second, c6_core::MovementPoints::from_whole(3));
    spawn(&mut w, A, UnitKind::Warrior, 12);
    let mut restored = restore(&ai);
    let sim = resume(s);
    let next = choose(&sim, &mut ai);
    assert_eq!(
        next,
        Command::Raid(RaidOrder::DeliverScoutReport { scout: mover })
    );
    assert_eq!(choose(&sim, &mut restored), next);
    assert_eq!(ai.state(), restored.state());
    let mut s = sim.snapshot();
    s.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_unit_hp(second, 76);
    let mut fresh = NpcDriver::new();
    // The mover reached its camp before the two later sightings.
    // A fresh controller recovers that earlier trigger as well.
    let mut sim = resume(s);
    for scout in [mover, first, second] {
        let cmd = choose(&sim, &mut fresh);
        assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn courier_travel_precedes_field_reaction_to_newly_revealed_sites() {
    for (site_x, civilian) in [(9, true), (9, false), (12, false)] {
        let (mut sim, (scout, horse)) = scenario(PLAYERS, |w| {
            let city = found(w, A, 3);
            found(w, B, 21);
            w.set_active_player(C);
            // Keep the target at 9 beyond the outpost's first ring.
            let (tribe, scout) = camp(w, 7, 12);
            w.set_tribe_report(tribe, Some(target(city)));
            let horse = spawn(w, C, UnitKind::Horseman, 13);
            w.set_unit_movement(horse, MovementPoints::from_whole(6));
            w.set_unit_movement_start(horse, w.unit(horse).movement);
            // The courier knows its route home. The field unit cannot see
            // the new target until the courier takes its first step.
            for x in 7..=10 {
                let p = plot(x);
                let prior = c6_sim::visibility::snapshot_plot_for_player(w.state(), C, p);
                w.remember_plot(C, p, prior);
            }
            if civilian {
                spawn(w, A, UnitKind::Builder, site_x);
            } else {
                w.claim_plot_for_city(city, plot(site_x));
                w.set_improvement(plot(site_x), ImprovementKind::Mine);
            }
            (scout, horse)
        });
        let mut driver = NpcDriver::new();

        let decode = choose(&sim, &mut driver);
        assert_eq!(decode, Command::Raid(RaidOrder::ReturnScout { scout }));
        sim.execute(C, decode).unwrap();
        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(view.is_visible(plot(site_x)), site_x == 12);
        let decision = driver.decide_from_view(&view);
        let cmd = decision.command().clone();
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(11)
            })
        );
        sim.execute_decision(C, decision).unwrap();
        let mut cold = restore(&driver);
        let copy = Simulator::from_snapshot(sim.snapshot());

        let view = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(view.is_visible(plot(site_x)));
        let decision = driver.decide_from_view(&view);
        assert_eq!(decision, cold.decide(&copy));
        let reaction = decision.command().clone();
        assert_eq!(driver.state(), cold.state());
        // Priority-three travel finishes before the priority-one field
        // review, even when the first step reveals an improvement.
        assert_eq!(
            reaction,
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(10)
            })
        );
        sim.execute_decision(C, decision).unwrap();
        assert_eq!(sim.state().units().get(horse).unwrap().plot, plot(13));
    }
}

fn marching_pair(hp: i16, threatened: bool) -> (Simulator, UnitId, UnitId) {
    let (sim, guard, charge) = capture();
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(2);
    for id in [guard, charge] {
        w.set_unit_movement(id, MovementPoints::from_whole(2));
        w.set_unit_has_moved(id, false);
        w.set_unit_acted(id, false);
    }
    w.set_unit_hp(guard, hp);
    w.link_escort(guard, charge);
    w.claim_plot_for_city(CityId::new(0), plot(9));
    w.set_improvement(plot(9), ImprovementKind::Farm);
    if threatened {
        spawn(&mut w, A, UnitKind::Warrior, 10);
    }
    (resume(s), guard, charge)
}

#[test]
fn wounded_guard_plunders_before_escorting_a_stolen_builder_and_credits_its_tribe() {
    for hp in [67, 68] {
        let (mut sim, guard, charge) = marching_pair(hp, false);
        let mut ai = NpcDriver::new();
        let cmd = choose(&sim, &mut ai);
        assert_eq!(
            cmd == Command::Combat(CombatOrder::Pillage { unit: guard }),
            hp == 67,
            "{cmd:?}"
        );
        sim.execute(C, cmd).unwrap();
        let s = sim.state();
        assert_eq!(s.tribes()[0].raid_score, if hp == 67 { 5 } else { 0 });
        let g = s.units().get(guard).unwrap();
        assert_eq!(g.plot, s.units().get(charge).unwrap().plot);
        assert_eq!(g.plot == plot(9), hp == 67);
        assert_eq!(g.hp > hp, hp == 67);
    }
}

#[test]
fn lethal_contact_moves_the_capture_pair_before_healing_and_survives_restore() {
    let (mut sim, guard, charge) = marching_pair(5, true);
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert!(
        matches!(
            cmd,
            Command::Movement(
                MovementOrder::MoveUnit { unit, .. } | MovementOrder::MoveVia { unit, .. }
            ) if unit == guard
        ),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    let s = sim.state();
    let to = s.units().get(guard).unwrap().plot;
    assert_ne!(to, plot(9));
    assert_eq!(to, s.units().get(charge).unwrap().plot);
    assert_eq!(s.tribes()[0].raid_score, 0);
    let mut restored = restore(&ai);
    assert_eq!(
        choose(&sim, &mut ai),
        choose(&resume(sim.snapshot()), &mut restored)
    );
}

#[test]
fn a_mountain_barrier_rules_out_the_nearer_camp_for_a_stolen_worker() {
    let (sim, guard, charge) = capture_with(UnitKind::Warrior, |w| {
        camp(w, 5, 4);
        for y in 0..8 {
            w.set_terrain(PlotId::new(24 * y + 10), Terrain::Mountain, false);
        }
    });
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.set_turn(2);
    for id in [guard, charge] {
        w.set_unit_movement(id, MovementPoints::from_whole(2));
    }
    w.link_escort(guard, charge);
    for i in 0..192 {
        let p = PlotId::new(i);
        let m = c6_sim::visibility::snapshot_plot_for_player(w.state(), C, p);
        w.remember_plot(C, p, m);
    }
    let mut sim = resume(s);
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert!(
        matches!(
            cmd,
            Command::Movement(
                MovementOrder::MoveUnit { unit, .. } | MovementOrder::MoveVia { unit, .. }
            ) if unit == guard
        ),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    let s = sim.state();
    let p = s.units().get(guard).unwrap().plot;
    assert!(s.board().geometry().distance(p, plot(5)) < 4);
    assert_eq!(p, s.units().get(charge).unwrap().plot);
}

#[test]
fn first_scout_misses_the_unmoved_qin_capital_after_the_opening_patrols() {
    use c6_rules::Leader;
    let sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut runner = c6_ai::stock_heuristic_runner(sim);
    let mut draws = 0;
    for (turn, calls, scout) in [(1, 928, 807), (2, 942, 760), (3, 955, 758)] {
        crate::offline::drive(&mut runner, turn, |_, _, decision, _| {
            draws += decision.draw_count();
        })
        .unwrap();
        let s = runner.sim.state();
        assert_eq!(s.rng().gameplay.call_count(), calls);
        let tribe = &s.tribes()[0];
        assert_eq!(tribe.camp, PlotId::new(762));
        assert_eq!(s.units().get(tribe.scout).unwrap().plot, PlotId::new(scout));
        assert!(tribe.report.is_none());
    }
    // The three barbarian research choices now run during activation.
    // Both minors patrol twice per round starting on turn two.
    assert_eq!(draws, 8);
    let s = runner.sim.state();
    let barb = s.units().get(s.tribes()[0].scout).unwrap().owner;
    let capital = s
        .cities()
        .get(s.players().get(B).unwrap().capital)
        .unwrap()
        .plot;
    assert_eq!(capital, PlotId::new(494));
    assert!(
        !PlayerView::from_simulator(&runner.sim, barb)
            .unwrap()
            .is_visible(capital)
    );
}

#[test]
fn duel_scout_retreats_after_the_first_attack_and_is_lost_in_the_opening() {
    use c6_rules::Leader;
    let sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut runner = c6_ai::stock_heuristic_runner(sim);
    runner.run_until(1).unwrap();
    let camp = &runner.sim.state().tribes()[0];
    assert_eq!(camp.camp, PlotId::new(762));
    let scout = camp.scout;
    // On turn five, 713 reveals five tiles but the Warrior on 667
    // threatens it. The best safe endpoint reveals three. The Warrior
    // moves away before the scout crosses 713 on the next turn.
    for (turn, plot) in [(5, 757), (6, 668)] {
        runner.run_until(turn).unwrap();
        let s = runner.sim.state();
        let u = s.units().get(scout).unwrap();
        assert_eq!((u.plot, u.hp), (PlotId::new(plot), 100));
        assert!(s.tribes()[0].report.is_none());
    }
    let mut retreated = false;
    while let Some((actor, kind, d, _)) = runner.next_decision(24).unwrap() {
        let s = runner.sim.state();
        let Some(u) = s.units().get(scout) else {
            assert!(retreated);
            assert!(s.tribes()[0].report.is_none());
            return;
        };
        if !retreated && kind == PlayerKind::Barbarian && u.hp < 100 {
            // Homeland::PlotMoveToSafety checks current influence and a
            // quarter of maximum HP in damage before exploring again.
            assert!(u.hp * 4 <= 3 * c6_sim::state::Unit::MAX_HP);
            let view = PlayerView::from_simulator(&runner.sim, actor).unwrap();
            let danger = view
                .spatial_queries(Default::default())
                .observed_influence();
            assert!(danger[u.plot.index()] > 0);
            if let Command::Movement(MovementOrder::MoveTo { unit, destination }) = d.command()
                && *unit == scout
            {
                assert_ne!(*destination, u.plot);
                assert_eq!(danger[destination.index()], 0);
                retreated = true;
            } else {
                assert_ne!(d.command(), &Command::EndTurn);
            }
        }
        runner.sim.execute_decision(actor, d).unwrap();
    }
    panic!("original scout survived the opening");
}

#[test]
fn duel_opening_camps_raise_defenders_but_only_the_land_messenger_launches_a_raid() {
    use c6_rules::Leader;
    let sim = Simulator::new_stock(c6_sim::MatchConfig {
        roster: c6_sim::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    // The naval outpost spots Rome before the melee outpost spots Qin.
    // Neither settler moves before founding its capital.
    let mut runner = c6_ai::stock_heuristic_runner(sim);
    let mut seen = 0;
    let mut reports = Vec::new();
    let mut launched = Vec::new();
    // Observe deliveries in the opening. Raid City node 5 allows ten
    // turns from the first recruitment pass, including the final attempt.
    // Casualties can reopen a filled slot while the camp is reinforcing.
    let mut deadline = 30;
    let mut turn = 0;
    while turn < deadline {
        turn += 1;
        runner.run_until(turn).unwrap();
        if turn == 6 {
            // Stage the first scout northwest of Qin. Let both camps
            // handle sightings, replacements, reports and raids.
            let mut state = runner.sim.snapshot();
            let scout = state.tribes()[0].scout;
            let approach = PlotId::new(537);
            assert!(state.board().is_passable_land(approach));
            assert!(state.units().iter().all(|(_, u)| u.plot != approach));
            state
                .world_mut(&mut c6_sim::SimRuntime::setup())
                .move_unit(scout, approach);
            runner.sim = resume(state);
        }
        let s = runner.sim.state();
        for (i, t) in s.tribes().iter().enumerate() {
            if i >= seen {
                assert!(s.board().has_camp(t.camp));
                let guard = s.units().get(t.defender).unwrap();
                assert_eq!((guard.kind, guard.plot), (UnitKind::Spearman, t.camp));
                assert_eq!(guard.tribe, Some(TribeId::new(i as u32)));
                assert_eq!(t.military_turns, 1);
            }
            if let Some(report) = t.report {
                assert_eq!(report.difficulty, Difficulty::Prince);
                assert_eq!(s.cities().get(report.city).unwrap().owner, report.owner);
                reports.push((i, report.owner));
            }
            let limit = s.game_speed().adjust(10) as u32;
            if let Some(m) = t.muster
                && !m.assault
                && t.last_delivery.is_some_and(|d| d <= 30)
            {
                deadline = deadline.max(m.started + limit);
                assert!(turn < m.started + limit);
                assert!(t.needed.iter().any(|&n| n > 0));
            }
            if let Some(e) = &t.expedition
                && !e.assault
                && t.last_recruit == Some(turn)
            {
                assert!(reports.contains(&(i, e.target.owner)));
                let delivered = t.last_delivery.unwrap();
                assert!(delivered <= 30 && delivered <= turn && turn <= delivered + limit);
                assert_eq!(e.members.len(), 3);
                let force = t.name.kind.force(e.target.difficulty, true);
                let mut counts = [0u8; 4];
                for &id in &e.members {
                    let unit = s.units().get(id).unwrap();
                    assert_eq!(unit.tribe, Some(TribeId::new(i as u32)));
                    let def = runner.sim.rules().unit(unit.kind);
                    counts[force.slot(def).unwrap()] += 1;
                }
                assert_eq!(counts, force.slots.map(|(_, n)| n));
                launched.push((t.camp, e.target.owner, delivered, turn));
            }
        }
        seen = s.tribes().len();
        if turn == 1 {
            assert_eq!(seen, 1);
        }
        if turn == 2 {
            assert_eq!(seen, 2);
        }
        if turn == 5 {
            let naval = &s.tribes()[1];
            assert_eq!(naval.name.kind, TribeKind::Naval);
            assert!(reports.contains(&(1, A)));
            assert!(naval.report.is_none() && naval.last_delivery.is_none());
            assert!(naval.delivered.is_empty() && naval.muster.is_none());
        }
    }
    // Deterministic trace for this staged self-play opening.
    assert_eq!(launched, [(PlotId::new(762), B, 24, 28)]);
}

#[test]
fn wounded_scout_reports_on_arrival_before_another_shelter_check() {
    let (mut sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, scout) = camp(w, 14, 12);
        spawn_at(w, A, UnitKind::Warrior, PlotId::new(4 * 24 + 14));
        w.set_unit_hp(scout, 65);
        w.set_tribe_report(t, Some(target(city)));
        scout
    });
    let report = Command::Raid(RaidOrder::DeliverScoutReport { scout });
    assert!(sim.validate(C, &report).is_err());
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(13),
        }),
    )
    .unwrap();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.spatial_queries(Default::default()).observed_influence()[plot(13).index()] > 0);
    assert_eq!(choose(&sim, &mut NpcDriver::new()), report);
    sim.execute(C, report).unwrap();
    assert!(sim.state().tribes()[0].report.is_none());
}
