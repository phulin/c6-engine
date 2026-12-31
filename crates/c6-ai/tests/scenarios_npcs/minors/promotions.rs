use super::npc_order;
use crate::*;
use PlayerKind::*;
use c6_ai::NpcDriver;
use c6_core::UnitKind;
use c6_view::ReconPriority;

fn promotion(name: &str) -> c6_core::PromotionKind {
    stock_rules()
        .promotions
        .iter()
        .find(|p| p.key == name)
        .unwrap()
        .kind
}

fn ready(w: &mut WorldMut<'_>, id: UnitId, earned: &[&str]) {
    for key in earned {
        w.grant_unit_promotion(id, promotion(key).index());
    }
    w.set_unit_level(id, earned.len() as u8);
    w.set_unit_xp(id, w.unit(id).xp_for_next_level());
}

fn recon(length: u32, water: bool, memory: Option<u16>) -> (Simulator, UnitId) {
    scenario(&[Major, Major, CityState], |w| {
        w.set_active_player(C);
        for i in 0..192 {
            let p = PlotId::new(i);
            let strip = (plot(5)..plot(5 + length)).contains(&p);
            w.set_terrain(
                p,
                if strip == water {
                    Terrain::Coast
                } else {
                    Terrain::Grassland
                },
                false,
            );
        }
        if let Some(region) = memory {
            let mut labels = vec![0; 192];
            labels[plot(18).index()] = region;
            w.set_camp_regions(labels);
            w.set_plot_discovered(C, plot(18), true);
        }
        let scout = spawn(w, C, UnitKind::Scout, 5);
        w.set_unit_embarked(scout, water);
        ready(w, scout, &["ranger"]);
        scout
    })
}

#[test]
fn recon_priority_obeys_exact_area_thresholds_and_selects_the_matching_bonus() {
    use ReconPriority::*;
    for water in [false, true] {
        for (length, expected, key) in [
            (12, Terrain, "alpine"),
            (11, Neutral, "sentry"),
            (4, Neutral, "sentry"),
            (3, Sight, "sentry"),
        ] {
            let (sim, id) = recon(length, water, None);
            let v = PlayerView::from_simulator(&sim, C).unwrap();
            assert_eq!(
                (5..5 + length).filter(|&x| v.is_visible(plot(x))).count(),
                3
            );
            assert_eq!(
                v.recon_promotion_priority(id),
                Some(expected),
                "{length} {water}"
            );
            assert_eq!(
                npc_order(&sim, &mut NpcDriver::new()),
                Command::Unit(UnitOrder::PromoteUnit {
                    unit: id,
                    promotion: promotion(key)
                })
            );
        }
    }
}

#[test]
fn remembered_plots_use_their_region_key_even_when_outside_the_visible_area() {
    // The background is area one. The water strip is area two.
    for (key, expected) in [(1, ReconPriority::Terrain), (2, ReconPriority::Neutral)] {
        let (sim, id) = recon(12, true, Some(key));
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.is_discovered(plot(18)) && !v.is_visible(plot(18)));
        assert_eq!(v.recon_promotion_priority(id), Some(expected));
    }
}

#[test]
fn only_own_eligible_minor_recon_receives_an_area_verdict() {
    let (sim, [a, b, c, d]) = scenario(&[Major, FreeCities, CityState], |w| {
        let a = spawn(w, A, UnitKind::Scout, 3);
        let b = spawn(w, B, UnitKind::Scout, 7);
        let c = spawn(w, C, UnitKind::Warrior, 11);
        for id in [a, b, c] {
            ready(w, id, &[]);
        }
        [a, b, c, spawn(w, C, UnitKind::Scout, 14)]
    });
    for (actor, id) in [(A, a), (B, a), (C, b), (C, c), (C, d)] {
        assert_eq!(
            PlayerView::from_simulator(&sim, actor)
                .unwrap()
                .recon_promotion_priority(id),
            None
        );
    }
    assert_eq!(
        PlayerView::from_simulator(&sim, B)
            .unwrap()
            .recon_promotion_priority(b),
        Some(ReconPriority::Terrain)
    );
}

#[test]
fn expert_crew_outscores_the_tier_floor_and_removes_the_occupation_delay() {
    let r = stock_rules();
    let bombard = r.units.iter().find(|d| d.key == "bombard").unwrap().kind;
    for has_crew in [false, true] {
        let (sim, id) = scenario(&[Major, Major, CityState], |w| {
            w.set_active_player(C);
            let id = spawn(w, C, bombard, 5);
            ready(w, id, &["grape_shot", "shrapnel"]);
            if has_crew {
                w.grant_unit_promotion(id, promotion("expert_crew").index());
                w.set_unit_level(id, 3);
            }
            id
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert_eq!(v.can_attack_after_moving(id), has_crew);
        let mut q = v.spatial_queries(Default::default());
        assert_eq!(q.occupation_positions(id, plot(6))[0].next_turn, !has_crew);
        if !has_crew {
            assert_eq!(
                npc_order(&sim, &mut NpcDriver::new()),
                Command::Unit(UnitOrder::PromoteUnit {
                    unit: id,
                    promotion: promotion("expert_crew")
                })
            );
        }
    }
}

#[test]
fn upgrade_in_strength_uses_the_acting_formation_and_observed_enemy_class() {
    use c6_rules::MilitaryFormation::*;
    // The strength comparison uses the hostile army count at the start
    // of activation. A unit first spotted by this survey only counts later.
    for (formation, war, contact, key) in [
        (Corps, true, false, "echelon"),
        (Corps, false, true, "echelon"),
        (Single, true, true, "echelon"),
        (Corps, true, true, "thrust"),
    ] {
        let (mut sim, id) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 2);
            found(w, B, 21);
            found(w, C, 10);
            w.set_active_player(C);
            let id = spawn(w, C, UnitKind::Spearman, 5);
            ready(w, id, &[]);
            w.set_unit_formation(id, formation);
            let enemy = spawn(w, A, UnitKind::Warrior, 12);
            if contact {
                w.record_contact(C, enemy);
            }
            w.set_met(A, C);
            w.set_war(A, C, war);
            id
        });
        assert_eq!(
            super::field::tactical(&mut sim, &mut NpcDriver::new()),
            Command::Unit(UnitOrder::PromoteUnit {
                unit: id,
                promotion: promotion(key)
            })
        );
    }
}

#[test]
fn tactical_promotion_clears_the_operation_once_and_revalidates_on_restore() {
    for order in [
        UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
            destination: plot(14),
            mode: c6_sim::state::MoveMode::Ordinary,
        }),
        UnitOrders::active(c6_sim::state::UnitOperation::Fortify),
        UnitOrders::active(c6_sim::state::UnitOperation::Alert),
    ] {
        let (mut sim, unit) = scenario(&[Major, Major, CityState], |w| {
            found(w, A, 2);
            found(w, B, 20);
            found(w, C, 10);
            w.set_active_player(C);
            let unit = spawn(w, C, UnitKind::Warrior, 10);
            ready(w, unit, &[]);
            w.set_unit_orders(unit, order);
            unit
        });
        let mut ai = NpcDriver::new();
        let cmd = super::field::tactical(&mut sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::ClearForPromotion { unit })
        );
        let mut saved = NpcDriver::from_state(
            bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap(),
        );
        let mut missed = saved.clone();
        let promote = Command::Unit(UnitOrder::PromoteUnit {
            unit,
            promotion: c6_core::PromotionKind::Battlecry,
        });
        assert_ne!(npc_order(&sim, &mut missed), promote);
        sim.execute(C, cmd).unwrap();
        let mut stale = sim.snapshot();
        stale
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_xp(unit, 0);
        assert_ne!(
            npc_order(&Simulator::from_snapshot(stale), &mut saved.clone()),
            promote
        );
        let mut restored = Simulator::from_snapshot(
            bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap(),
        );
        assert_eq!(npc_order(&restored, &mut saved), promote);
        assert_eq!(npc_order(&sim, &mut ai), promote);
        assert_eq!(ai.state(), saved.state());
        restored.execute(C, promote).unwrap();
        let promoted = restored.state().units().get(unit).unwrap();
        assert_eq!(promoted.level, 1);
        if matches!(
            order.kind(),
            Some(c6_sim::state::UnitOperation::MoveTo { .. })
        ) {
            assert_eq!(promoted.orders, UnitOrders::OPERATING);
        }
        assert_eq!(npc_order(&restored, &mut saved), Command::EndTurn);
    }
}

#[test]
fn homeland_promotions_do_not_issue_a_tactical_cancel() {
    let (mut sim, id) = scenario(&[Major, Major, CityState], |w| {
        found(w, A, 2);
        found(w, B, 20);
        found(w, C, 10);
        w.set_active_player(C);
        let id = spawn(w, C, UnitKind::Scout, 10);
        ready(w, id, &[]);
        w.set_unit_orders(
            id,
            UnitOrders::active(c6_sim::state::UnitOperation::MoveTo {
                destination: plot(15),
                mode: c6_sim::state::MoveMode::Ordinary,
            }),
        );
        id
    });
    let mut ai = NpcDriver::new();
    let cmd = super::field::tactical(&mut sim, &mut ai);
    assert_ne!(cmd, Command::Movement(MovementOrder::Cancel { unit: id }));
    assert!(!matches!(cmd, Command::Unit(UnitOrder::PromoteUnit { .. })));
}
