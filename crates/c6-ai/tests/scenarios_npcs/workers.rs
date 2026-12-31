use super::*;
use c6_ai::NpcDriver;
use c6_core::{ImprovementKind, ResourceKind, TechKind, UnitKind};

fn town(x: u32, setup: impl FnOnce(&mut WorldMut<'_>, CityId)) -> (Simulator, UnitId) {
    scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
        |w| {
            found(w, A, 2);
            found(w, B, 21);
            let city = found(w, C, 10);
            w.set_active_player(C);
            setup(w, city);
            spawn(w, C, UnitKind::Builder, x)
        },
    )
}

#[test]
fn prospective_resource_plot_is_valued_before_purchase_but_cannot_be_worked() {
    let p = plot(12);
    let (sim, builder) = town(12, |w, _| {
        w.set_resource(p, ResourceKind::Stone);
        w.grant_tech(C, TechKind::Mining);
        w.grant_tech(C, TechKind::Masonry);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.district_expansion_site(p));
    let (direct, clear) = v.worker_prospects(p);
    assert!(direct.contains(&ImprovementKind::Quarry));
    assert!(clear.unwrap().1.contains(&ImprovementKind::Farm));
    assert!(
        !v.legal_improvements(builder)
            .contains(&ImprovementKind::Quarry)
    );
    assert!(
        !v.worker_improvements_at(p)
            .contains(&ImprovementKind::Quarry)
    );
}

#[test]
fn worker_candidates_match_direct_placement_in_catalog_order() {
    use c6_rules::Feature;
    let p = plot(11);
    for (terrain, hills, feature, resource) in [
        (Terrain::Grassland, false, Feature::None, ResourceKind::Iron),
        (Terrain::Plains, true, Feature::Woods, ResourceKind::NONE),
        (Terrain::Desert, false, Feature::None, ResourceKind::Oil),
        (Terrain::Coast, false, Feature::None, ResourceKind::Oil),
        (Terrain::Coast, false, Feature::Lake, ResourceKind::Fish),
        (Terrain::Tundra, true, Feature::None, ResourceKind::NONE),
    ] {
        let (sim, builder) = town(11, |w, _| {
            w.set_terrain(p, terrain, hills);
            w.set_feature(p, feature);
            w.set_resource(p, resource);
            for tech in [TechKind::Mining, TechKind::Refining, TechKind::Sailing] {
                w.grant_tech(C, tech);
            }
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let r = v.rules();
        let direct: Vec<_> = r
            .available_improvements()
            .map(|d| d.kind)
            .filter(|&k| economy::can_build_improvement(sim.state(), C, builder, k).is_ok())
            .collect();
        assert_eq!(v.legal_improvements(builder), direct);
        let expected: Vec<_> = r
            .available_improvements()
            .map(|d| d.kind)
            .filter(|&k| v.worker_can_improve(p, k, None, true))
            .collect();
        assert_eq!(v.worker_prospects(p).0, expected);
    }
}

fn step(sim: &mut Simulator, ai: &mut NpcDriver) -> Command {
    for _ in 0..12 {
        let decision = ai.decide(sim);
        let cmd = decision.command().clone();
        if cmd == Command::EndTurn {
            return cmd;
        }
        sim.execute_decision(C, decision).unwrap();
        if matches!(cmd, Command::Movement(MovementOrder::SkipUnit { .. })) {
            continue;
        }
        if matches!(cmd, Command::Movement(_) | Command::Unit(_)) {
            return cmd;
        }
    }
    panic!("worker did not complete its activation")
}

#[test]
fn city_state_worker_values_luxury_over_an_empty_farm_and_resumes_on_arrival() {
    let (mut sim, builder) = town(10, |w, _| {
        w.set_resource(plot(11), ResourceKind::Silk);
        w.grant_tech(C, TechKind::Irrigation);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(
        v.worker_improvements_at(plot(11)),
        [ImprovementKind::Plantation]
    );
    assert!(v.worker_improvements_at(plot(2)).is_empty());
    let mut ai = NpcDriver::new();
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Movement(MovementOrder::MoveUnit {
            unit: builder,
            to: plot(11)
        })
    );
    let mut resumed = NpcDriver::from_state(ai.state().clone());
    let mut restored = Simulator::from_snapshot(sim.state().clone());
    let action = step(&mut sim, &mut ai);
    assert_eq!(
        action,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Plantation
        })
    );
    assert_eq!(action, step(&mut restored, &mut resumed));
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 2);
}

#[test]
fn city_state_worker_prefers_five_appeal_resort_to_farm() {
    let rules = stock_rules();
    let resort = rules
        .improvements
        .iter()
        .find(|d| d.seaside_resort)
        .unwrap();
    let (mut sim, builder) = town(11, |w, city| {
        fill_town(w, city, plot(11));
        w.grant_tech(C, resort.prereq_tech.unwrap());
        for p in w.state().board().geometry().neighbors_raw(plot(11)) {
            if p != plot(10) {
                w.set_improvement(p, ImprovementKind::NONE);
                w.set_terrain(p, Terrain::Coast, false);
            }
        }
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(v.worker_appeal(plot(11)), Some(5));
    assert_eq!(v.worker_appeal(plot(2)), None);
    assert_eq!(v.worker_appeal(PlotId::NONE), None);
    assert!(v.worker_improvements_at(plot(11)).contains(&resort.kind));
    assert_eq!(
        step(&mut sim, &mut NpcDriver::new()),
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: resort.kind
        })
    );
}

#[test]
fn city_state_worker_repairs_instead_of_buying_an_equal_yield_with_a_charge() {
    let (mut sim, builder) = town(9, |w, _| {
        w.set_improvement(plot(9), ImprovementKind::Farm);
        w.set_improvement_pillaged(plot(9), true);
    });
    assert_eq!(
        step(&mut sim, &mut NpcDriver::new()),
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::RepairImprovement
        })
    );
    assert!(!sim.state().board().is_improvement_pillaged(plot(9)));
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
}

#[test]
fn assigned_builder_repairs_underfoot_before_tactical_safety() {
    let (mut sim, builder) = town(9, |w, city| {
        w.set_war(A, C, true);
        // All reachable stops are owned. A farther neutral stop can
        // otherwise displace the city in the final distance comparison.
        for p in w
            .state()
            .board()
            .geometry()
            .neighborhood(plot(9), 2)
            .collect::<Vec<_>>()
        {
            w.claim_plot_for_city(city, p);
        }
        spawn(w, A, UnitKind::Warrior, 8);
        w.set_improvement(plot(9), ImprovementKind::Farm);
        w.set_improvement_pillaged(plot(9), true);
    });
    let mut ai = NpcDriver::new();
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::RepairImprovement
        })
    );
    assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    assert!(!sim.state().board().is_improvement_pillaged(plot(9)));
}

#[test]
fn city_state_worker_outside_ring_grab_requires_owned_rare_resource_and_marks_complete() {
    for (resource, expected) in [(ResourceKind::Silk, true), (ResourceKind::Cattle, false)] {
        let (mut sim, builder) = town(13, |w, city| {
            for p in w
                .state()
                .board()
                .geometry()
                .city_plots(plot(10))
                .collect::<Vec<_>>()
            {
                if w.state().board().city_owner(p) == Some(city) && p != plot(10) {
                    w.set_improvement(p, ImprovementKind::Farm)
                }
            }
            w.claim_plot_for_city(city, plot(14));
            w.set_resource(plot(14), resource);
            w.grant_tech(C, TechKind::Irrigation);
            w.grant_tech(C, TechKind::AnimalHusbandry);
        });
        let mut ai = NpcDriver::new();
        if expected {
            assert_eq!(
                step(&mut sim, &mut ai),
                Command::Movement(MovementOrder::MoveUnit {
                    unit: builder,
                    to: plot(14)
                })
            );
            assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
        }
        assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    }
}

fn fill_town(w: &mut WorldMut<'_>, city: CityId, except: PlotId) {
    for p in w
        .state()
        .board()
        .geometry()
        .city_plots(plot(10))
        .collect::<Vec<_>>()
    {
        if p != plot(10) && p != except && w.state().board().city_owner(p) == Some(city) {
            w.set_improvement(p, ImprovementKind::Farm)
        }
    }
}

fn resume(
    sim: &Simulator,
    actor: PlayerId,
    units: &[UnitId],
    edit: impl FnOnce(&mut WorldMut<'_>),
) -> Simulator {
    let mut state = sim.state().clone();
    let mut changes = c6_sim::SimRuntime::setup();
    let mut w = state.world_mut(&mut changes);
    w.set_active_player(actor);
    w.set_turn(sim.state().turn() + 1);
    for &id in units {
        w.set_unit_movement(id, w.unit(id).movement_start);
        w.set_unit_acted(id, false);
        w.set_unit_has_moved(id, false);
    }
    edit(&mut w);
    c6_sim::visibility::refresh_all(&mut w);
    Simulator::from_snapshot(state)
}

// Clearing a site can finish a recruit. Its field orders or garrison
// assignment precede the builder on the resumed activation.
fn after_clearing(sim: &mut Simulator, ai: &mut NpcDriver, builder: UnitId) -> Command {
    for _ in 0..4 {
        let command = step(sim, ai);
        match command {
            Command::Movement(
                MovementOrder::FortifyUnit { unit }
                | MovementOrder::FinishMoves { unit }
                | MovementOrder::MoveVia { unit, .. }
                | MovementOrder::MoveUnit { unit, .. },
            ) if unit != builder => {
                let recruit = sim.state().units().get(unit).unwrap();
                assert!(sim.rules().unit(recruit.kind).is_combat());
                if matches!(
                    command,
                    Command::Movement(MovementOrder::FinishMoves { .. })
                ) {
                    assert!(recruit.movement.is_zero());
                }
            }
            _ => return command,
        }
    }
    panic!("recruits did not yield to the reserved builder")
}

#[test]
fn city_state_worker_clears_one_blocker_then_builds_after_snapshot_and_turn_change() {
    use c6_sim::BuilderAction::*;
    // Intact Farms have a zero bid and can displace a locked Quarry.
    let (mut pending, builder) = town(11, |w, c| {
        fill_town(w, c, plot(11));
        w.set_resource(plot(11), ResourceKind::Stone);
        // Research precedes city planning. Keep Mining in the
        // forecast even when another opening ballot would win.
        w.set_current_tech(C, Some(TechKind::Mining));
        w.grant_tech(C, TechKind::Masonry);
    });
    let mut deferred = NpcDriver::new();
    assert_eq!(
        step(&mut pending, &mut deferred),
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: HarvestResource
        })
    );
    let view = PlayerView::from_simulator(&pending, C).unwrap();
    // Once Farm wins the type pass the site pass can select the
    // positive harvest-and-farm bid on the Stone itself.
    assert!(
        matches!(deferred.state().seats[C.index()].development.worker_goals(&view).as_slice(),[(ImprovementKind::Farm,p,value)] if *p==plot(11) && *value>0)
    );
    for (action, final_kind, charges) in [
        (RemoveFeature, ImprovementKind::Farm, 2),
        (HarvestResource, ImprovementKind::Farm, 2),
        (RemoveImprovement, ImprovementKind::Pasture, 3),
    ] {
        let (mut sim, builder) = town(11, |w, c| {
            fill_town(w, c, plot(11));
            match action {
                RemoveFeature => {
                    w.set_feature(plot(11), c6_rules::Feature::Woods);
                    w.grant_tech(C, TechKind::Mining);
                }
                HarvestResource => {
                    w.set_resource(plot(11), ResourceKind::Stone);
                    w.grant_tech(C, TechKind::Masonry);
                    // Move Mining outside the forecast to exercise the
                    // alternative harvest-and-farm order.
                    w.set_current_tech(C, Some(TechKind::Rocketry));
                }
                RemoveImprovement => {
                    // A farm predating the reveal needs replacement to
                    // supply mounted units with their strategic resource.
                    w.set_improvement(plot(11), ImprovementKind::Farm);
                    w.set_resource(plot(11), ResourceKind::Horses);
                    w.grant_tech(C, TechKind::AnimalHusbandry);
                    w.grant_tech(C, TechKind::HorsebackRiding);
                }
                _ => unreachable!(),
            }
        });
        let mut ai = NpcDriver::new();
        assert_eq!(
            step(&mut sim, &mut ai),
            Command::Unit(UnitOrder::BuilderAction { builder, action })
        );
        assert_eq!(sim.state().units().get(builder).unwrap().charges, charges);
        let mut next = resume(&sim, C, &[builder], |w| {
            // A more valuable site appearing next turn must not discard a valid reservation.
            w.set_improvement(plot(9), ImprovementKind::NONE);
            w.set_resource(plot(9), ResourceKind::Silk);
            w.grant_tech(C, TechKind::Irrigation);
        });
        let mut restored = NpcDriver::from_state(
            serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
        );
        assert_eq!(
            after_clearing(&mut next, &mut restored, builder),
            Command::Unit(UnitOrder::ImproveTile {
                builder,
                improvement: final_kind
            })
        );
        assert_eq!(next.state().board().improvement(plot(11)), Some(final_kind));
    }
}

#[test]
fn city_state_worker_nearest_builder_reserves_one_city_goal_and_rechecks_changed_sites() {
    let mut far = UnitId::NONE;
    let (mut sim, near) = town(10, |w, _| {
        far = spawn(w, C, UnitKind::Builder, 9);
        w.set_resource(plot(11), ResourceKind::Silk);
        w.grant_tech(C, TechKind::Irrigation);
    });
    let mut ai = NpcDriver::new();
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Movement(MovementOrder::MoveUnit {
            unit: near,
            to: plot(11)
        })
    );
    let mut invalidated = resume(&sim, C, &[near, far], |w| {
        w.set_improvement(plot(11), ImprovementKind::Plantation);
        w.set_resource(plot(9), ResourceKind::Silk);
    });
    let mut changed = ai.clone();
    // CityBuild::CheckForImprovement still sees the original one-use
    // tree until the manager retires it during this activation.
    assert_eq!(step(&mut invalidated, &mut changed), Command::EndTurn);
    let v = PlayerView::from_simulator(&invalidated, C).unwrap();
    assert!(
        changed.state().seats[C.index()]
            .development
            .worker_goals(&v)
            .is_empty()
    );
    let mut invalidated = resume(&invalidated, C, &[near, far], |_| {});
    assert_eq!(
        step(&mut invalidated, &mut changed),
        Command::Unit(UnitOrder::ImproveTile {
            builder: far,
            improvement: ImprovementKind::Plantation
        })
    );
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Unit(UnitOrder::ImproveTile {
            builder: near,
            improvement: ImprovementKind::Plantation
        })
    );
    assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    assert_eq!(sim.state().units().get(far).unwrap().plot, plot(9));
}

#[test]
fn city_state_worker_flood_and_eruption_recurrence_limit_improvement_lifetime() {
    let (sim, _) = town(10, |w, _| {
        w.set_feature(plot(9), c6_rules::Feature::Floodplains);
        w.set_floodplain(plot(9), 7, 0);
        w.set_feature(plot(12), c6_rules::Feature::Volcano);
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    // Standard intensity, 200 expected turns. Flooding combines 1.5
    // major and 1 severe event. Volcanoes include minor eruptions too.
    assert_eq!(v.improvement_horizon(plot(9), 100), Some(80));
    assert_eq!(v.improvement_horizon(plot(11), 100), Some(25));
    assert_eq!(v.improvement_horizon(plot(11), 10), Some(10));
    assert_eq!(v.improvement_horizon(plot(2), 100), None);
}

#[test]
fn city_state_worker_reservations_survive_other_minor_seats() {
    let (mut sim, (first, second)) = scenario(
        &[
            PlayerKind::Major,
            PlayerKind::Major,
            PlayerKind::CityState,
            PlayerKind::CityState,
        ],
        |w| {
            let d = PlayerId::new(3);
            found(w, A, 2);
            found(w, B, 22);
            let city = found(w, C, 10);
            found(w, d, 16);
            w.set_active_player(C);
            fill_town(w, city, plot(11));
            w.set_feature(plot(11), c6_rules::Feature::Woods);
            w.grant_tech(C, TechKind::Mining);
            w.set_improvement(plot(17), ImprovementKind::Farm);
            w.set_improvement_pillaged(plot(17), true);
            (
                spawn(w, C, UnitKind::Builder, 11),
                spawn(w, d, UnitKind::Builder, 17),
            )
        },
    );
    let mut ai = NpcDriver::new();
    assert!(matches!(
        step(&mut sim, &mut ai),
        Command::Unit(UnitOrder::BuilderAction {
            action: c6_sim::BuilderAction::RemoveFeature,
            ..
        })
    ));
    let d = PlayerId::new(3);
    let mut other = resume(&sim, d, &[second], |_| {});
    for _ in 0..12 {
        let decision = ai.decide(&other);
        if decision.command() == &Command::EndTurn {
            break;
        }
        other.execute_decision(d, decision).unwrap();
    }
    assert!(!other.state().board().is_improvement_pillaged(plot(17)));
    let mut again = resume(&other, C, &[first], |w| {
        w.set_improvement_pillaged(plot(9), true);
    });
    assert_eq!(
        after_clearing(&mut again, &mut ai, first),
        Command::Unit(UnitOrder::ImproveTile {
            builder: first,
            improvement: ImprovementKind::Farm
        })
    );
}

#[test]
fn intact_farms_displace_locked_plantation_until_irrigation() {
    let (mut sim, builder) = town(11, |w, city| {
        fill_town(w, city, plot(11));
        w.set_resource(plot(11), ResourceKind::Silk);
        w.grant_tech(C, TechKind::Pottery);
        w.set_current_tech(C, Some(TechKind::Irrigation));
        w.set_tech_progress(C, TechKind::Irrigation.index(), 4900);
    });
    let mut ai = NpcDriver::new();
    assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.worker_improvements_at(plot(11)).is_empty());
    assert_eq!(
        v.worker_prospects(plot(11)).0,
        [ImprovementKind::Plantation]
    );
    assert!(v.worker_prospects(plot(2)).0.is_empty());
    assert!(
        ai.state().seats[C.index()]
            .development
            .worker_goals(&v)
            .is_empty()
    );
    let mut next = resume(&sim, C, &[builder], |w| {
        w.grant_tech(C, TechKind::Irrigation);
        w.set_improvement_pillaged(plot(9), true);
    });
    assert_eq!(
        step(&mut next, &mut ai),
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Plantation
        })
    );
}

#[test]
fn city_state_worker_charges_the_lost_luxury_before_replacing_an_improvement() {
    let (mut sim, _) = town(11, |w, city| {
        fill_town(w, city, plot(11));
        w.set_improvement(plot(11), ImprovementKind::Farm);
        w.set_resource(plot(11), ResourceKind::Silk);
        w.grant_tech(C, TechKind::Irrigation);
    });
    assert_eq!(step(&mut sim, &mut NpcDriver::new()), Command::EndTurn);
}

#[test]
fn city_state_worker_gets_a_new_site_immediately_after_completing_a_farm() {
    let (mut sim, builder) = town(10, |_, _| {});
    let mut ai = NpcDriver::new();
    assert!(
        matches!(step(&mut sim,&mut ai),Command::Movement(MovementOrder::MoveUnit { unit,.. }) if unit==builder)
    );
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Farm
        })
    );
    let mut ai = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    let mut sim = resume(&sim, C, &[builder], |_| {});
    assert!(
        matches!(step(&mut sim,&mut ai), Command::Movement(MovementOrder::MoveUnit{unit,..}|MovementOrder::MoveVia{unit,..}) if unit == builder)
    );
}

#[test]
fn city_state_worker_travels_to_woods_while_waiting_for_mining() {
    let (mut sim, builder) = town(9, |w, city| {
        fill_town(w, city, plot(11));
        w.set_feature(plot(11), c6_rules::Feature::Woods);
        w.set_current_tech(C, Some(TechKind::Pottery));
    });
    let mut ai = NpcDriver::new();
    // As in Ayutthaya's opening, a single point remains at the city.
    // Entering the woods requires the next turn's full movement.
    for (to, remaining) in [(10, MovementPoints::ONE), (11, MovementPoints::ZERO)] {
        assert_eq!(
            step(&mut sim, &mut ai),
            Command::Movement(MovementOrder::MoveUnit {
                unit: builder,
                to: plot(to)
            })
        );
        assert_eq!(
            sim.state().units().get(builder).unwrap().movement,
            remaining
        );
        sim = resume(&sim, C, &[builder], |_| {});
        ai = NpcDriver::from_state(ai.state().clone());
    }
    assert_eq!(step(&mut sim, &mut ai), Command::EndTurn);
    let view = PlayerView::from_simulator(&sim, C).unwrap();
    let development = &ai.state().seats[C.index()].development;
    let goals = development.worker_goals(&view);
    assert_eq!(goals.len(), 1);
    assert_eq!((goals[0].0, goals[0].1), (ImprovementKind::Farm, plot(11)));
    assert_eq!(
        development.clearance_goals(&view).collect::<Vec<_>>(),
        [(TechKind::Mining, goals[0].2)]
    );
    assert_eq!(sim.state().units().get(builder).unwrap().charges, 3);
    let mut unlocked = resume(&sim, C, &[builder], |w| {
        w.grant_tech(C, TechKind::Mining);
    });
    assert_eq!(
        step(&mut unlocked, &mut ai),
        Command::Unit(UnitOrder::BuilderAction {
            builder,
            action: c6_sim::BuilderAction::RemoveFeature
        })
    );
}

#[test]
fn city_state_worker_keeps_its_adjacent_build_position_on_arrival() {
    let site = plot(11);
    let (mut sim, builder) = town(9, |w, city| {
        fill_town(w, city, site);
        w.set_terrain(site, Terrain::Mountain, false);
        w.grant_civic(C, c6_core::CivicKind::ProfessionalSports);
        for p in w
            .state()
            .board()
            .geometry()
            .neighborhood(site, 1)
            .collect::<Vec<_>>()
        {
            if p != plot(10) && p != site {
                w.set_terrain(p, Terrain::Mountain, false);
            }
        }
    });
    let mut ai = NpcDriver::new();
    assert_eq!(
        step(&mut sim, &mut ai),
        Command::Movement(MovementOrder::MoveUnit {
            unit: builder,
            to: plot(10)
        })
    );
    let mut resumed = NpcDriver::from_state(ai.state().clone());
    assert_eq!(
        step(&mut sim, &mut resumed),
        Command::Unit(UnitOrder::ImproveAdjacent {
            builder,
            plot: site,
            improvement: ImprovementKind::SkiResort,
        })
    );
}
