use super::*;
use c6_core::UnitKind;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

#[test]
fn a_controlled_parent_retains_attack_movement_and_the_defender_ends_the_branch() {
    let (s, unit) = scenario(BARBS, |w| {
        for x in 3..=11 {
            for y in [2, 4] {
                w.set_terrain(PlotId::new(y * 24 + x), Terrain::Mountain, false);
            }
        }
        spawn(w, A, UnitKind::Warrior, 7);
        spawn(w, C, UnitKind::Builder, 9);
        spawn(w, C, UnitKind::Warrior, 5)
    });
    let v = PlayerView::from_simulator(&s, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    let reach = q.planning_reach(unit);
    assert_eq!(reach[0].plot, plot(5));
    assert_eq!(
        reach.iter().find(|a| a.plot == plot(6)).unwrap().remaining,
        MovementPoints::ONE
    );
    let defender = reach.iter().find(|a| a.plot == plot(7)).unwrap();
    assert_eq!(
        (defender.turn, defender.remaining),
        (0, MovementPoints::ZERO)
    );
    assert!(!q.planner_can_reach(unit, plot(8), 2, 0, false));
    assert!(q.take_path_to(unit, plot(7)).is_none());
    let origins = q.planned_positions(unit, AttackMode::Melee, plot(7), false);
    assert_eq!(origins.len(), 1);
    assert_eq!((origins[0].plot, origins[0].turn), (plot(6), 1));
    assert_eq!(
        q.ordered(unit, plot(7), MovePolicy::PREVIEW).unwrap()[0].remaining,
        MovementPoints::ONE
    );
    assert_eq!(q.planning_reach(unit)[0].plot, plot(5));
}

#[test]
fn civilian_planning_keeps_alternate_incoming_edges_for_a_ranged_captor() {
    let (mut s, (unit, target)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        (
            spawn(w, C, UnitKind::Archer, 10),
            spawn(w, A, UnitKind::Builder, 8),
        )
    });
    let v = PlayerView::from_simulator(&s, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    let choices = q.planned_positions(unit, AttackMode::Ranged, plot(8), true);
    assert_eq!((choices[0].plot, choices[0].turn), (plot(9), 1));
    assert!(choices.iter().any(|p| p.turn == 2 && p.plot != plot(9)));
    assert!(choices.iter().all(|p| v.distance(p.plot, plot(8)) == 1));
    let cmd = npc_order(&s, &mut NpcDriver::new());
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::AttackMove {
            unit,
            destination: plot(8)
        })
    );
    s.execute(C, cmd).unwrap();
    assert!(s.state().units().get(target).is_none());
}

#[test]
fn roads_extend_recruitment_beyond_setup_targets_but_cannot_restore_live_movement() {
    let (s, unit) = scenario(BARBS, |w| {
        for x in 4..=10 {
            w.set_route(plot(x), c6_core::RouteTier::Railroad);
        }
        let u = spawn(w, C, UnitKind::Warrior, 5);
        w.set_unit_movement(u, MovementPoints::QUARTER);
        w.set_unit_has_moved(u, true);
        spawn(w, C, UnitKind::Builder, 9);
        spawn(w, A, UnitKind::Archer, 10);
        u
    });
    let v = PlayerView::from_simulator(&s, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    assert!(q.planner_can_reach(unit, plot(10), 1, 0, false));
    assert!(
        q.planned_positions(unit, AttackMode::Melee, plot(10), false)
            .is_empty()
    );
    assert_eq!(
        q.ordered(unit, plot(8), MovePolicy::MOVE)
            .unwrap()
            .last()
            .unwrap()
            .turn,
        1
    );
    assert_eq!(v.own_unit(unit).unwrap().movement, MovementPoints::QUARTER);
    assert_eq!(
        q.planning_reach(unit)[0].remaining,
        MovementPoints::from_whole(2)
    );
}

#[test]
fn embarked_archer_must_reach_dry_land_to_offer_a_shot() {
    let (s, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_war(A, B, true);
        w.grant_tech(A, c6_core::TechKind::Shipbuilding);
        w.set_terrain(plot(6), Terrain::Coast, false);
        let u = spawn(w, A, UnitKind::Archer, 6);
        w.set_unit_embarked(u, true);
        spawn(w, B, UnitKind::Archer, 8);
        u
    });
    let v = PlayerView::from_simulator(&s, A).unwrap();
    let mut q = v.spatial_queries(Default::default());
    let origins = q.planned_positions(unit, AttackMode::Ranged, plot(8), false);
    assert!(origins.iter().all(|p| p.plot != plot(6)));
    assert!(origins.iter().any(|p| p.plot == plot(7)));
}

#[test]
fn a_planned_volley_removes_a_marksman_after_one_attack_across_a_checkpoint() {
    let rules = stock_rules();
    let (mut sim, archer) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        w.set_active_player(C);
        w.place_camp(plot(10), 1);
        spawn(w, A, UnitKind::Warrior, 8);
        let archer = spawn(w, C, UnitKind::Archer, 10);
        w.set_unit_attacks_remaining(archer, 2);
        for key in ["volley", "arrow_storm", "suppression", "expert_marksman"] {
            let k = rules.promotions.iter().find(|p| p.key == key).unwrap().kind;
            w.grant_unit_promotion(archer, k.index());
        }
        archer
    });
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&sim, &mut ai);
    assert_eq!(
        cmd,
        Command::Combat(CombatOrder::Attack {
            attacker: archer,
            mode: AttackMode::Ranged,
            plot: plot(8)
        })
    );
    sim.execute(C, cmd).unwrap();
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert!(v.can_attack(archer, AttackMode::Ranged, plot(8)));
    let mut restored = NpcDriver::from_state(
        bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
    );
    let next = npc_order(&sim, &mut ai);
    assert_eq!(next, npc_order(&sim, &mut restored));
    assert!(!matches!(next,Command::Combat(CombatOrder::Attack{attacker,..}) if attacker==archer));
}

#[test]
fn controlled_parents_cannot_continue_to_a_civilian_or_empty_stop() {
    let (s, u) = scenario(BARBS, |w| {
        for x in 3..=10 {
            for y in [2, 4] {
                w.set_terrain(PlotId::new(24 * y + x), Terrain::Mountain, false);
            }
        }
        let side = w
            .state()
            .board()
            .geometry()
            .neighbors_raw(plot(6))
            .into_iter()
            .find(|&p| {
                p != plot(5) && p != plot(7) && w.state().board().geometry().is_adjacent(p, plot(7))
            })
            .unwrap();
        w.set_terrain(side, Terrain::Grassland, false);
        spawn_at(w, A, UnitKind::Warrior, side);
        spawn(w, A, UnitKind::Builder, 7);
        spawn(w, C, UnitKind::Warrior, 5)
    });
    let v = PlayerView::from_simulator(&s, C).unwrap();
    let mut q = v.spatial_queries(Default::default());
    assert!(q.planner_can_reach(u, plot(6), 1, 0, true));
    assert!(!q.planner_can_reach(u, plot(7), 2, 0, false));
    assert!(
        q.planned_positions(u, AttackMode::Melee, plot(7), true)
            .is_empty()
    );
}

#[test]
fn civilian_recruitment_uses_railroad_reach_even_outside_the_attack_horizon() {
    let (mut s, (unit, target)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        for x in 5..=10 {
            w.set_route(plot(x), c6_core::RouteTier::Railroad);
        }
        w.set_active_player(C);
        spawn(w, C, UnitKind::Builder, 9);
        (
            spawn(w, C, UnitKind::Warrior, 5),
            spawn(w, A, UnitKind::Builder, 10),
        )
    });
    let mut ai = NpcDriver::new();
    let cmd = npc_order(&s, &mut ai);
    assert_eq!(
        cmd,
        Command::Movement(MovementOrder::AttackMove {
            unit,
            destination: plot(10)
        })
    );
    s.execute(C, cmd).unwrap();
    assert!(s.state().units().get(target).is_none());
}

#[test]
fn attack_planner_keeps_the_first_six_distinct_firing_positions() {
    let (s, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_war(A, B, true);
        let u = spawn(w, A, UnitKind::Archer, 6);
        spawn(w, B, UnitKind::Archer, 8);
        u
    });
    let v = PlayerView::from_simulator(&s, A).unwrap();
    let mut q = v.spatial_queries(Default::default());
    let origins = q.candidate_positions(unit, AttackMode::Ranged, plot(8), false);
    assert_eq!(origins.len(), 6);
    assert_eq!(origins[0].plot, plot(6));
    for (i, p) in origins.iter().enumerate() {
        assert!(!origins[..i].iter().any(|other| other.plot == p.plot));
    }
}
