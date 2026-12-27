use super::*;

fn resume(ai: &NpcDriver) -> NpcDriver {
    NpcDriver::from_state(bincode::deserialize(&bincode::serialize(ai.state()).unwrap()).unwrap())
}

#[test]
fn ordinary_tactics_occupy_exposed_layers_and_resume_only_at_the_named_target() {
    let ids = stock_rules().1;
    for kind in [ids.trader, ids.missionary] {
        let (mut sim, (unit, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let target = spawn(w, A, kind, 9);
            if kind == ids.trader {
                w.add_trade_route(c6_state::TradeRoute {
                    owner: A,
                    origin: home,
                    destination: away,
                    trader_unit: target,
                    path: Vec::new(),
                    started_turn: 1,
                    turns_remaining: 5,
                });
            } else {
                let faith = crate::layers::religion(w, A, home);
                w.edit_unit(target, |u| u.religion = Some(faith));
            }
            w.set_active_player(C);
            (spawn(w, C, ids.warrior, 10), target)
        });
        let mut ai = NpcDriver::new();
        let cmd = npc_order(&sim, &mut ai);
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) })
        );
        sim.execute(C, cmd).unwrap();
        let mut copy = sim.snapshot();
        copy.world_mut(&mut DeltaLog::new())
            .move_unit(target, plot(6));
        let moved = Simulator::from_snapshot(copy);
        assert!(!matches!(
            npc_order(&moved, &mut resume(&ai)),
            Command::Combat(
                CombatOrder::PlunderTradeRoute { .. } | CombatOrder::CondemnHeretic { .. }
            )
        ));
        let cmd = npc_order(&sim, &mut resume(&ai));
        assert_eq!(cmd, npc_order(&sim, &mut ai));
        assert_eq!(
            cmd,
            Command::Combat(if kind == ids.trader {
                CombatOrder::PlunderTradeRoute { unit }
            } else {
                CombatOrder::CondemnHeretic { unit }
            })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(target).is_none());
        assert!(sim.state().trade_routes().is_empty());
    }
}

#[test]
fn plunder_follows_civilian_capture_and_requires_an_active_route() {
    let ids = stock_rules().1;
    for active in [false, true] {
        let (mut sim, (unit, target)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            let away = found(w, B, 21);
            let trader = spawn(w, A, ids.trader, 9);
            if active {
                w.add_trade_route(c6_state::TradeRoute {
                    owner: A,
                    origin: home,
                    destination: away,
                    trader_unit: trader,
                    path: Vec::new(),
                    started_turn: 1,
                    turns_remaining: 5,
                });
            }
            w.set_active_player(C);
            let target = spawn(w, A, ids.builder, 11);
            (spawn(w, C, ids.warrior, 10), target)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        let trader = v
            .iter_visible_foreign_units()
            .find(|u| u.kind == ids.trader)
            .unwrap();
        assert_eq!(v.visible_occupation_target(trader.id).is_some(), active);
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Movement(MovementOrder::MoveUnit { unit, to: plot(11) })
        );
        sim.execute(C, cmd).unwrap();
        assert!(sim.state().units().get(target).is_none());
    }
}

#[test]
fn dual_weapon_unit_prefers_legal_close_combat_then_uses_range_at_distance() {
    let (r, ids) = stock_rules();
    let immortal = r
        .units
        .iter()
        .find(|u| u.key == "persian_immortal")
        .unwrap()
        .kind;
    for (x, mode) in [(9, AttackMode::Melee), (8, AttackMode::Ranged)] {
        let (mut sim, unit) = scenario(BARBS, |w| {
            found(w, A, 2);
            found(w, B, 21);
            w.place_camp(plot(10), 1);
            spawn(w, A, ids.warrior, x);
            w.set_active_player(C);
            spawn(w, C, immortal, 10)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.can_attack(unit, AttackMode::Ranged, plot(x)));
        assert_eq!(v.can_attack(unit, AttackMode::Melee, plot(x)), x == 9);
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd,
            Command::Combat(CombatOrder::Attack {
                attacker: unit,
                mode,
                plot: plot(x)
            })
        );
        sim.execute(C, cmd).unwrap();
    }
}

#[test]
fn return_forecast_uses_proposed_hill_then_matches_live_move_and_preserves_fog() {
    let ids = stock_rules().1;
    let (mut sim, (unit, opponent)) = scenario(BARBS, |w| {
        found(w, A, 2);
        found(w, B, 21);
        let opponent = spawn(w, A, ids.warrior, 8);
        w.set_terrain(plot(9), Terrain::Grassland, true);
        // The hill blocks sight from the firing unit. Observe the opponent independently.
        spawn(w, C, ids.builder, 7);
        w.set_active_player(C);
        (spawn(w, C, ids.warrior, 10), opponent)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let plain = v.forecast_return(unit, opponent).unwrap();
    let hill = v.forecast_return_at(unit, opponent, plot(9)).unwrap();
    assert_eq!(hill.defender_strength, plain.defender_strength + 3);
    assert!(hill.defender_damage < plain.defender_damage);
    assert!(v.forecast_return_at(unit, opponent, plot(18)).is_none());
    let mut unseen = sim.snapshot();
    let mut log = DeltaLog::new();
    let mut w = unseen.world_mut(&mut log);
    w.update_player_sight(C, |p, _, _| {
        p.visible.remove(plot(9).index());
    });
    w.set_feature(plot(9), c6_rules::Feature::Woods);
    let fog = Simulator::from_snapshot(unseen);
    let vf = PlayerView::from_simulator(&fog, C).unwrap();
    assert!(!vf.is_visible(plot(9)));
    assert_eq!(vf.forecast_return_at(unit, opponent, plot(9)), Some(hill));
    sim.execute(
        C,
        Command::Movement(MovementOrder::MoveUnit { unit, to: plot(9) }),
    )
    .unwrap();
    let after = PlayerView::from_simulator(&sim, C).unwrap();
    assert_eq!(after.forecast_return(unit, opponent), Some(hill));
}

#[test]
fn district_reply_uses_the_projected_battery_position() {
    let ids = stock_rules().1;
    let (sim, unit) = scenario(BARBS, |w| {
        let city = found(w, A, 8);
        found(w, B, 21);
        w.edit_city(city, |c| {
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        w.player_mut(A).unwrap().set_highest_ranged_strength(35);
        w.set_terrain(plot(9), Terrain::Grassland, true);
        // The hill blocks sight from the firing unit. Observe the opponent independently.
        spawn(w, C, ids.builder, 7);
        w.set_active_player(C);
        spawn(w, C, ids.catapult, 10)
    });
    let v = PlayerView::from_simulator(&sim, C).unwrap();
    let plain = v.projected_site_return(unit, plot(8)).unwrap();
    let hill = v.projected_site_return_at(unit, plot(8), plot(9)).unwrap();
    assert_eq!(hill.defender_strength, plain.defender_strength + 3);
    assert!(hill.defender_damage < plain.defender_damage);
    assert!(
        v.projected_site_return_at(unit, plot(8), plot(18))
            .is_none()
    );
}

#[test]
fn friendly_or_neutral_trader_suppresses_the_religious_target_on_its_tile() {
    let ids = stock_rules().1;
    for owner in [None, Some(B), Some(C)] {
        let (sim, unit) = scenario(MINOR, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            w.set_war(C, A, true);
            let faith = crate::layers::religion(w, A, home);
            let target = spawn(w, A, ids.missionary, 9);
            w.edit_unit(target, |u| u.religion = Some(faith));
            if let Some(player) = owner {
                spawn(w, player, ids.trader, 9);
            }
            w.set_active_player(C);
            spawn(w, C, ids.warrior, 9)
        });
        let v = PlayerView::from_simulator(&sim, C).unwrap();
        assert!(v.can_condemn_heretic(unit));
        let cmd = npc_order(&sim, &mut NpcDriver::new());
        assert_eq!(
            cmd == Command::Combat(CombatOrder::CondemnHeretic { unit }),
            owner.is_none(),
            "{cmd:?}"
        );
    }
}

#[test]
fn religious_group_stages_ranged_partner_then_releases_the_supported_guard() {
    use c6_rules::barbarians::{TribeKind, TribeName};
    let ids = stock_rules().1;
    for partner in [false, true] {
        let (mut sim, (guard, field)) = scenario(BARBS, |w| {
            let home = found(w, A, 2);
            found(w, B, 21);
            let faith = crate::layers::religion(w, A, home);
            w.place_camp(plot(10), 1);
            let tribe = w
                .start_tribe(
                    plot(10),
                    TribeName {
                        kind: TribeKind::Melee,
                        number: 1,
                    },
                )
                .unwrap();
            let guard = spawn(w, C, ids.warrior, 10);
            w.edit_unit(guard, |u| u.tribe = Some(tribe));
            w.edit_tribe(tribe, |t| t.defender = guard);
            for x in [9, 13] {
                let missionary = spawn(w, A, ids.missionary, x);
                w.edit_unit(missionary, |u| u.religion = Some(faith));
            }
            let field = partner.then(|| spawn(w, C, ids.archer, 12));
            w.set_active_player(C);
            (guard, field)
        });
        let mut ai = NpcDriver::new();
        let Some(field) = field else {
            assert_ne!(
                npc_order(&sim, &mut ai),
                Command::Movement(MovementOrder::MoveUnit {
                    unit: guard,
                    to: plot(9)
                })
            );
            continue;
        };
        for expected in [
            Command::Movement(MovementOrder::MoveUnit {
                unit: field,
                to: plot(13),
            }),
            Command::Combat(CombatOrder::CondemnHeretic { unit: field }),
            Command::Movement(MovementOrder::MoveUnit {
                unit: guard,
                to: plot(9),
            }),
            Command::Combat(CombatOrder::CondemnHeretic { unit: guard }),
        ] {
            let mut restored = resume(&ai);
            let copy = Simulator::from_snapshot(sim.snapshot());
            let cmd = npc_order(&sim, &mut ai);
            assert_eq!(cmd, expected);
            assert_eq!(npc_order(&copy, &mut restored), cmd);
            assert_eq!(restored.state(), ai.state());
            sim.execute(C, cmd).unwrap();
        }
    }
}
