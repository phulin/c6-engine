use super::*;
use c6_core::UnitKind;

fn human(w: &mut WorldMut<'_>) {
    w.player_mut(A)
        .unwrap()
        .set_human_difficulty(Some(c6_rules::Difficulty::Prince));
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
            let (primary, secondary) = s.exploration_regions(actor);
            assert_eq!(primary, &[1, 2]);
            assert_eq!(secondary, &[1, 3]);
        };
        check(w.state(), A);
        assert!(w.state().exploration_regions(B).0.is_empty());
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
    assert_eq!(saved.state().exploration_regions(A).0, &[1, 2]);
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
        sim.world(),
        view(&sim).actor(),
        unit
    ));
    assert!(!c6_sim::movement::exploration::can_automate_explore(
        sim.world(),
        B,
        unit
    ));
    let known = view(&sim).player().discovered.count_ones();
    issue(&mut sim, AutomateExplore { unit });
    let u = *view(&sim).own_unit(unit).unwrap();
    assert!(
        u.movement.is_zero()
            && u.has_moved
            && u.standing_order == StandingOrder::AutomateExploration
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
                5 => w.edit_unit(id, |u| u.xp = u.xp_for_next_level()),
                _ => {}
            }
            id
        });
        assert!(
            !c6_sim::movement::exploration::can_automate_explore(
                sim.world(),
                view(&sim).actor(),
                unit
            ),
            "case {case}"
        );
        assert!(
            sim.execute(A, Command::Movement(AutomateExplore { unit }))
                .is_err()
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
            w.edit_unit(id, |u| {
                u.standing_order = StandingOrder::AutomateExploration;
                u.movement = MovementPoints::ZERO;
                if !hostile {
                    u.xp = u.xp_for_next_level();
                }
            });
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
    let r = stock_rules();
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
            let m = c6_sim::visibility::snapshot_plot_for_player(r, w.state(), A, tile);
            w.update_player_sight(A, |p, _, _| {
                p.remembered[tile.index()] = m;
                p.discovered.insert(tile.index());
            });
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
    assert_eq!(sim.state().known_exploration_regions(A), &[1]);
    issue(&mut sim, MoveUnit { unit, to: plot(6) });
    assert!(view(&sim).is_discovered(plot(8)));
    let mut saved = restore(&sim);
    assert_eq!(saved.state().known_exploration_regions(A), &[1]);
    next(&mut saved);
    assert_eq!(saved.state().known_exploration_regions(A), &[1, 2]);
}

#[test]
fn explorer_sees_overlapping_storm_edges_on_discovered_ground_only() {
    use c6_rules::disasters::{Severity, Source};
    use c6_sim::state::disasters::{Occurrence, Storm};
    let (sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        human(w);
        spawn(w, A, UnitKind::Scout, 4);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(3 * 24 + 12);
        });
        {
            let c = w.climate_mut();
            let d = &mut c.disasters;
            for (source, x) in [(Source::Hurricane, 11), (Source::Blizzard, 13)] {
                let mut e = Occurrence::new(1, source, Severity::Major, plot(x));
                e.end_turn = 4;
                d.storms.push(Storm {
                    history: d.history.len(),
                    active: true,
                    turn_end_plots: vec![e.plot],
                    affected: vec![],
                    name: None,
                });
                d.history.push(e);
            }
        };
    });
    for s in [&sim, &restore(&sim)] {
        let v = view(s);
        assert!(!v.is_visible(plot(12)));
        assert_eq!(
            v.storms_at(plot(12)).map(|e| e.0).collect::<Vec<_>>(),
            [Source::Hurricane, Source::Blizzard]
        );
        assert!(!v.is_discovered(plot(11)));
        assert_eq!(v.storms_at(plot(11)).count(), 0);
    }
}
