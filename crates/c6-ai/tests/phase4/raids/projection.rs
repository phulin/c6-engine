use super::*;
use c6_core::UnitKind;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn corridor(w: &mut WorldMut<'_>) {
    w.set_active_player(C);
    for i in 0..192 {
        if i / 24 != 3 {
            w.set_terrain(PlotId::new(i), Terrain::Mountain, false);
        }
    }
}
fn reveal(w: &mut WorldMut<'_>) {
    for x in 1..=18 {
        let p = plot(x);
        let memory = c6_sim::visibility::snapshot_plot_for_player(stock_rules(), w.state(), C, p);
        w.remember_plot(C, p, memory);
    }
}
fn watcher(w: &mut WorldMut<'_>, x: u32) {
    let observer = spawn(w, C, UnitKind::Scout, x);
    w.edit_unit(observer, |u| u.movement = MovementPoints::ZERO);
}

#[test]
fn visible_defender_at_only_predecessor_allows_future_projection_but_no_ordinary_move() {
    let (sim, u) = scenario(PLAYERS, |w| {
        corridor(w);
        let u = spawn(w, C, UnitKind::Warrior, 9);
        spawn(w, A, UnitKind::Warrior, 6);
        watcher(w, 4);
        reveal(w);
        u
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.is_visible(plot(6)));
    let mut q = v.spatial_queries(Default::default());
    assert!(q.route(u, plot(5)).is_none());
    assert!(q.route(u, plot(2)).is_none());
    let path = q.ordered(u, plot(5), MovePolicy::KNOWN).unwrap();
    assert_eq!(
        path.iter().map(|a| a.plot).collect::<Vec<_>>(),
        [plot(8), plot(7), plot(6), plot(5)]
    );
    assert_eq!(path[0].turn, 0);
    assert_eq!(path[1].turn, 0);
    assert!(path[2].turn > 0);
    assert!(q.route(u, plot(5)).is_none());
    assert!(q.observed_stop(u, plot(6)).is_none());
    assert!(
        q.reach(u, 2)
            .iter()
            .all(|a| a.plot.index() > plot(6).index())
    );
    let mut exposure = vec![0; 192];
    exposure[plot(6).index()] = 1;
    assert!(
        q.ordered(u, plot(5), MovePolicy::KNOWN.avoiding(&exposure))
            .is_none()
    );
    assert!(
        q.ordered(u, plot(5), MovePolicy::KNOWN.avoiding_water(&exposure))
            .is_some()
    );
}

#[test]
fn immediate_enemies_noncombatants_and_real_terrain_barriers_stay_blocked() {
    for (kind, x, barrier) in [
        (UnitKind::Warrior, 8, false),
        (UnitKind::Builder, 6, false),
        (UnitKind::Warrior, 6, true),
    ] {
        let (sim, u) = scenario(PLAYERS, |w| {
            corridor(w);
            let u = spawn(w, C, kind, 9);
            if barrier {
                w.set_terrain(plot(x), Terrain::Mountain, false);
            } else {
                spawn(w, A, UnitKind::Warrior, x);
            }
            watcher(w, 4);
            reveal(w);
            u
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let mut q = v.spatial_queries(Default::default());
        assert!(q.ordered(u, plot(5), MovePolicy::KNOWN).is_none());
        assert!(q.ordered(u, plot(5), MovePolicy::KNOWN).is_none());
        assert!(q.route(u, plot(5)).is_none());
    }
}

#[test]
fn ignored_future_stack_stays_illegal_on_the_current_turn() {
    let (sim, u) = scenario(PLAYERS, |w| {
        corridor(w);
        let u = spawn(w, C, UnitKind::Warrior, 9);
        spawn(w, C, UnitKind::Warrior, 8);
        spawn(w, C, UnitKind::Warrior, 5);
        reveal(w);
        u
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    assert!(!v.can_step(u, plot(8)));
    assert!(q.route(u, plot(5)).is_none());
    let projected = q.ordered(u, plot(5), MovePolicy::KNOWN).unwrap();
    assert_eq!(projected[0].turn, 0);
    assert!(!projected[0].can_stop);
    let last = projected.last().unwrap();
    assert!(last.turn > 0 && last.can_stop);
    assert!(q.route(u, plot(5)).is_none());
}

#[test]
fn observed_city_gate_preserves_ranged_and_bombard_district_restrictions() {
    for (kind, allowed) in [
        (UnitKind::Warrior, true),
        (UnitKind::Archer, false),
        (UnitKind::Catapult, false),
    ] {
        let (sim, u) = scenario(PLAYERS, |w| {
            corridor(w);
            found(w, A, 6);
            let u = spawn(w, C, kind, 9);
            watcher(w, 4);
            reveal(w);
            u
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let mut q = v.spatial_queries(Default::default());
        assert!(v.is_visible(plot(6)));
        assert!(q.route(u, plot(5)).is_none());
        assert_eq!(q.ordered(u, plot(5), MovePolicy::KNOWN).is_some(), allowed);
    }
}

#[test]
fn hidden_units_do_not_change_projection() {
    let run = |enemy: bool| {
        let (sim, u) = scenario(PLAYERS, |w| {
            corridor(w);
            let u = spawn(w, C, UnitKind::Warrior, 9);
            if enemy {
                spawn(w, A, UnitKind::Warrior, 5);
            }
            reveal(w);
            u
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(!v.is_visible(plot(5)));
        let path = v
            .spatial_queries(Default::default())
            .ordered(u, plot(4), MovePolicy::KNOWN)
            .unwrap()
            .to_vec();
        path
    };
    assert_eq!(run(true), run(false));
}

#[test]
fn expedition_issues_only_the_live_prefix_of_a_projected_route() {
    use c6_sim::state::{Expedition, ExpeditionProgress};
    let (mut sim, u) = scenario(PLAYERS, |w| {
        corridor(w);
        let target = found(w, A, 3);
        found(w, B, 21);
        let (t, scout) = camp(w, 16, 17);
        w.edit_unit(scout, |u| u.movement = MovementPoints::ZERO);
        let u = spawn(w, C, UnitKind::Warrior, 9);
        w.edit_unit(u, |u| u.tribe = Some(t));
        spawn(w, A, UnitKind::Warrior, 6);
        watcher(w, 5);
        w.edit_tribe(t, |t| {
            t.expedition = Some(Expedition {
                target: ScoutReport {
                    city: target,
                    plot: plot(3),
                    owner: A,
                    difficulty: Difficulty::Prince,
                },
                members: vec![u],
                assault: false,
                progress: ExpeditionProgress::Recruited,
            })
        });
        reveal(w);
        u
    });
    let mut ai = NpcDriver::new();
    let cmd = choose(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::MoveUnit {
            unit: u,
            to: plot(8)
        })
    );
    sim.execute(C, cmd).unwrap();
    let mut restored = NpcDriver::from_state(
        serde_json::from_slice(&serde_json::to_vec(ai.state()).unwrap()).unwrap(),
    );
    let issued = choose(&sim, &mut ai);
    assert_eq!(issued, choose(&resume(sim.snapshot()), &mut restored));
    assert_ne!(
        issued,
        Command::Movement(MovementOrder::MoveUnit {
            unit: u,
            to: plot(6)
        })
    );
    sim.execute(C, issued).unwrap();
}

#[test]
fn embarked_duel_remains_blocked_while_a_ship_can_project_through_a_defender() {
    for ship in [false, true] {
        let (sim, u) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::FreeCities],
            |w| {
                corridor(w);
                for x in 2..=18 {
                    w.set_terrain(plot(x), Terrain::Coast, false);
                }
                for owner in [A, C] {
                    w.player_facts_mut(owner)
                        .unwrap()
                        .techs
                        .insert(c6_core::TechKind::Shipbuilding.index());
                }
                let u = spawn(
                    w,
                    C,
                    if ship {
                        UnitKind::Galley
                    } else {
                        UnitKind::Warrior
                    },
                    11,
                );
                w.edit_unit(u, |u| u.embarked = !ship);
                let defender = spawn(w, A, UnitKind::Warrior, 6);
                w.edit_unit(defender, |u| u.embarked = true);
                spawn(w, C, UnitKind::Galley, 4);
                reveal(w);
                u
            },
        );
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.is_visible(plot(6)));
        let mut q = v.spatial_queries(Default::default());
        assert!(q.route(u, plot(5)).is_none());
        assert_eq!(q.ordered(u, plot(5), MovePolicy::KNOWN).is_some(), ship);
    }
}

#[test]
fn defender_on_expensive_first_edge_needs_a_real_refill_not_a_voluntary_wait() {
    for partial in [false, true] {
        let (sim, u) = scenario(PLAYERS, |w| {
            corridor(w);
            w.set_terrain(plot(8), Terrain::Grassland, true);
            let u = spawn(w, C, UnitKind::Warrior, 9);
            if partial {
                w.edit_unit(u, |unit| {
                    unit.movement = MovementPoints::from_whole(1);
                    unit.has_moved = true;
                });
            }
            spawn(w, A, UnitKind::Warrior, 8);
            reveal(w);
            u
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let mut q = v.spatial_queries(Default::default());
        let projected = q.ordered(u, plot(7), MovePolicy::KNOWN);
        if partial {
            let path = projected.unwrap();
            assert_eq!((path[0].plot, path[0].turn), (plot(8), 1));
        } else {
            assert!(projected.is_none());
        }
        assert!(!v.can_step(u, plot(8)));
        assert!(q.route(u, plot(7)).is_none());
    }
}
