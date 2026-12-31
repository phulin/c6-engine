use super::*;
use c6_core::UnitKind;

fn human(w: &mut WorldMut<'_>) {
    w.set_human_difficulty(A, Some(c6_rules::Difficulty::Prince));
}

#[test]
fn exploration_region_history_follows_city_radius_chokes_and_ownership_even_after_loss() {
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let mut labels = vec![1; 192];
        labels[plot(8).index()] = 2;
        labels[plot(9).index()] = 3;
        labels[plot(4).index()] = 0;
        w.set_linked_regions(labels, vec![true; 4], vec![[1, 2], [2, 3], [3, 4]]);
        let city = found(w, A, 5);
        let check = |s: &GameState, actor| {
            let [primary, secondary, _] = s.exploration_regions(actor);
            assert!(primary.iter_ones().eq([1, 2]));
            assert!(secondary.iter_ones().eq([1, 3]));
        };
        check(w.state(), A);
        assert_eq!(w.state().exploration_regions(B)[0].count_ones(), 0);
        w.transfer_city(city, B);
        check(w.state(), A);
        check(w.state(), B);
        w.transfer_city(city, A);
        w.remove_city(city);
        check(w.state(), A);
        check(w.state(), B);
    });
    let saved = restore(&sim);
    assert_eq!(
        saved.state().exploration_regions(B),
        sim.state().exploration_regions(B)
    );
    assert!(
        saved.state().exploration_regions(A)[0]
            .iter_ones()
            .eq([1, 2])
    );
}

#[test]
fn human_exploration_runs_resumes_and_cancels_without_exposing_a_queued_goal() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        spawn(w, A, UnitKind::Settler, 1);
        spawn(w, B, UnitKind::Settler, 22);
        spawn(w, A, UnitKind::Warrior, 11)
    });
    assert!(c6_sim::movement::exploration::can_automate_explore(
        sim.state(),
        view(&sim).actor(),
        unit
    ));
    assert!(!c6_sim::movement::exploration::can_automate_explore(
        sim.state(),
        B,
        unit
    ));
    let known = view(&sim).player().discovered.count_ones();
    issue(&mut sim, AutomateExplore { unit });
    let u = *view(&sim).own_unit(unit).unwrap();
    assert!(
        u.movement.is_zero()
            && u.has_moved
            && u.orders == UnitOrders::active(c6_sim::state::UnitOperation::Explore)
    );
    assert!(view(&sim).player().discovered.count_ones() > known);
    assert!(
        sim.snapshot()
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .take_waypoints(unit)
            .is_empty()
    );
    let mut saved = restore(&sim);
    let mut stopped = restore(&sim);
    issue(&mut stopped, Cancel { unit });
    next(&mut stopped);
    assert_eq!(view(&stopped).own_unit(unit).unwrap().plot, u.plot);
    assert!(c6_sim::movement::orders::ready_to_move(
        stopped.state(),
        view(&stopped).actor(),
        unit
    ));
    next(&mut saved);
    next(&mut sim);
    assert_ne!(view(&sim).own_unit(unit).unwrap().plot, u.plot);
    assert_eq!(saved.snapshot(), sim.snapshot());
}

#[test]
fn exploration_eligibility_rejects_nonhumans_civilians_huts_escorts_danger_and_promotions() {
    for case in 0..6 {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            if case != 0 {
                human(w);
            }
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 22);
            let id = spawn(
                w,
                A,
                if case == 1 {
                    UnitKind::Builder
                } else {
                    UnitKind::Warrior
                },
                10,
            );
            match case {
                2 => w.place_village(plot(11)),
                3 => {
                    let other = spawn(w, A, UnitKind::Builder, 10);
                    w.link_escort(id, other);
                }
                4 => {
                    w.set_war(A, B, true);
                    spawn(w, B, UnitKind::Warrior, 11);
                }
                5 => w.set_unit_xp(id, w.unit(id).xp_for_next_level()),
                _ => {}
            }
            id
        });
        assert!(
            !c6_sim::movement::exploration::can_automate_explore(
                sim.state(),
                view(&sim).actor(),
                unit
            ),
            "case {case}"
        );
        assert!(
            !sim.submit_operation(A, Command::Movement(AutomateExplore { unit }))
                .unwrap()
        );
    }
}

#[test]
fn queued_exploration_stops_on_promotion_or_danger_before_spending_movement() {
    for hostile in [true, false] {
        let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
            human(w);
            spawn(w, A, UnitKind::Settler, 1);
            spawn(w, B, UnitKind::Settler, 22);
            if hostile {
                w.set_war(A, B, true);
                spawn(w, B, UnitKind::Warrior, 11);
            }
            let id = spawn(w, A, UnitKind::Scout, 10);
            w.set_unit_orders(
                id,
                UnitOrders::active(c6_sim::state::UnitOperation::Explore),
            );
            w.set_unit_movement(id, MovementPoints::ZERO);
            if !hostile {
                w.set_unit_xp(id, w.unit(id).xp_for_next_level());
            };
            id
        });
        next(&mut sim);
        assert!(c6_sim::movement::orders::ready_to_move(
            sim.state(),
            view(&sim).actor(),
            unit
        ));
        assert_eq!(view(&sim).own_unit(unit).unwrap().plot, plot(10));
    }
}

#[test]
fn first_move_explores_current_region_before_closer_other_land() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        let mut regions = vec![2; 192];
        regions[plot(10).index()] = 1;
        regions[plot(17).index()] = 1;
        w.set_camp_regions(regions);
        spawn(w, A, UnitKind::Settler, 0);
        spawn(w, B, UnitKind::Settler, 22);
        let id = spawn(w, A, UnitKind::Warrior, 10);
        for i in 0..192 {
            let tile = PlotId::new(i);
            if tile == plot(4) || tile == plot(17) {
                continue;
            }
            let m = c6_sim::visibility::snapshot_plot_for_player(w.state(), A, tile);
            w.set_remembered_plot(A, tile, m);
            w.set_plot_discovered(A, tile, true);
        }
        id
    });
    issue(&mut sim, AutomateExplore { unit });
    assert_eq!(view(&sim).own_unit(unit).unwrap().plot, plot(12));
}

#[test]
fn first_productive_road_wins_until_strictly_more_new_tiles_are_found() {
    let mut choice = c6_sim::movement::exploration::Outlook::default();
    for (x, new, unseen, road) in [
        (1, 6, 8, false),
        (2, 2, 4, true),
        (3, 2, 8, true),
        (4, 3, 7, false),
        (5, 1, 4, true),
    ] {
        choice.consider(plot(x), new, unseen, road);
    }
    assert_eq!(choice.choices(), (Some(plot(4)), Some(plot(1))));
}

#[test]
fn known_exploration_regions_refresh_on_activation_and_remain_fixed_midturn() {
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        let mut regions = vec![1; 192];
        regions[plot(8).index()] = 2;
        regions[plot(14).index()] = 3;
        w.set_camp_regions(regions);
        spawn(w, A, UnitKind::Settler, 0);
        spawn(w, B, UnitKind::Settler, 22);
        spawn(w, A, UnitKind::Warrior, 5)
    });
    next(&mut sim);
    assert!(sim.state().exploration_regions(A)[2].iter_ones().eq([1]));
    issue(&mut sim, MoveUnit { unit, to: plot(6) });
    assert!(view(&sim).is_discovered(plot(8)));
    let mut saved = restore(&sim);
    assert!(saved.state().exploration_regions(A)[2].iter_ones().eq([1]));
    next(&mut saved);
    assert!(
        saved.state().exploration_regions(A)[2]
            .iter_ones()
            .eq([1, 2])
    );
}

#[test]
fn one_discovered_tile_reveals_each_overlapping_weather_footprint() {
    use c6_rules::disasters::{Severity, Source};
    use c6_sim::state::disasters::{Occurrence, Storm};
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        spawn(w, A, UnitKind::Scout, 4);
        w.set_plot_discovered(A, c6_core::PlotId::new((3 * 24 + 12) as u32), true);
        let history = w.add_disaster_history(Occurrence::new(
            1,
            Source::Drought,
            Severity::Major,
            plot(11),
        ));
        w.add_drought_record(c6_sim::state::disasters::Drought {
            history,
            active: true,
            plots: [
                plot(11),
                plot(12),
                plot(10),
                plot(9),
                plot(8),
                plot(14),
                plot(15),
            ],
        });
        for (source, x) in [(Source::Hurricane, 11), (Source::Blizzard, 13)] {
            let mut event = Occurrence::new(1, source, Severity::Major, plot(x));
            event.end_turn = 4;
            let history = w.add_disaster_history(event);
            w.add_storm_record(Storm {
                history,
                active: true,
                turn_end_plots: vec![event.plot],
                affected: vec![],
                name: None,
            });
        }
    });
    for s in [&sim, &restore(&sim)] {
        let v = view(s);
        assert!(!v.is_visible(plot(12)));
        assert_eq!(
            v.storms_at(plot(12)).map(|e| e.0).collect::<Vec<_>>(),
            [Source::Hurricane, Source::Blizzard]
        );
        assert!(!v.is_discovered(plot(11)));
        assert!(v.storms_at(plot(11)).any(|e| e.0 == Source::Hurricane));
        assert!(v.drought_at(plot(11)));
        assert!(!v.drought_at(plot(16)));
    }
}
