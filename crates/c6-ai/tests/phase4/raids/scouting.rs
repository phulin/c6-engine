use super::*;
use c6_core::{ImprovementKind, UnitKind};

fn frontier(hp: i16) -> (Simulator, UnitId) {
    scenario(PLAYERS, |w| {
        w.set_active_player(C);
        found(w, A, 1);
        found(w, B, 22);
        let (_, scout) = camp(w, 5, 9);
        w.set_unit_hp(scout, hp);
        w.set_terrain(plot(8), Terrain::Grassland, true);
        scout
    })
}

#[test]
fn exploration_forecast_and_choice_do_not_consult_unknown_elevations() {
    let (sim, scout) = frontier(100);
    let mut hidden = sim.snapshot();
    hidden
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_terrain(plot(12), Terrain::Mountain, false);
    let forecast = |sim: &Simulator| {
        let v = PlayerView::from_simulator(sim, C).unwrap();
        assert!(!v.is_discovered(plot(12)));
        c6_sim::visibility::projected_sight(sim.state(), C, scout, plot(12), |_| {
            panic!("unexplored origin")
        });
        let mut plots = vec![];
        c6_sim::visibility::projected_sight(sim.state(), C, scout, plot(11), |p| {
            assert!(!plots.contains(&p));
            plots.push(p)
        });
        assert!(plots.contains(&plot(13)));
        let cmd = NpcDriver::new().decide(sim);
        assert!(
            matches!(cmd.command(),Command::Movement(MovementOrder::MoveUnit{unit,..}) if *unit==scout)
        );
        (plots, cmd)
    };
    assert_eq!(forecast(&sim), forecast(&resume(hidden)));
}

#[test]
fn injured_scout_at_half_health_finishes_the_same_batches_after_restore() {
    let (mut sim, scout) = frontier(50);
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==scout),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
    assert_eq!(
        ai.state().seats[C.index()].activation.phase(),
        c6_ai::npc::ActivationPhase::Exploration
    );
    let json = serde_json::to_value(ai.state()).unwrap();
    let pass = &json["seats"][C.index()]["activation"]["progress"]["Movement"]["exploration"];
    assert_eq!(pass["pass"], 1);
    assert!(pass["forbidden"].as_array().unwrap().len() >= 2);
    let mut copy = resume(sim.snapshot());
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    for _ in 0..6 {
        let next = choose(&sim, &mut ai);
        assert_eq!(next, choose(&copy, &mut restored));
        assert_eq!(ai.state(), restored.state());
        if next == Command::EndTurn {
            break;
        }
        sim.execute(C, next.clone()).unwrap();
        copy.execute(C, next).unwrap();
    }
    assert_eq!(choose(&sim, &mut ai), Command::EndTurn);
    let (hurt, _) = frontier(49);
    assert!(!matches!(
        choose(&hurt, &mut NpcDriver::new()),
        Command::Movement(MovementOrder::MoveUnit { .. })
    ));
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
fn recovering_a_missing_local_operation_delivers_the_live_report() {
    let (mut sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, scout) = camp(w, 14, 13);
        w.set_tribe_report(t, Some(target(city)));
        scout
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
    assert_eq!(choose(&sim, &mut NpcDriver::new()), cmd);
    sim.execute(C, cmd).unwrap();
    assert!(sim.state().tribes()[0].report.is_none());
}

#[test]
fn assault_pairs_the_ram_then_moves_the_nearest_member_first() {
    let (mut sim, (guard, charge, near)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, _) = camp(w, 16, 17);
        let guard = spawn(w, C, UnitKind::Warrior, 8);
        let charge = spawn(w, C, UnitKind::BatteringRam, 8);
        let near = spawn(w, C, UnitKind::Warrior, 13);
        for id in [guard, charge, near] {
            w.set_unit_tribe(id, Some(t));
        }
        w.launch_tribe_expedition(
            t,
            target(city),
            true,
            vec![guard, near, charge],
            c6_sim::state::ExpeditionProgress::Recruited,
        );
        for i in 0..192 {
            let p = PlotId::new(i);
            let m = c6_sim::visibility::snapshot_plot_for_player(w.state(), C, p);
            w.remember_plot(C, p, m);
        }
        (guard, charge, near)
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::Escort { guard, charge })
    );
    sim.execute(C, cmd).unwrap();
    let cmd = choose(&sim, &mut ai);
    assert!(
        matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==near),
        "{cmd:?}"
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn operation_paradrop_chooses_first_closest_visible_landing_and_does_not_walk_on_failure() {
    let rules = stock_rules();
    let spec = rules.units.iter().find(|d| d.flags.paradrop).unwrap().kind;
    for field in [false, true] {
        let (mut sim, unit) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            found(w, B, 22);
            let (t, scout) = camp(w, 18, 17);
            w.set_unit_movement(scout, MovementPoints::ZERO);
            if field {
                w.set_improvement_by(plot(14), ImprovementKind::Airstrip, Some(C));
            }
            let unit = spawn(w, C, spec, 15);
            w.set_unit_tribe(unit, Some(t));
            w.launch_tribe_expedition(
                t,
                target(city),
                false,
                vec![unit],
                c6_sim::state::ExpeditionProgress::Recruited,
            );
            for i in 0..192 {
                let p = PlotId::new(i);
                let m = c6_sim::visibility::snapshot_plot_for_player(w.state(), C, p);
                w.remember_plot(C, p, m);
            }
            unit
        });
        let cmd = choose(&sim, &mut NpcDriver::new());
        if field {
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            let landing = v
                .iter_paradrop_targets(unit)
                .min_by_key(|&p| v.distance(plot(4), p))
                .unwrap();
            assert_eq!(
                cmd,
                Command::Movement(MovementOrder::Paradrop { unit, to: landing })
            );
            sim.execute(C, cmd).unwrap();
            assert_eq!(sim.state().units().get(unit).unwrap().plot, landing);
        } else {
            assert_eq!(cmd, Command::EndTurn);
        }
    }
}

#[test]
fn npc_deactivation_moves_a_stack_with_escort_or_removes_stranded_members_together() {
    for stranded in [false, true] {
        let (mut sim, (a, b, partner)) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            found(w, A, 2);
            found(w, B, 22);
            if stranded {
                for x in 0..192 {
                    let p = PlotId::new(x);
                    if p != plot(11) && w.state().board().geometry().distance(plot(11), p) <= 4 {
                        w.set_terrain(p, Terrain::Ocean, false);
                    }
                }
            }
            let a = spawn(w, C, UnitKind::Warrior, 11);
            let b = spawn(w, C, UnitKind::Warrior, 11);
            let partner = spawn(w, C, UnitKind::Builder, 11);
            w.link_escort(a, partner);
            for unit in [a, b, partner] {
                w.set_unit_movement(unit, MovementPoints::ZERO);
            }
            w.set_unit_hp(a, 80);
            (a, b, partner)
        });
        let mut driver = NpcDriver::new();
        let cmd = choose(&sim, &mut driver);
        assert_eq!(cmd, Command::Movement(MovementOrder::DisperseStacks));
        sim.execute(C, cmd).unwrap();
        let us = sim.state().units();
        if stranded {
            assert!(us.get(a).is_none() && us.get(b).is_none());
            assert!(us.get(partner).unwrap().escort.is_none());
        } else {
            let moved = us.get(a).unwrap();
            assert_eq!(moved.plot, us.get(partner).unwrap().plot);
            assert_ne!(moved.plot, plot(11));
            assert_eq!(us.get(b).unwrap().plot, plot(11));
            assert!(moved.movement.is_zero());
        }
        let mut driver = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
        );
        assert_eq!(choose(&sim, &mut driver), Command::EndTurn);
    }
}

#[test]
fn assault_ram_meets_the_selected_guard_midway_before_leaving_the_rally() {
    let (mut sim, (guard, charge)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, _) = camp(w, 16, 17);
        let guard = spawn(w, C, UnitKind::Warrior, 14);
        let charge = spawn(w, C, UnitKind::BatteringRam, 11);
        let other = spawn(w, C, UnitKind::Archer, 15);
        for id in [guard, charge, other] {
            w.set_unit_tribe(id, Some(t));
        }
        w.launch_tribe_expedition(
            t,
            target(city),
            true,
            vec![guard, other, charge],
            c6_sim::state::ExpeditionProgress::Recruited,
        );
        (guard, charge)
    });
    let mut ai = NpcDriver::new();
    for i in 0..3 {
        let mut restored = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
        let cmd = choose(&sim, &mut ai);
        assert_eq!(cmd, choose(&sim, &mut restored));
        match i {
            0 => assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveVia{unit,destination,..}) if unit==guard && destination==plot(12)),
                "{cmd:?}"
            ),
            1 => assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveTo{unit,destination}) if unit==charge && destination==plot(12)),
                "{cmd:?}"
            ),
            _ => assert_eq!(
                cmd,
                Command::Movement(MovementOrder::Escort { guard, charge })
            ),
        }
        sim.execute(C, cmd).unwrap();
    }
    assert_eq!(
        sim.state().tribes()[0]
            .expedition
            .as_ref()
            .unwrap()
            .progress,
        c6_sim::state::ExpeditionProgress::Recruited
    );
}

#[test]
fn only_the_active_tribal_scout_gets_terrain_aware_counts_at_known_stops() {
    let (sim, scout) = frontier(100);
    let count = |sim: &Simulator| {
        let view = PlayerView::from_simulator(sim, C).unwrap();
        let mut score = None;
        view.spatial_queries(Default::default())
            .barbarian_scout_outlooks(scout, |p, new, _, _| {
                assert!(view.is_discovered(p));
                assert_ne!(p, plot(9));
                if p == plot(11) {
                    score = Some(new);
                }
            });
        assert!(!view.is_discovered(plot(12)));
        score.unwrap()
    };
    let mut hidden = sim.snapshot();
    hidden
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .set_terrain(plot(12), Terrain::Mountain, false);
    assert_eq!(count(&sim), count(&resume(hidden)) + 1);
    let (major, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(A);
        spawn(w, A, UnitKind::Scout, 9)
    });
    PlayerView::from_simulator(&major, A)
        .unwrap()
        .spatial_queries(Default::default())
        .barbarian_scout_outlooks(unit, |_, _, _, _| panic!("major got a tribal forecast"));
}

#[test]
fn galley_exploration_keeps_the_first_of_equal_reveals_in_partial_stop_order() {
    // The two straight channels give the same ten new tiles. The pending
    // voluntary stop changes where the second equal key is inserted.
    let cell = |x: u32, y: u32| PlotId::new(24 * (y + 2) + x);
    let (sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        w.grant_tech(C, c6_core::TechKind::Sailing);
        for (x, y) in [
            (12, 3),
            (12, 4),
            (12, 2),
            (13, 2),
            (13, 3),
            (14, 3),
            (13, 1),
            (12, 1),
            (14, 2),
            (11, 5),
        ] {
            w.set_terrain(cell(x, y), Terrain::Coast, false);
        }
        w.place_camp(plot(4), 1);
        let tribe = w
            .start_tribe(
                plot(4),
                TribeName {
                    kind: TribeKind::Naval,
                    number: 1,
                },
            )
            .unwrap();
        let id = spawn_at(w, C, UnitKind::Galley, cell(12, 3));
        w.set_unit_tribe(id, Some(tribe));
        w.set_tribe_scout(tribe, id);
        id
    });
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let mut tied = vec![];
    view.spatial_queries(Default::default())
        .barbarian_scout_outlooks(scout, |p, new, _, _| {
            if p == cell(13, 1) || p == cell(14, 3) {
                tied.push((p, new));
            }
        });
    assert_eq!(tied, [(cell(13, 1), 10), (cell(14, 3), 10)]);
}

#[test]
fn second_pass_keeps_activation_influence_after_sighting_and_reload() {
    let (mut sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        found(w, A, 1);
        found(w, B, 22);
        w.set_war(A, C, true);
        for x in 4..18 {
            for y in [2, 4] {
                w.set_terrain(PlotId::new(24 * y + x), Terrain::Mountain, false);
            }
        }
        w.set_terrain(plot(8), Terrain::Mountain, false);
        spawn(w, A, UnitKind::Warrior, 13);
        camp(w, 5, 9).1
    });
    let mut ai = NpcDriver::new();
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(!view.is_visible(plot(13)));
    for x in [10, 11, 12] {
        if x == 12 {
            let view = PlayerView::from_simulator(&sim, C).unwrap();
            assert!(view.is_visible(plot(13)));
            assert!(
                view.spatial_queries(Default::default())
                    .observed_influence()[plot(x).index()]
                    > 0
            );
            ai = NpcDriver::from_state(
                bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
            );
            sim = resume(sim.snapshot());
        }
        let cmd = choose(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(x)
            })
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn threatened_scout_uses_homeland_safety_before_exploring_at_quarter_damage() {
    for (hp, assigned) in [
        (49, false),
        (49, true),
        (68, true),
        (75, true),
        (76, true),
        (100, true),
    ] {
        let (mut sim, scout) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            found(w, A, 1);
            found(w, B, 22);
            let scout = if assigned {
                camp(w, 5, 10).1
            } else {
                spawn(w, C, UnitKind::Scout, 10)
            };
            w.set_unit_hp(scout, hp);
            let warrior = spawn(w, A, UnitKind::Warrior, 9);
            w.set_unit_movement(warrior, MovementPoints::ZERO);
            w.set_unit_attacks_remaining(warrior, 0);
            w.set_unit_has_moved(warrior, true);
            scout
        });
        let mut ai = NpcDriver::new();
        let cmd = choose(&sim, &mut ai);
        if hp > 75 {
            assert!(
                matches!(cmd,Command::Movement(MovementOrder::MoveUnit{unit,..}) if unit==scout),
                "{cmd:?}"
            );
            continue;
        }
        assert!(
            matches!(cmd,Command::Movement(MovementOrder::MoveTo{unit,..}) if unit==scout),
            "{cmd:?}"
        );
        let danger = PlayerView::from_simulator(&sim, C)
            .unwrap()
            .spatial_queries(Default::default())
            .observed_influence();
        assert_ne!(danger[plot(10).index()], 0);
        sim.execute(C, cmd).unwrap();
        let stop = sim.state().units().get(scout).unwrap().plot;
        assert_eq!(danger[stop.index()], 0);
        let mut restored = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
        assert_eq!(choose(&sim, &mut restored), Command::EndTurn);
    }
}

#[test]
fn threatened_barbarian_scout_fortifies_without_a_safety_point() {
    let (sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        found(w, A, 1);
        found(w, B, 22);
        let (_, scout) = camp(w, 5, 10);
        w.set_unit_hp(scout, 68);
        spawn(w, A, UnitKind::Warrior, 9);
        for p in w.state().board().geometry().neighbors_raw(plot(10)) {
            if p != plot(9) {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
        scout
    });
    assert_eq!(
        choose(&sim, &mut NpcDriver::new()),
        Command::Movement(MovementOrder::FortifyUnit { unit: scout })
    );
}

#[test]
fn bribed_clan_delivers_a_farm_sighting_but_waits_to_recruit() {
    use c6_rules::barbarians::ClanKind;
    let (mut sim, (city, id, scout)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        w.set_turn(181);
        let city = found(w, A, 3);
        found(w, B, 22);
        w.set_improvement(plot(4), ImprovementKind::Farm);
        w.set_clan_claim_counter(0);
        w.place_camp(plot(7), 1);
        let id = w
            .start_tribe(
                plot(7),
                TribeName {
                    kind: TribeKind::Clan(ClanKind::Hills),
                    number: 5,
                },
            )
            .unwrap();
        let scout = spawn(w, C, UnitKind::Scout, 7);
        w.set_unit_tribe(scout, Some(id));
        let boldness = w.state().tribes()[id.index()].name.raid_boldness();
        w.set_tribe_scout(id, scout);
        w.set_tribe_bribe(id, A, 20);
        w.set_tribe_boldness(id, boldness);
        (city, id, scout)
    });
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(6),
        }),
    )
    .unwrap();
    let mut restored = resume(sim.snapshot());
    for game in [&mut sim, &mut restored] {
        let report = game.state().tribes()[id.index()].report.unwrap();
        assert_eq!(report.city, city);
        let cmd = choose(game, &mut NpcDriver::new());
        assert_eq!(cmd, Command::Raid(RaidOrder::DeliverScoutReport { scout }));
        game.execute(C, cmd).unwrap();
        let tribe = &game.state().tribes()[id.index()];
        assert!(tribe.muster.is_none());
        assert_eq!(tribe.delivered, [report]);
        assert_eq!(tribe.protection(A), 20);
        assert_eq!(tribe.raid_target(181), None);
        assert_eq!(tribe.raid_target(182), Some(report));
    }
}

#[test]
fn scout_stops_check_live_primary_occupancy_and_area_on_known_land() {
    let (sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let (_, scout) = camp(w, 3, 5);
        spawn(w, A, UnitKind::Warrior, 12);
        for y in 0..8 {
            w.set_terrain(PlotId::new(y * 24 + 16), Terrain::Mountain, false);
        }
        for x in [11, 12, 18] {
            w.set_plot_discovered(C, plot(x), true);
        }
        scout
    });
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(!view.is_visible(plot(12)));
    let mut legal = view
        .spatial_queries(Default::default())
        .scout_stop_test(scout)
        .unwrap();
    assert!(legal(plot(11)));
    assert!(!legal(plot(12)));
    assert!(!legal(plot(18)));
    assert!(!legal(plot(19)));
}
