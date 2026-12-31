//! Several phases may run before the driver issues a command. Their spatial
//! queries all borrow the same immutable PlayerView and project the same
//! observed military influence, including friendly cover and visible cities.
use super::SpatialQueries;

#[derive(Default, Debug)]
pub(in crate::npc) struct Influence {
    values: Vec<u16>,
    #[cfg(test)]
    builds: usize,
}

impl Influence {
    /// Movement can alter blockers and firing sites without changing the
    /// visible enemy roster. Only storage survives a decision boundary.
    pub(in crate::npc) fn begin_decision(&mut self) {
        self.values.clear();
    }

    pub(in crate::npc) fn get(&mut self, q: &mut SpatialQueries<'_>) -> &[u16] {
        if self.values.is_empty() {
            q.observed_influence_into(&mut self.values);
            #[cfg(test)]
            {
                self.builds += 1;
            }
        }
        &self.values
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use crate::npc::{NpcDriver, tactics::Progress};
    use c6_core::{MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
    use c6_rules::barbarians::{TribeKind, TribeName};
    use c6_rules::{Terrain, stock_rules};
    use c6_sim::WorldMut;
    use c6_sim::state::{Board, GameState, Player, PlayerKind, StandingOrder, Unit};
    use c6_sim::{RaidOrder, Simulator};
    use c6_sim::{lifecycle, visibility};
    fn plot(x: u32) -> PlotId {
        PlotId::new(3 * 24 + x)
    }

    fn spawn(w: &mut WorldMut<'_>, owner: PlayerId, kind: UnitKind, x: u32) -> UnitId {
        let def = stock_rules().unit(kind);
        let mp = MovementPoints::from_whole(def.base_movement as u32);
        w.spawn_unit(Unit {
            id: UnitId::NONE,
            tribe: None,
            owner,
            kind,
            plot: plot(x),
            hp: 100,
            movement: mp,
            movement_start: mp,
            has_moved: false,
            moved_into_zoc: false,
            attacks_remaining: 1,
            charges: def.charges,
            xp: 0,
            level: 0,
            promotions: Default::default(),
            last_trade_partner: c6_core::PlayerId::NONE,
            promotion_choices: None,
            formation: Default::default(),
            escort: None,
            fortified_turns: 0,
            embarked: false,
            fuel_penalty: 0,
            standing_order: StandingOrder::None,
            avoid_capture: false,
            acted_this_turn: false,
            eligible_to_heal: true,
            religion: None,
        })
    }

    const BARB: PlayerId = PlayerId::new(1);
    fn position() -> (GameState, UnitId, UnitId) {
        let r = stock_rules();
        let mut s = GameState::new(
            7,
            7,
            200,
            Board::new(24, 8, false, Terrain::Grassland),
            r.content,
        );
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = s.world_mut(&mut context);
        let [enemy, barb, rival] = [PlayerKind::Major, PlayerKind::Barbarian, PlayerKind::Major]
            .map(|kind| {
                w.add_player(Player::new(
                    PlayerId::NONE,
                    format!("{kind:?}"),
                    kind,
                    192,
                    r.techs.len(),
                    r.civics.len(),
                    r.units.len(),
                    r.resources.len(),
                    c6_core::GovernmentKind::Chiefdom,
                ))
            });
        lifecycle::apply_found_city(&mut w, rival, UnitId::NONE, plot(23), "Other".into());
        w.set_active_player(barb);
        let city =
            lifecycle::apply_found_city(&mut w, enemy, UnitId::NONE, plot(18), "Base".into());
        w.set_war(enemy, barb, true);
        spawn(&mut w, enemy, c6_core::UnitKind::Warrior, 8);
        let guard = spawn(&mut w, barb, c6_core::UnitKind::Warrior, 9);
        let worker = spawn(&mut w, barb, c6_core::UnitKind::Builder, 10);
        w.place_camp(plot(2), 1);
        let tribe = w
            .start_tribe(
                plot(2),
                TribeName {
                    kind: TribeKind::Melee,
                    number: 1,
                },
            )
            .unwrap();
        let scout = spawn(&mut w, barb, c6_core::UnitKind::Scout, 3);
        w.set_unit_tribe(scout, Some(tribe));
        w.set_unit_hp(scout, 70);
        w.set_tribe_scout(tribe, scout);
        w.set_tribe_report(
            tribe,
            Some(c6_sim::state::ScoutReport {
                city,
                plot: plot(18),
                owner: enemy,
                difficulty: c6_rules::Difficulty::Prince,
            }),
        );
        (s, guard, worker)
    }

    fn restore(mut state: GameState) -> Simulator {
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        visibility::refresh_all(&mut w);
        Simulator::from_snapshot(
            bincode::deserialize(&bincode::serialize(&state).unwrap()).unwrap(),
        )
    }

    #[test]
    fn military_influence_includes_unseen_live_fire() {
        let (state, _, _) = position();
        let mut sim = restore(state);
        let p = plot(20);
        let danger = |sim: &Simulator| {
            let v = PlayerView::from_simulator(sim, BARB).unwrap();
            v.spatial_queries(Default::default()).observed_influence()[p.index()]
        };
        let mut w = sim.world_mut();
        w.set_plot_visible(BARB, p, false);
        w.set_plot_discovered(BARB, p, false);
        let before = danger(&sim);
        sim.world_mut()
            .set_feature(p, c6_rules::Feature::BurningWoods);
        assert_eq!(danger(&sim), before + 80);
    }

    #[test]
    fn warmed_targets_stops_and_influence_match_fresh_queries_after_edits() {
        let (state, guard, _) = position();
        let mut sim = restore(state);
        let enemy = sim.state().units_at(plot(8)).next().unwrap();
        let mut targets = Targets::default();
        let mut scratch = SpatialScratch::default();
        for step in 0..7 {
            match step {
                1 => sim.world_mut().set_unit_hp(enemy, 22),
                2 => sim.world_mut().move_unit(enemy, plot(7)),
                3 => sim.world_mut().move_unit(guard, plot(13)),
                4 => sim.world_mut().move_unit(guard, plot(9)),
                5 => sim.world_mut().set_war(BARB, PlayerId::new(0), false),
                6 => sim.world_mut().set_war(BARB, PlayerId::new(0), true),
                _ => {}
            }
            let v = PlayerView::from_simulator(&sim, BARB).unwrap();
            targets.invalidate();
            targets.observe(&v);
            let mut cold = Targets::default();
            cold.observe(&v);
            let enemies = |t: &Targets| {
                t.enemies
                    .iter()
                    .map(|e| (e.id, e.plot, e.hp))
                    .collect::<Vec<_>>()
            };
            assert_eq!(enemies(&targets), enemies(&cold));
            assert_eq!(targets.plots, cold.plots);
            let mut q = v.spatial_queries(scratch);
            let mut fresh = v.spatial_queries(Default::default());
            assert_eq!(
                q.observed_influence(),
                fresh.observed_influence(),
                "edit {step}"
            );
            assert_eq!(
                q.planning_reach(guard),
                fresh.planning_reach(guard),
                "edit {step}"
            );
            scratch = q.into_scratch(None);
        }
    }

    #[test]
    fn scout_regional_stop_prefers_current_region_then_known_regions() {
        for current_region in [true, false] {
            let (mut state, guard, worker) = position();
            let scout = state.tribes()[0].scout;
            let tribe = state.units().get(scout).unwrap().tribe.unwrap();
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = state.world_mut(&mut context);
            w.move_unit(scout, plot(14));
            w.move_unit(guard, plot(1));
            w.move_unit(worker, plot(4));
            w.set_tribe_report(tribe, None);
            let mut labels = vec![2; 192];
            labels[plot(14).index()] = 1;
            if current_region {
                labels[plot(21).index()] = 1;
            }
            w.set_camp_regions(labels);
            for i in 0..192 {
                let tile = PlotId::new(i);
                if tile == plot(11) || tile == plot(21) {
                    continue;
                }
                let memory = visibility::snapshot_plot_for_player(w.state(), BARB, tile);
                w.set_remembered_plot(BARB, tile, memory);
                w.set_plot_discovered(BARB, tile, true);
            }
            w.collect_exploration_regions(BARB);
            let sim = restore(state);
            let v = PlayerView::from_simulator(&sim, BARB).unwrap();
            let mut q = v.spatial_queries(Default::default());
            assert_eq!(q.barbarian_scout_regional_stop(guard), None);
            let stop = q.barbarian_scout_regional_stop(scout).unwrap();
            let goal = if current_region { plot(21) } else { plot(11) };
            assert!(v.distance(stop, goal) < v.distance(plot(14), goal));
            assert!(v.is_discovered(stop));
            let major = PlayerView::from_simulator(&sim, PlayerId::new(0)).unwrap();
            assert_eq!(
                major
                    .spatial_queries(Default::default())
                    .barbarian_scout_regional_stop(scout),
                None
            );
        }
    }

    #[test]
    fn scout_regional_path_does_not_publish_its_hidden_goal() {
        let (mut state, _, _) = position();
        let scout = state.tribes()[0].scout;
        let tribe = state.units().get(scout).unwrap().tribe.unwrap();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.set_tribe_report(tribe, None);
        let mut labels = vec![2; 192];
        labels[plot(3).index()] = 1;
        labels[plot(6).index()] = 1;
        w.set_camp_regions(labels);
        let sim = restore(state);
        let v = PlayerView::from_simulator(&sim, BARB).unwrap();
        let mut q = v.spatial_queries(Default::default());
        assert!(!v.is_discovered(plot(6)));
        assert_eq!(q.barbarian_scout_regional_stop(scout), Some(plot(5)));
        assert!(q.take_path_to(scout, plot(6)).is_none());
    }

    #[test]
    fn tribal_response_and_shelter_share_the_direct_observed_projection() {
        let (mut s, guard, _) = position();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(guard, plot(13));
        let sim = restore(s);
        let v = PlayerView::from_simulator(&sim, BARB).unwrap();
        let expected = v.spatial_queries(Default::default()).observed_influence();
        let mut scratch = SpatialScratch::default();
        let mut targets = Targets::default();
        let mut seat = MinorSeat::default();
        targets.observe(&v);
        assert_eq!(targets.influence.values.capacity(), 0);
        assert!(matches!(
            seat.tribe_command(&v, &mut scratch, &mut targets),
            Some(Command::Raid(RaidOrder::DeliverScoutReport { .. }))
        ));
        assert_eq!(targets.influence.values, expected);
        assert_eq!(targets.influence.builds, 1);
        let mut cold = Targets::default();
        cold.observe(&v);
        let reference =
            seat.clone()
                .shelter(&v, &mut cold, &mut v.spatial_queries(Default::default()));
        let shared = seat.shelter(&v, &mut targets, &mut v.spatial_queries(scratch));
        assert_eq!(shared, reference);
        assert_eq!(cold.influence.values, expected);
        assert_eq!(targets.influence.builds, 1);
    }

    #[test]
    fn every_decision_rechecks_friendly_blockers_fog_and_visible_city_fire_after_restore() {
        let (mut s, guard, worker) = position();
        let mut driver = NpcDriver::new();
        let seat = driver.state.seat_mut(BARB);
        seat.activation = Activation::new(s.turn());
        seat.activation.progress = Progress::Tribe;

        // Same actor, turn and enemy warrior. Only the first position
        // prevents the warrior reaching striking distance of the builder.
        for (index, (guard_x, worker_x, exposed, city)) in [
            (9, 10, false, false),
            (13, 10, true, false),
            (13, 17, false, true),
            (13, 13, false, false),
        ]
        .into_iter()
        .enumerate()
        {
            let mut context = c6_sim::SimRuntime::setup();
            let mut w = s.world_mut(&mut context);
            w.move_unit(guard, plot(guard_x));
            w.move_unit(worker, plot(worker_x));
            let sim = restore(s);
            let v = PlayerView::from_simulator(&sim, BARB).unwrap();
            let expected = v.spatial_queries(Default::default()).observed_influence();
            assert_eq!(expected[plot(10).index()] > 0, exposed);
            assert_eq!(expected[plot(17).index()] > 0, city);
            let mut fresh = driver.clone();
            let decision = driver.decide(&sim);
            assert_eq!(decision, fresh.decide(&sim));
            assert!(matches!(
                decision.command(),
                Command::Raid(RaidOrder::DeliverScoutReport { .. })
            ));
            assert_eq!(driver.targets.influence.values, expected);
            assert_eq!(driver.targets.influence.builds, index + 1);
            s = sim.snapshot();
        }
    }
    #[test]
    fn pending_holds_preempt_tribal_response_but_always_retain_the_field_review() {
        use crate::npc::dispatch::Review;
        let (mut s, guard, _) = position();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .move_unit(guard, plot(13));
        let sim = restore(s);
        let v = PlayerView::from_simulator(&sim, BARB).unwrap();
        let unit = PendingActor::for_unit(&v, &[], guard);
        let to = v.own_unit(guard).unwrap().plot;
        for (step, expected) in [
            (
                PendingStep::ScoutShelter(guard),
                MovementOrder::FortifyUnit { unit: guard },
            ),
            (
                PendingStep::FinishAt { unit, to },
                MovementOrder::FinishMoves { unit: guard },
            ),
        ] {
            let mut driver = NpcDriver::new();
            let a = &mut driver.state.seat_mut(BARB).activation;
            *a = Activation::new(v.turn());
            a.progress = Progress::Fortify {
                cursor: 1,
                reposition: false,
            };
            a.review = Review::Field;
            a.queue(step);
            let decision = driver.decide_from_view(&v);
            let cmd = decision.command().clone();
            assert_eq!(cmd, Command::Movement(expected));
            let a = &driver.state().seats[BARB.index()].activation;
            assert_eq!(a.review, Review::Field);
            let mut restored = NpcDriver::from_state(
                bincode::deserialize(&bincode::serialize(driver.state()).unwrap()).unwrap(),
            );
            let mut branch = Simulator::from_snapshot(sim.snapshot());
            branch.execute_decision(BARB, decision).unwrap();
            if matches!(step, PendingStep::ScoutShelter(_)) {
                let after = PlayerView::from_simulator(&branch, BARB).unwrap();
                let finish = restored.decide_from_view(&after);
                assert_eq!(
                    finish.command(),
                    &Command::Movement(MovementOrder::FinishMoves { unit: guard })
                );
                branch.execute_decision(BARB, finish).unwrap();
            }
            let after = PlayerView::from_simulator(&branch, BARB).unwrap();
            assert!(matches!(
                restored.decide_from_view(&after).command(),
                Command::Raid(RaidOrder::DeliverScoutReport { .. })
            ));
            assert!(matches!(
                restored.state().seats[BARB.index()].activation.progress,
                Progress::Fortify {
                    cursor: 1,
                    reposition: true
                }
            ));
        }
    }

    #[test]
    fn queued_transits_stay_with_their_steps_through_restore_and_mission_invalidation() {
        let (s, guard, builder) = position();
        let sim = restore(s);
        let v = PlayerView::from_simulator(&sim, BARB).unwrap();
        let mut seat = MinorSeat::default();
        let a = &mut seat.activation;
        a.progress = Progress::Movement(Default::default());
        a.movement().orders = Some(Vec::new());
        a.movement().exploration = Some(Default::default());
        let arrival = |x, can_stop, tunnel| Arrival {
            plot: plot(x),
            turn: 0,
            remaining: Default::default(),
            unit_remaining: Some(Default::default()),
            exit_cost: Default::default(),
            embarked: false,
            tunnel,
            can_stop,
            land_remaining: None,
        };
        let mut reserved = Vec::new();
        a.queue_arrivals(
            &v,
            v.own_unit(guard).unwrap(),
            &[arrival(10, false, false), arrival(11, true, false)],
            &mut reserved,
        );
        a.queue_arrivals(
            &v,
            v.own_unit(builder).unwrap(),
            &[arrival(14, true, true)],
            &mut reserved,
        );
        seat.finish_batch();
        let resume = |s: &MinorSeat| -> MinorSeat {
            bincode::deserialize(&bincode::serialize(s).unwrap()).unwrap()
        };
        let mut restored = resume(&seat);
        assert_eq!(
            restored.next_move(&v),
            Some(Command::Movement(MovementOrder::MoveVia {
                unit: guard,
                via: vec![plot(10)],
                destination: plot(11)
            }))
        );
        let mut resumed = resume(&restored);
        assert_eq!(
            resumed.next_move(&v),
            Some(Command::Movement(MovementOrder::MoveVia {
                unit: builder,
                via: vec![],
                destination: plot(14)
            }))
        );
        assert!(!resumed.activation.can_reposition());
        seat.activation.steps().last_mut().unwrap().assignment =
            Some(Mission::Patrol(None, plot(4)));
        let mut stale = resume(&seat);
        assert_eq!(stale.next_move(&v), None);
        assert_eq!(
            stale.activation.phase(),
            crate::npc::ActivationPhase::Exploration
        );
        assert!(stale.activation.movement().orders.is_none());
        assert!(resume(&stale).activation.can_reposition());
    }
}
