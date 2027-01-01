//! Directed combat branches with live placement, fog and restored NPC orders.
use super::duel_promotions::{duel, kind, veteran};
use super::*;
use c6_ai::{MatchSnapshot, NpcDriver};
use c6_core::UnitKind;
use c6_rules::Leader;
use c6_sim::combat::CombatTarget;

fn strike(attacker: UnitId, plot: PlotId) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        plot,
        mode: AttackMode::Melee,
    })
}

#[test]
fn neutral_territory_filters_approaches_before_any_attack_roll() {
    let r = stock_rules();
    for (open, center) in [(true, false), (false, false), (true, true)] {
        let (mut sim, (a, b)) = scenario(&[PlayerKind::Major; 3], |w| {
            found(w, A, 2);
            found(w, B, 20);
            let c = found(w, C, if center { 8 } else { 12 });
            if !center {
                w.claim_plot_for_city(c, plot(8));
            }
            w.set_met(A, C);
            w.set_war(A, B, true);
            w.grant_civic(C, r.border_civic.unwrap());
            w.set_open_borders(C, A, open);
            w.set_open_borders(C, B, true);
            let a = spawn(w, A, UnitKind::Warrior, 7);
            let b = spawn(w, B, UnitKind::Warrior, 8);
            w.set_unit_hp(b, 1);
            (a, b)
        });
        let legal = open && !center;
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let p = plot(8);
        assert_eq!(v.visible_field_target(p), Some(CombatTarget::Unit(b)));
        assert_eq!(v.can_attack(a, AttackMode::Melee, p), legal);
        assert_eq!(v.iter_legal_attacks(a).any(|o| o.target_plot == p), legal);
        let mut q = v.spatial_queries(Default::default());
        assert_eq!(
            q.attack_origins(a, AttackMode::Melee, p, 1)
                .contains(&plot(7)),
            legal
        );
        assert_eq!(
            q.attack_positions(a, AttackMode::Melee, p)
                .iter()
                .any(|o| o.plot == plot(7)),
            legal
        );
        let cmd = strike(a, p);
        assert_eq!(sim.validate(A, &cmd).is_ok(), legal);
        let old = sim.snapshot();
        assert_eq!(sim.execute(A, cmd).is_ok(), legal);
        if legal {
            assert_eq!(sim.state().units().get(a).unwrap().plot, p);
        } else {
            assert_eq!(sim.state(), &old);
        }
    }
}

#[test]
fn duel_guard_defeat_clears_support_and_recapture_creates_a_second_fresh_builder() {
    let (mut sim, (from, to, guard, ram, builder, winner, retaker)) = duel(|w, [from, to, far]| {
        let guard = spawn_at(w, B, UnitKind::Warrior, to);
        let ram = spawn_at(w, B, UnitKind::BatteringRam, to);
        let builder = spawn_at(w, B, UnitKind::Builder, to);
        w.link_escort(guard, builder);
        w.link_escort(guard, ram);
        w.set_unit_hp(builder, 71);
        w.set_unit_charges(builder, 1);
        w.set_unit_hp(guard, 1);
        let winner = spawn_at(w, A, UnitKind::Infantry, from);
        veteran(w, winner, &["battlecry"]);
        let retaker = spawn_at(w, B, kind("mechanized_infantry"), far);
        (from, to, guard, ram, builder, winner, retaker)
    });
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.visible_field_target(to), Some(CombatTarget::Unit(guard)));
    assert!(!v.can_step(winner, to));
    assert!(
        v.spatial_queries(Default::default())
            .attack_origins(winner, AttackMode::Melee, to, 1)
            .contains(&from)
    );
    let xp = sim.state().units().get(winner).unwrap().xp;
    sim.execute(A, strike(winner, to)).unwrap();
    let s = sim.state();
    for id in [guard, ram, builder] {
        assert!(s.units().get(id).is_none());
    }
    let u = s.units().get(winner).unwrap();
    assert_eq!(u.plot, to);
    assert!(u.has_promotion(c6_core::PromotionKind::Battlecry) && u.xp > xp);
    let first = s
        .units()
        .iter()
        .find(|(_, u)| u.plot == to && u.kind == UnitKind::Builder)
        .unwrap()
        .0;
    assert_eq!(s.captured_from(first), Some(B));
    let mut branch = sim.snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = branch.world_mut(&mut context);
    w.set_active_player(B);
    w.set_unit_hp(winner, 1);
    let mut sim = Simulator::from_snapshot(branch);
    sim.execute(B, strike(retaker, to)).unwrap();
    let s = sim.state();
    assert!(s.units().get(first).is_none());
    let (id, u) = s
        .units()
        .iter()
        .find(|(_, u)| u.plot == to && u.kind == UnitKind::Builder)
        .unwrap();
    assert_ne!(id, builder);
    assert_eq!(s.captured_from(id), Some(A));
    assert_eq!(
        (u.owner, u.charges, u.hp, u.level, u.xp, u.escort),
        (B, 1, 71, 0, 0, None)
    );
    assert!(u.movement.is_zero() && u.acted_this_turn);
}

#[test]
fn occupied_prize_cancels_only_the_attackers_placement() {
    let (mut sim, (a, b, ram, builder)) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 17);
        w.set_war(A, B, true);
        w.set_leader(A, Some(Leader::GenghisKhan));
        let a = spawn(w, A, UnitKind::Horseman, 7);
        let b = spawn(w, B, UnitKind::Horseman, 8);
        veteran(w, b, &["caparison"]);
        w.set_unit_hp(b, 1);
        let ram = spawn(w, B, UnitKind::BatteringRam, 8);
        let builder = spawn(w, B, UnitKind::Builder, 8);
        w.link_escort(b, builder);
        w.link_escort(b, ram);
        w.set_gameplay_rng(capture_seed(AttackMode::Melee, 50));
        (a, b, ram, builder)
    });
    attack(&mut sim, a, 8);
    let s = sim.state();
    assert_eq!(s.units().get(a).unwrap().plot, plot(7));
    for id in [b, ram, builder] {
        assert!(s.units().get(id).is_none());
    }
    for k in [UnitKind::Horseman, UnitKind::Builder] {
        let (id, u) = s
            .units()
            .iter()
            .find(|(_, u)| u.plot == plot(8) && u.kind == k)
            .unwrap();
        assert_eq!(s.captured_from(id), Some(B));
        assert_eq!((u.owner, u.level, u.xp, u.escort), (A, 0, 0, None));
        assert_eq!(u.promotions, Default::default());
        assert!(u.movement.is_zero());
    }
}

#[test]
fn duel_priority_target_is_distinct_from_the_visible_guard_and_loses_the_order_in_fog() {
    let (mut sim, (a, guard, ram, to)) = duel(|w, [from, _, to]| {
        let a = spawn_at(w, A, kind("spec_ops"), from);
        let guard = spawn_at(w, B, UnitKind::Infantry, to);
        let ram = spawn_at(w, B, UnitKind::BatteringRam, to);
        w.link_escort(guard, ram);
        w.set_unit_hp(ram, 65);
        (a, guard, ram, to)
    });
    let cmd = Command::Combat(CombatOrder::PriorityTarget {
        attacker: a,
        plot: to,
    });
    let mut fog = sim.snapshot();
    fog.world_mut(&mut c6_sim::SimRuntime::setup())
        .clear_visible(A);
    let hidden = Simulator::from_snapshot(fog);
    let v = PlayerView::from_simulator(&hidden, A).unwrap();
    assert!(v.visible_field_target(to).is_none());
    assert!(hidden.validate(A, &cmd).is_err());
    let v = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(v.visible_field_target(to), Some(CombatTarget::Unit(guard)));
    let rng = sim.state().rng().gameplay;
    sim.execute(A, cmd).unwrap();
    let s = sim.state();
    assert_eq!(s.rng().gameplay, rng);
    assert!(s.units().get(ram).is_none());
    assert_eq!(s.units().get(guard).unwrap().escort, None);
    assert_eq!(s.units().get(guard).unwrap().hp, 100);
}

#[test]
fn duel_barbarian_guard_kill_and_captive_orders_replay_from_each_snapshot() {
    let (mut sim, (actor, a, b, worker, to)) = duel(|w, [from, to, _]| {
        let actor = w
            .state()
            .players()
            .iter()
            .find(|(_, p)| p.kind == PlayerKind::Barbarian)
            .unwrap()
            .0;
        let a = spawn_at(w, actor, UnitKind::Swordsman, from);
        let b = spawn_at(w, A, UnitKind::Warrior, to);
        let worker = spawn_at(w, A, UnitKind::Builder, to);
        w.link_escort(b, worker);
        w.set_unit_hp(b, 1);
        w.set_active_player(actor);
        (actor, a, b, worker, to)
    });
    let mut ai = NpcDriver::new();
    let rng = sim.state().rng().policy;
    let mut captive = None;
    for step in 0..=3 {
        let save = MatchSnapshot {
            state: sim.snapshot(),
            npc_ai: ai.state().clone(),
            policy_rng: rng,
        };
        let restored: MatchSnapshot =
            bincode::deserialize(&bincode::serialize(&save).unwrap()).unwrap();
        assert!(save == restored);
        let mut other = Simulator::from_snapshot(restored.state);
        let mut copy = NpcDriver::from_state(restored.npc_ai);
        let decision = ai.decide(&sim);
        let replay = copy.decide(&other);
        assert_eq!(decision, replay);
        assert_eq!(ai.state(), copy.state());
        assert_eq!(rng, restored.policy_rng);
        let cmd = decision.command().clone();
        sim.validate(actor, &cmd).unwrap();
        match step {
            // Tactical::ExecuteAttack issues MoveTo with the attack flag.
            0 => assert_eq!(
                cmd,
                Command::Movement(MovementOrder::AttackMove {
                    unit: a,
                    destination: to,
                })
            ),
            // Make Formation precedes the attempt to find a camp.
            1 => assert_eq!(
                cmd,
                Command::Movement(MovementOrder::Escort {
                    guard: a,
                    charge: captive.unwrap()
                })
            ),
            2 => assert_eq!(
                cmd,
                Command::Raid(c6_sim::RaidOrder::EndEscort {
                    captor: a,
                    civilian: captive.unwrap(),
                })
            ),
            _ => {
                assert_eq!(cmd, Command::EndTurn);
                break;
            }
        }
        sim.execute_decision(actor, decision).unwrap();
        other.execute_decision(actor, replay).unwrap();
        assert_eq!(sim.state(), other.state());
        if step == 0 {
            let s = sim.state();
            assert!(s.units().get(b).is_none() && s.units().get(worker).is_none());
            assert_eq!(s.units().get(a).unwrap().plot, to);
            captive = s.units().iter().find_map(|(id, u)| {
                (u.plot == to
                    && u.kind == UnitKind::Builder
                    && u.owner == actor
                    && s.captured_from(id) == Some(A))
                .then_some(id)
            });
            assert!(captive.is_some());
        }
    }
}

#[test]
fn loaded_carrier_loses_the_plane_but_stops_the_melee_advance() {
    use c6_sim::state::air::Base;
    let r = stock_rules();
    for loaded in [false, true] {
        let (mut sim, (carrier, plane, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 3);
            found(w, B, 18);
            for x in 5..=7 {
                w.set_terrain(plot(x), Terrain::Coast, false);
            }
            let carrier = spawn(w, A, UnitKind::AircraftCarrier, 5);
            let attacker = spawn(w, B, kind("destroyer"), 6);
            w.set_unit_hp(carrier, 1);
            let def = r.unit(UnitKind::Fighter);
            if let Some(k) = def.prereq_resource {
                w.change_resource_stock(A, k, i32::from(def.resource_cost));
            }
            economy::complete_item(
                w,
                home,
                c6_sim::state::ProductionItem::Unit(UnitKind::Fighter),
            );
            let plane = w.state().flights().last().unwrap().unit;
            w.reset_unit_movement(plane);
            w.set_war(A, B, true);
            (carrier, plane, attacker)
        });
        if loaded {
            sim.execute(
                A,
                Command::Air(c6_sim::combat::air::Order::Rebase {
                    unit: plane,
                    base: Base::Carrier(carrier),
                }),
            )
            .unwrap();
        }
        let mut state = sim.snapshot();
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_active_player(B);
        let mut sim = Simulator::from_snapshot(state);
        let v = PlayerView::from_simulator(&sim, B).unwrap();
        assert_eq!(
            v.visible_target(AttackMode::Melee, plot(5)),
            Some(CombatTarget::Unit(carrier))
        );
        sim.execute(B, strike(attacker, plot(5))).unwrap();
        let s = sim.state();
        assert!(s.units().get(carrier).is_none());
        assert_eq!(s.units().get(plane).is_none(), loaded);
        assert_eq!(
            s.units().get(attacker).unwrap().plot,
            plot(if loaded { 6 } else { 5 })
        );
    }
}

#[test]
fn two_independent_blockers_cannot_offer_a_single_firing_swap() {
    for double in [false, true] {
        let (sim, (a, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 19);
            w.set_war(A, B, true);
            let a = spawn(w, A, UnitKind::Archer, 5);
            let other = spawn(w, A, UnitKind::Warrior, 6);
            if double {
                spawn(w, A, UnitKind::Spearman, 6);
            }
            spawn(w, B, UnitKind::Warrior, 8);
            (a, other)
        });
        let v = PlayerView::from_simulator(&sim, A).unwrap();
        let mut q = v.spatial_queries(Default::default());
        // A direct swap can leave a crowded stack. A firing assignment
        // requires the named partner to vacate the entire firing slot.
        assert!(v.can_swap_units(a, other));
        let offered = q
            .attack_positions(a, AttackMode::Ranged, plot(8))
            .iter()
            .find(|o| o.plot == plot(6));
        assert_eq!(offered.and_then(|o| o.occupant), (!double).then_some(other));
    }
}

#[test]
fn stacked_noncombatants_leave_a_pillage_target_and_both_resolve_on_entry() {
    let (mut sim, (a, ram, worker)) = scenario(
        &[PlayerKind::Major, PlayerKind::Major, PlayerKind::Barbarian],
        |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            w.claim_plot_for_city(home, plot(9));
            w.set_improvement(plot(9), c6_core::ImprovementKind::Mine);
            let worker = spawn(w, A, UnitKind::Builder, 9);
            let ram = spawn(w, A, UnitKind::BatteringRam, 9);
            let a = spawn(w, C, UnitKind::Warrior, 10);
            // A lone support unit on the opposite side competes with
            // the mine. Neither occupant of the mine is a lone target.
            spawn(w, A, UnitKind::BatteringRam, 11);
            w.set_active_player(C);
            (a, ram, worker)
        },
    );
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(v.visible_field_target(plot(9)), None);
    let mut ai = NpcDriver::new();
    let order = ai.decide(&sim);
    assert_eq!(
        order.command(),
        &Command::Movement(MovementOrder::MoveUnit {
            unit: a,
            to: plot(9)
        })
    );
    sim.execute_decision(C, order).unwrap();
    let s = sim.state();
    assert!(s.units().get(ram).is_none() && s.units().get(worker).is_none());
    let capture = s.barbarian_captures().first().unwrap();
    assert_eq!(capture.captor, a);
    assert_eq!(s.captured_from(capture.civilian), Some(A));
    assert_eq!(s.units().get(capture.civilian).unwrap().plot, plot(9));
}
