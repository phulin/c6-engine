use super::*;
use c6_core::{DistrictKind, TechKind, UnitKind};
use c6_sim::state::{District, Expedition, ExpeditionProgress};

fn report(city: CityId) -> ScoutReport {
    ScoutReport {
        city,
        plot: plot(3),
        owner: A,
        difficulty: Difficulty::Prince,
    }
}
fn naval(w: &mut WorldMut<'_>) -> (TribeId, CityId) {
    w.set_active_player(C);
    w.player_facts_mut(C)
        .unwrap()
        .techs
        .insert(TechKind::Sailing.index());
    w.player_facts_mut(C)
        .unwrap()
        .techs
        .insert(TechKind::Shipbuilding.index());
    let city = found(w, A, 3);
    found(w, B, 22);
    w.place_camp(plot(16), 1);
    for x in 4..16 {
        w.set_terrain(plot(x), Terrain::Coast, false);
    }
    let t = w
        .start_tribe(
            plot(16),
            TribeName {
                kind: TribeKind::Naval,
                number: 1,
            },
        )
        .unwrap();
    (t, city)
}
fn remember(w: &mut WorldMut<'_>, p: PlotId) {
    let m = c6_sim::visibility::snapshot_plot_for_player(stock_rules(), w.state(), C, p);
    w.remember_plot(C, p, m)
}
#[test]
fn recruited_galley_returns_to_the_raid_after_a_blocked_report() {
    let (mut sim, (t, scout)) = scenario(PLAYERS, |w| {
        let (t, city) = naval(w);
        let scout = spawn(w, C, UnitKind::Galley, 15);
        w.edit_unit(scout, |u| u.tribe = Some(t));
        w.edit_tribe(t, |t| {
            t.scout = scout;
            t.report = Some(report(city));
            t.expedition = Some(Expedition {
                target: report(city),
                members: vec![scout],
                assault: false,
                progress: ExpeditionProgress::Recruited,
            })
        });
        for x in 3..=16 {
            remember(w, plot(x));
        }
        (t, scout)
    });
    let mut ai = NpcDriver::new();
    let abandon = choose(&sim, &mut ai);
    assert_eq!(
        abandon,
        Command::Raid(RaidOrder::AbandonScoutReport { scout })
    );
    sim.execute(C, abandon).unwrap();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(14)
        })
    );
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(matches!(
        c6_ai::npc::TacticalOrder::for_unit(&v, &[], scout),
        Some(c6_ai::npc::TacticalOrder::RaidCity { .. })
    ));
    sim.execute(C, cmd).unwrap();
    assert_eq!(
        sim.state().tribes()[t.index()]
            .expedition
            .as_ref()
            .unwrap()
            .members,
        [scout]
    );
}

#[test]
fn overlapping_naval_ranged_and_siege_tags_do_not_recruit_the_same_class_twice() {
    let r = stock_rules();
    let ship = r.units.iter().find(|d| d.key == "quadrireme").unwrap().kind;
    let (mut sim, (t, members, reserve)) = scenario(PLAYERS, |w| {
        let (t, city) = naval(w);
        let mut members = Vec::new();
        for (i, kind) in [
            UnitKind::Galley,
            UnitKind::Galley,
            UnitKind::Galley,
            ship,
            ship,
            ship,
        ]
        .into_iter()
        .enumerate()
        {
            let u = spawn(w, C, kind, 8 + i as u32);
            w.edit_unit(u, |u| u.tribe = Some(t));
            members.push(u);
        }
        let reserve = members.pop().unwrap();
        w.edit_tribe(t, |t| {
            t.boldness = 40;
            t.raided.push(report(city));
        });
        (t, members, reserve)
    });
    let cmd = choose(&sim, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Raid(RaidOrder::MusterRaid {
            tribe: t,
            recruits: members.clone()
        })
    );
    let mut all = members;
    all.push(reserve);
    assert!(
        sim.validate(
            C,
            &Command::Raid(RaidOrder::MusterRaid {
                tribe: t,
                recruits: all
            })
        )
        .is_err()
    );
    sim.execute(C, cmd).unwrap();
    let tribe = &sim.state().tribes()[t.index()];
    assert_eq!(tribe.needed, [0, 0, 1, 0]);
    assert!(tribe.expedition.is_none());
}

#[test]
fn rampage_prioritizes_an_unguarded_combat_district_then_a_passive_specialty() {
    for combat in [true, false] {
        let (mut sim, scout) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 7);
            found(w, B, 21);
            let center = *w
                .state()
                .districts()
                .get(w.state().board().district(plot(7)).unwrap())
                .unwrap();
            w.insert_district(District {
                city,
                plot: plot(8),
                kind: if combat {
                    DistrictKind::Encampment
                } else {
                    DistrictKind::Campus
                },
                hp: if combat { 100 } else { 0 },
                max_hp: if combat { 100 } else { 0 },
                ..center
            });
            let (t, scout) = camp(w, 14, 9);
            spawn(w, A, UnitKind::Warrior, 14);
            assert!(w.remove_camp(plot(14)));
            assert_eq!(w.state().tribes()[t.index()].rampage_target, Some(A));
            if !combat {
                w.set_terrain(plot(8), Terrain::Grassland, true);
            }
            scout
        });
        let cmd = choose(&sim, &mut NpcDriver::new());
        let expected = if combat {
            Command::Combat(CombatOrder::Attack {
                attacker: scout,
                mode: AttackMode::Melee,
                plot: plot(8),
            })
        } else {
            Command::Movement(MovementOrder::MoveUnit {
                unit: scout,
                to: plot(8),
            })
        };
        assert_eq!(cmd, expected);
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn distant_scout_prefers_the_lower_plot_index_at_equal_hex_distance() {
    let (sim, scout) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let (_, scout) = camp(w, 2, 11);
        for i in 0..192 {
            let p = PlotId::new(i);
            if p != plot(4) && p != plot(18) {
                remember(w, p);
            }
        }
        scout
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(10)
        })
    );
    // Regional goals remain private. Check the whole reachable prefix of
    // the westbound route, including the end of the first movement budget.
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = view.spatial_queries(Default::default());
    assert_eq!(q.barbarian_scout_regional_stop(scout), Some(plot(8)));
    assert!(q.take_path_to(scout, plot(4)).is_none());
}

#[test]
fn naval_steps_follow_the_live_controller_after_restore_without_saved_tribe_orders() {
    let (mut sim, (from, to, scout, city)) = scenario(PLAYERS, |w| {
        let (to, city) = naval(w);
        w.set_terrain(plot(4), Terrain::Grassland, false);
        w.place_camp(plot(4), 1);
        let from = w
            .start_tribe(
                plot(4),
                TribeName {
                    kind: TribeKind::Naval,
                    number: 2,
                },
            )
            .unwrap();
        // Annexation transfers outpost sight. The galley remembers both
        // sites without a visible land tile blocking the return order.
        w.claim_plot_for_city(city, plot(4));
        let other = w.state().board().city_owner(plot(22)).unwrap();
        w.claim_plot_for_city(other, plot(16));
        let scout = spawn(w, C, UnitKind::Galley, 12);
        w.edit_unit(scout, |u| u.tribe = Some(from));
        w.edit_tribe(from, |t| {
            t.scout = scout;
            t.report = Some(report(city))
        });
        for x in 2..=16 {
            remember(w, plot(x));
        }
        (from, to, scout, city)
    });
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    for x in [4, 16] {
        assert!(view.is_discovered(plot(x)));
        assert!(!view.is_visible(plot(x)));
    }
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(11)
        })
    );
    sim.execute(C, cmd).unwrap();
    assert!(ai.state().seats[C.index()].operations.is_empty());
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let mut s = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    w.edit_tribe(from, |t| {
        t.scout = UnitId::NONE;
        t.report = None
    });
    w.edit_tribe(to, |t| {
        t.scout = scout;
        t.report = Some(report(city))
    });
    w.edit_unit(scout, |u| u.tribe = Some(to));
    let mut sim = resume(s);
    let cmd = choose(&sim, &mut restored);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: scout,
            to: plot(12)
        })
    );
    sim.execute(C, cmd).unwrap();
}

#[test]
fn newly_assigned_galley_must_really_reach_the_second_ring() {
    let (mut sim, (tribe, unit)) = scenario(PLAYERS, |w| {
        let (tribe, city) = naval(w);
        let unit = spawn(w, C, UnitKind::Galley, 6);
        w.edit_unit(unit, |u| u.tribe = Some(tribe));
        let turn = w.state().turn();
        w.edit_tribe(tribe, |t| {
            t.last_recruit = Some(turn);
            t.expedition = Some(Expedition {
                target: report(city),
                assault: false,
                members: vec![unit],
                progress: ExpeditionProgress::Recruited,
            });
        });
        for x in 3..=16 {
            remember(w, plot(x));
        }
        (tribe, unit)
    });
    let advance = Command::Raid(RaidOrder::AdvanceExpedition { tribe });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    assert!(q.can_reach_ring_with_moves(unit, plot(3), 2));
    assert!(q.expedition_advance(tribe).is_none());
    assert!(sim.validate(C, &advance).is_err());
    let mut next = sim.snapshot();
    next.world_mut(&mut c6_sim::SimRuntime::setup()).set_turn(2);
    assert!(resume(next).validate(C, &advance).is_ok());
    let mut ai = NpcDriver::new();
    let step = choose(&sim, &mut ai);
    assert_eq!(
        step,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(5) })
    );
    sim.execute(C, step).unwrap();
    sim = resume(sim.snapshot());
    assert_eq!(choose(&sim, &mut ai), advance);
    sim.execute(C, advance).unwrap();
}

#[test]
fn naval_staging_uses_remembered_city_and_water_domains_without_uncovering_land() {
    let (sim, _) = scenario(PLAYERS, |w| {
        let (tribe, _) = naval(w);
        w.set_terrain(plot(18), Terrain::Coast, false);
        remember(w, plot(3));
        remember(w, plot(4));
        remember(w, plot(2));
        tribe
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let q = v.spatial_queries(Default::default());
    assert!(q.observed_naval_terrain(plot(3)));
    assert!(q.observed_naval_terrain(plot(4)));
    assert!(!q.observed_naval_terrain(plot(2)));
    assert!(v.is_visible(plot(17)));
    assert!(!v.is_discovered(plot(18)));
    assert!(!q.observed_naval_terrain(plot(18)));
}

#[test]
fn nearby_overrides_march_direction_but_extra_moves_do_not_expand_contact_radius() {
    for (fresh, contact, steps) in [
        (false, false, 5),
        (true, false, 5),
        (false, true, 5),
        (true, false, 4),
    ] {
        let (sim, unit) = scenario(PLAYERS, |w| {
            w.set_active_player(C);
            let city = found(w, A, 2);
            found(w, B, 22);
            let (tribe, scout) = camp(w, 18, 16);
            w.edit_unit(scout, |u| u.movement = MovementPoints::ZERO);
            let unit = spawn(w, C, UnitKind::Archer, 9);
            w.edit_unit(unit, |u| {
                u.tribe = Some(tribe);
                u.movement = MovementPoints::from_whole(steps);
                u.movement_start = u.movement;
            });
            let turn = w.state().turn();
            w.edit_tribe(tribe, |t| {
                t.last_recruit = fresh.then_some(turn);
                t.expedition = Some(Expedition {
                    target: ScoutReport {
                        plot: plot(2),
                        ..report(city)
                    },
                    assault: false,
                    members: vec![unit],
                    progress: ExpeditionProgress::Recruited,
                });
            });
            spawn(w, B, UnitKind::Warrior, 14);
            if contact {
                // A spent team member can spot an opponent even though only the
                // archer can make an attack from the original team's rear.
                let other = spawn(w, C, UnitKind::Warrior, 13);
                w.edit_unit(other, |u| {
                    u.tribe = Some(tribe);
                    u.movement = MovementPoints::ZERO;
                    u.attacks_remaining = 0;
                });
                w.edit_tribe(tribe, |t| {
                    t.expedition.as_mut().unwrap().members.push(other)
                });
            }
            for x in 2..=16 {
                remember(w, plot(x));
            }
            unit
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.is_visible(plot(14)));
        assert_eq!(v.base_moves(unit), Some(2));
        let cmd = choose(&sim, &mut NpcDriver::new());
        // Ordinary movement emits one step. The attack volley emits a
        // path to a firing position. Check the direction of the first step.
        let first = match &cmd {
            Command::Movement(MovementOrder::MoveUnit { unit: id, to }) if *id == unit => *to,
            Command::Movement(MovementOrder::MoveVia {
                unit: id,
                via,
                destination,
            }) if *id == unit => via.first().copied().unwrap_or(*destination),
            _ => panic!("unexpected {cmd:?}"),
        };
        assert_eq!(
            first,
            plot(if (fresh || contact) && steps >= 5 {
                10
            } else {
                8
            }),
            "fresh={fresh} contact={contact} steps={steps} {cmd:?}"
        );
    }
}

#[test]
fn first_contact_on_the_march_is_not_a_war_declaration() {
    let (mut sim, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (tribe, scout) = camp(w, 16, 17);
        w.edit_unit(scout, |u| u.movement = MovementPoints::ZERO);
        let unit = spawn(w, C, UnitKind::Archer, 10);
        w.edit_unit(unit, |u| u.tribe = Some(tribe));
        w.edit_tribe(tribe, |t| {
            t.expedition = Some(Expedition {
                target: report(city),
                assault: false,
                members: vec![unit],
                progress: ExpeditionProgress::Recruited,
            });
        });
        spawn(w, A, UnitKind::Warrior, 7);
        for x in 3..=10 {
            remember(w, plot(x));
        }
        unit
    });
    let mut driver = NpcDriver::new();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.is_at_war(A));
    assert!(!v.is_visible(plot(7)));
    let first = choose(&sim, &mut driver);
    assert_eq!(
        first,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
    );
    sim.execute(C, first).unwrap();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.is_visible(plot(7)));
    assert!(v.can_attack(unit, AttackMode::Ranged, plot(7)));
    let shot = Command::Combat(CombatOrder::Attack {
        attacker: unit,
        mode: AttackMode::Ranged,
        plot: plot(7),
    });
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(driver.state()).unwrap()).unwrap(),
    );
    // A fresh assessment here would authorize the shot and abandon
    // the original march. The existing team had no enemy contacts.
    let step = choose(&sim, &mut driver);
    assert_eq!(
        step,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(8) })
    );
    assert_eq!(choose(&resume(sim.snapshot()), &mut restored), step);
    assert_eq!(driver.state(), restored.state());
    let mut next = sim.snapshot();
    next.world_mut(&mut c6_sim::SimRuntime::setup())
        .set_turn(sim.state().turn() + 1);
    assert_eq!(choose(&resume(next), &mut restored), shot);
}

#[test]
fn expedition_players_are_already_hostile_even_before_first_contact() {
    for kind in [PlayerKind::Barbarian, PlayerKind::FreeCities] {
        let (sim, ()) = scenario(&[PlayerKind::Major, PlayerKind::Major, kind], |w| {
            found(w, A, 3);
            found(w, B, 22);
            if kind == PlayerKind::FreeCities {
                found(w, C, 12);
            }
            w.set_active_player(C);
        });
        for (actor, other) in [(A, C), (C, A)] {
            let v = PlayerView::from_simulator(&sim, actor).unwrap();
            assert!(v.is_at_war(other));
            assert!(!v.can_declare_war(other));
        }
    }
}

#[test]
fn deployment_prefers_the_targets_region_across_reload_and_restricts_the_relation() {
    use c6_view::DeploymentRegion;
    let (sim, (unit, scout)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, scout) = camp(w, 16, 17);
        w.edit_unit(scout, |u| u.movement = MovementPoints::ZERO);
        let unit = spawn(w, C, UnitKind::Warrior, 9);
        w.edit_unit(unit, |u| u.tribe = Some(t));
        w.edit_tribe(t, |t| {
            t.expedition = Some(Expedition {
                target: report(city),
                members: vec![unit],
                assault: false,
                progress: ExpeditionProgress::Recruited,
            })
        });
        let mut labels = vec![2; 192];
        labels[plot(3).index()] = 1;
        labels[plot(3 + 24).index()] = 1;
        w.set_map_regions(labels, vec![false, true]);
        for x in 3..=18 {
            remember(w, plot(x));
            remember(w, plot(x + 24));
        }
        (unit, scout)
    });
    let restored = resume(sim.snapshot());
    let run = |sim: &Simulator| {
        let v = PlayerView::from_simulator(sim, C).unwrap();
        let mut q = v.spatial_queries(Default::default());
        assert!(v.has_observed_region(plot(3)));
        assert!(!v.has_observed_region(plot(2)));
        assert!(q.observed_stop(unit, plot(2)).is_none());
        assert_eq!(
            v.deployment_region(q.observed_stop(unit, plot(4)).unwrap()),
            Some(DeploymentRegion::Distinct)
        );
        assert_eq!(
            v.deployment_region(q.observed_stop(unit, plot(3 + 24)).unwrap()),
            Some(DeploymentRegion::Same)
        );
        assert_eq!(
            v.deployment_region(q.observed_stop(unit, plot(5)).unwrap()),
            None
        );
        assert_eq!(
            v.deployment_region(q.observed_stop(scout, plot(4)).unwrap()),
            None
        );
        let other = PlayerView::from_simulator(sim, A).unwrap();
        assert_eq!(
            other.deployment_region(q.observed_stop(unit, plot(4)).unwrap()),
            None
        );
        let mut ai = NpcDriver::new();
        let cmd = choose(sim, &mut ai);
        let json = serde_json::to_value(ai.state()).unwrap();
        assert_eq!(
            json["seats"][C.index()]["routes"][0]["goal"],
            serde_json::to_value(plot(3 + 24)).unwrap(),
            "{cmd:?}"
        );
        cmd
    };
    assert_eq!(run(&sim), run(&restored));
}

#[test]
fn distant_raid_fallback_skips_a_builders_plot_without_revealing_the_builder() {
    let r = stock_rules();
    let archer = r
        .units
        .iter()
        .find(|d| d.key == "barbarian_horse_archer")
        .unwrap()
        .kind;
    let (sim, (unit, scout)) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let city = found(w, A, 3);
        found(w, B, 22);
        let (t, scout) = camp(w, 16, 17);
        w.edit_unit(scout, |u| u.movement = MovementPoints::ZERO);
        let unit = spawn(w, C, archer, 11);
        w.edit_unit(unit, |u| u.tribe = Some(t));
        spawn(w, A, UnitKind::Builder, 4);
        w.edit_tribe(t, |t| {
            t.expedition = Some(Expedition {
                target: report(city),
                members: vec![unit],
                assault: false,
                progress: ExpeditionProgress::Recruited,
            })
        });
        w.set_map_regions(vec![1; 192], vec![false]);
        for x in 3..=18 {
            remember(w, plot(x));
        }
        remember(w, plot(4 + 24));
        (unit, scout)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(!v.is_visible(plot(4)));
    let mut q = v.spatial_queries(Default::default());
    let stop = q.observed_stop(unit, plot(4)).unwrap();
    assert!(!v.allows_deployment_station(&stop));
    assert!(v.allows_deployment_station(&q.observed_stop(scout, plot(4)).unwrap()));
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    let json = serde_json::to_value(ai.state()).unwrap();
    assert_eq!(
        json["seats"][C.index()]["routes"][0]["goal"],
        serde_json::to_value(plot(4 + 24)).unwrap(),
        "{cmd:?}"
    );
}

#[test]
fn first_turn_exposure_checks_refill_edge_and_leaves_normal_routes_intact() {
    let (sim, unit) = scenario(PLAYERS, |w| {
        w.set_active_player(C);
        let unit = spawn(w, C, UnitKind::Warrior, 7);
        for x in 1..=7 {
            remember(w, plot(x));
        }
        unit
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    let mut influence = vec![0; v.plot_count()];
    for x in [4, 5, 6] {
        influence.fill(0);
        for p in v.ring(plot(7), (7 - x) as u16) {
            influence[p.index()] = 1;
        }
        assert!(q.route_avoiding(unit, plot(2), &influence, false).is_none());
        assert!(q.route(unit, plot(2)).is_some());
        assert!(q.route_avoiding(unit, plot(2), &influence, true).is_some());
    }
    influence.fill(0);
    influence[plot(3).index()] = 1;
    assert!(q.route_avoiding(unit, plot(2), &influence, false).is_some());
    influence.fill(0);
    influence[plot(6).index()] = 1;
    let detour = q.route_avoiding(unit, plot(2), &influence, false).unwrap();
    assert_ne!(detour[0].plot, plot(6));
}

#[test]
fn free_city_deployment_uses_the_independent_city_and_water_exposure() {
    use c6_sim::state::entities::{FreeCity, Retaliation};
    use c6_view::DeploymentRegion;
    let (sim, unit) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::FreeCities],
        |w| {
            w.set_active_player(C);
            let city = found(w, A, 3);
            let home = found(w, C, 15);
            w.player_facts_mut(C)
                .unwrap()
                .techs
                .insert(TechKind::Shipbuilding.index());
            let unit = spawn(w, C, UnitKind::Warrior, 9);
            w.edit_city(home, |c| {
                c.identity.independent = Some(Box::new(FreeCity {
                    roster: vec![unit],
                    retaliation: Some(Retaliation {
                        sequence: 1,
                        attacker: A,
                        city,
                        plot: plot(3),
                        cancelled: false,
                        waiting: None,
                        members: Some(vec![unit]),
                    }),
                    ..Default::default()
                }))
            });
            w.set_terrain(plot(10), Terrain::Coast, false);
            for x in 3..=15 {
                remember(w, plot(x));
            }
            let mut labels = vec![1; 192];
            labels[plot(10).index()] = 0;
            w.set_camp_regions(labels);
            unit
        },
    );
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    assert_eq!(
        v.deployment_region(q.observed_stop(unit, plot(14)).unwrap()),
        Some(DeploymentRegion::Same)
    );
    assert_eq!(
        v.deployment_region(q.observed_stop(unit, plot(4)).unwrap()),
        None
    );
    let mut danger = vec![0; v.plot_count()];
    danger[plot(10).index()] = 1;
    // The direct embark is unsafe. A route around the shore may
    // eventually return to this hex after the first-turn restriction.
    assert_eq!(v.remembered_plot(plot(10)).unwrap().terrain, Terrain::Coast);
    if let Some(detour) = q.route_avoiding(unit, plot(10), &danger, true) {
        assert!(
            detour.len() > 1 && detour[detour.len() - 2].turn > 0,
            "{detour:?}"
        );
        assert_eq!(detour.last().unwrap().plot, plot(10));
    }
    assert_eq!(q.route(unit, plot(10)).unwrap().len(), 1);
}

#[test]
fn projected_arrival_executes_the_march_before_pillage_even_after_reload() {
    let (mut sim, (tribe, unit)) = scenario(PLAYERS, |w| {
        let (tribe, city) = naval(w);
        let unit = spawn(w, C, UnitKind::Galley, 6);
        w.edit_unit(unit, |u| u.tribe = Some(tribe));
        w.edit_tribe(tribe, |t| {
            t.expedition = Some(Expedition {
                target: report(city),
                assault: false,
                members: vec![unit],
                progress: ExpeditionProgress::Recruited,
            });
        });
        for x in 3..=16 {
            remember(w, plot(x));
        }
        (tribe, unit)
    });
    let mut ai = NpcDriver::new();
    let advance = choose(&sim, &mut ai);
    assert_eq!(
        advance,
        Command::Raid(RaidOrder::AdvanceExpedition { tribe })
    );
    sim.execute(C, advance).unwrap();
    // Pillage itself would hold at distance three. The successful
    // approach still orders travel to the adjacent coastal station.
    for x in [5, 4] {
        ai = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
        let step = choose(&sim, &mut ai);
        assert_eq!(
            step,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) })
        );
        sim.execute(C, step).unwrap();
    }
}
