use super::*;
use c6_core::UnitKind;
use c6_rules::UnitClass;
use c6_sim::state::ProductionItem;
use c6_sim::{CombatOrder, MovementOrder};

fn kind() -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|d| d.promotion_class == UnitClass::GiantDeathRobot)
        .unwrap()
        .kind
}

fn research(w: &mut WorldMut<'_>, owner: PlayerId, key: &str) {
    let r = stock_rules();
    let tech = r.techs.iter().find(|t| t.key == key).unwrap().kind;
    w.player_mut(owner).unwrap().set_current_tech(Some(tech));
    assert_eq!(
        c6_sim::progression::credit_science(w, owner, 1_000_000),
        Some(tech)
    );
}
fn train(w: &mut WorldMut<'_>, city: CityId, kind: UnitKind) -> UnitId {
    let r = stock_rules();
    let owner = w.state().cities().get(city).unwrap().owner;
    let d = r.unit(kind);
    if let Some(res) = d.prereq_resource {
        w.player_mut(owner).unwrap().strategic_stock[res.index()] += i32::from(d.resource_cost);
    }
    economy::complete_item(w, city, ProductionItem::Unit(kind));
    *w.state()
        .players()
        .get(owner)
        .unwrap()
        .units
        .last()
        .unwrap()
}

#[test]
fn robot_tech_grants_preserve_auto_veterancy_and_zero_xp() {
    let r = stock_rules();
    let (sim, (old, new, other)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 19);
        w.intelligence_mut().record(
            B,
            A,
            c6_sim::state::intelligence::Contact {
                since: 0,
                level: 3,
                source: None,
                citizen: None,
            },
        );
        let old = spawn(w, A, kind(), 6);
        let other = spawn(w, A, UnitKind::Warrior, 8);
        for key in [
            "advanced_ai",
            "advanced_power_cells",
            "cybernetics",
            "smart_materials",
        ] {
            research(w, A, key);
        }
        (old, train(w, city, kind()), other)
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    for p in r.techs.iter().filter_map(|t| t.grants_promotion) {
        let signal = c6_sim::state::intelligence::Gossip::LandPromotion(kind(), p);
        assert_eq!(
            sim.state()
                .intelligence()
                .pending
                .iter()
                .filter(|item| item.kind == signal)
                .count(),
            2
        );
    }
    for id in [old, new] {
        let u = sim.state().units().get(id).unwrap();
        assert_eq!(u.promotions.iter_ones().count(), 4);
        assert_eq!((u.level, u.xp), (2, 0));
        assert!(c6_sim::progression::can_name_unit(
            sim.rules(),
            sim.state(),
            A,
            id
        ));
        assert_eq!(
            u.movement,
            MovementPoints::from_whole(u32::from(r.unit(u.kind).base_movement))
        );
        assert_eq!(
            view.movement_allowance(id),
            Some(MovementPoints::from_whole(8))
        );
        assert!(view.iter_legal_promotions(id).next().is_none());
        assert_eq!(
            c6_sim::modifiers::unit_bonus(r, sim.state(), u, c6_rules::Channel::AntiAirStrength),
            40
        );
    }
    assert_eq!(
        sim.state()
            .units()
            .get(other)
            .unwrap()
            .promotions
            .iter_ones()
            .count(),
        0
    );
}

#[test]
fn siege_laser_removes_the_ranged_penalty_and_applies_full_wall_damage() {
    for laser in [false, true] {
        let (mut sim, (city, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            let city = found(w, B, 9);
            let attacker = spawn(w, A, kind(), 7);
            if laser {
                research(w, A, "advanced_power_cells");
            }
            research(w, B, "steel");
            let guard = spawn(w, B, kind(), 9);
            w.observe_armies(B, &[guard], false);
            w.set_war(A, B, true);
            (city, attacker)
        });
        let preview = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_attacks(attacker)
            .find(|a| a.target_plot == plot(9) && a.mode == AttackMode::Ranged)
            .unwrap()
            .forecast;
        assert_eq!(preview.attacker_strength, if laser { 150 } else { 103 });
        let expected = |roll| {
            let base = c6_sim::combat::compute_damage(
                preview.attacker_strength,
                preview.defender_strength,
                roll,
                200,
            );
            if laser { base } else { base / 2 }
        };
        assert_eq!(
            preview.wall_damage,
            expected(c6_sim::combat::COMBAT_FORECAST_ROLL)
        );
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode: AttackMode::Ranged,
                plot: plot(9),
            }),
        )
        .unwrap();
        let actual = 400 - sim.state().cities().get(city).unwrap().outer_hp;
        assert!(
            (0..c6_sim::combat::COMBAT_MAX_EXTRA_DAMAGE as i32)
                .any(|roll| expected(roll) == i32::from(actual))
        );
    }
}

#[test]
fn armor_and_anti_air_apply_to_different_defenders_in_forecasts_and_live_combat() {
    for air in [false, true] {
        let (mut sim, (robot, attacker)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 3);
            found(w, B, 19);
            let robot = spawn(w, B, kind(), 6);
            let attacker = if air {
                train(w, home, UnitKind::Bomber)
            } else {
                spawn(w, A, kind(), 5)
            };
            research(w, B, "advanced_ai");
            research(w, B, "smart_materials");
            w.set_war(A, B, true);
            (robot, attacker)
        });
        let mode = if air {
            AttackMode::Bombard
        } else {
            AttackMode::Melee
        };
        let preview = PlayerView::from_simulator(&sim, A)
            .unwrap()
            .iter_legal_attacks(attacker)
            .find(|a| a.target_plot == plot(6) && a.mode == mode)
            .unwrap()
            .forecast;
        assert_eq!(preview.defender_strength, if air { 130 } else { 140 });
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode,
                plot: plot(6),
            }),
        )
        .unwrap();
        assert!(sim.state().units().get(robot).unwrap().hp < 100);
        assert_eq!(sim.state().units().get(robot).unwrap().xp, 0);
        if !air {
            assert_eq!(sim.state().units().get(attacker).unwrap().xp, 0);
        }
    }
}

#[test]
fn jump_requires_visibility_range_full_moves_and_a_legal_landing() {
    let (mut sim, (robot, charge)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 5);
        found(w, B, 20);
        research(w, A, "cybernetics");
        let robot = train(w, home, kind());
        let charge = spawn(w, A, UnitKind::Builder, 5);
        w.link_escort(robot, charge);
        spawn(w, A, UnitKind::Warrior, 8);
        spawn(w, A, UnitKind::Scout, 12);
        w.set_terrain(plot(7), Terrain::Mountain, false);
        (robot, charge)
    });
    for (x, yes) in [(5, false), (7, false), (8, false), (10, true), (11, false)] {
        let to = plot(x);
        assert_eq!(
            c6_sim::movement::can_jump(sim.world(), A, robot, to),
            yes,
            "plot {x}"
        );
        assert_eq!(
            sim.validate(
                A,
                &Command::Movement(MovementOrder::Jump { unit: robot, to })
            )
            .is_ok(),
            yes
        );
    }
    assert!(!c6_sim::movement::can_jump(
        sim.world(),
        A,
        charge,
        plot(10)
    ));
    sim.execute(
        A,
        Command::Movement(MovementOrder::Jump {
            unit: robot,
            to: plot(10),
        }),
    )
    .unwrap();
    let s = sim.state();
    let u = s.units().get(robot).unwrap();
    assert_eq!(
        (u.plot, u.escort, u.movement),
        (plot(10), None, MovementPoints::ZERO)
    );
    assert!(u.acted_this_turn && u.has_moved);
    let other = s.units().get(charge).unwrap();
    assert_eq!((other.plot, other.escort), (plot(5), None));
    assert!(!other.movement.is_zero());
    assert!(
        sim.validate(
            A,
            &Command::Movement(MovementOrder::Jump {
                unit: robot,
                to: plot(9)
            })
        )
        .is_err()
    );
}

#[test]
fn jump_cannot_escape_zone_of_control_or_land_in_fog() {
    for zoc in [false, true] {
        let (sim, robot) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 5);
            found(w, B, 20);
            research(w, A, "cybernetics");
            let robot = train(w, home, kind());
            if zoc {
                spawn(w, B, UnitKind::Warrior, 6);
                w.set_war(A, B, true);
            }
            robot
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        // Cybernetics increases the maximum after initialization. Jump
        // remains unavailable until the unit actually refills to that amount.
        assert!(!c6_sim::movement::can_jump(sim.world(), A, robot, plot(4)));
        let mp = view.movement_allowance(robot).unwrap();
        let mut s = sim.snapshot();
        s.world_mut(&mut c6_sim::SimRuntime::setup())
            .edit_unit(robot, |u| {
                u.movement = mp;
                u.movement_start = mp;
            });
        let sim = Simulator::from_snapshot(s);
        assert_eq!(
            c6_sim::movement::can_jump(sim.world(), A, robot, plot(4)),
            !zoc
        );
        assert!(!c6_sim::movement::can_jump(sim.world(), A, robot, plot(10)));
    }
}

#[test]
fn robot_can_fire_embarked_and_capture_by_melee_on_land() {
    for water in [false, true] {
        let (mut sim, (attacker, city)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            let city = found(w, B, 8);
            w.edit_city(city, |c| c.hp = 1);
            if water {
                w.set_terrain(plot(7), Terrain::Coast, false);
            }
            let attacker = spawn(w, A, kind(), 7);
            w.edit_unit(attacker, |u| u.embarked = water);
            w.set_war(A, B, true);
            (attacker, city)
        });
        let mode = if water {
            AttackMode::Ranged
        } else {
            AttackMode::Melee
        };
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        let forecast = view
            .iter_legal_attacks(attacker)
            .find(|a| a.target_plot == plot(8) && a.mode == mode)
            .unwrap()
            .forecast;
        assert_eq!(forecast.attacker_strength, if water { 103 } else { 130 });
        sim.execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker,
                mode,
                plot: plot(8),
            }),
        )
        .unwrap();
        assert_eq!(
            sim.state().cities().get(city).unwrap().owner,
            if water { B } else { A }
        );
    }
}

#[test]
fn a_hidden_landing_guard_cannot_be_probed_with_jump_previews() {
    let r = stock_rules();
    let (sim, robot) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 5);
        found(w, B, 20);
        research(w, A, "cybernetics");
        let robot = train(w, home, kind());
        let guard = spawn(w, B, UnitKind::Scout, 7);
        w.edit_unit(guard, |u| {
            u.promotions.insert(
                r.promotions
                    .iter()
                    .find(|p| p.key == "camouflage")
                    .unwrap()
                    .kind
                    .index(),
            );
        });
        w.set_war(A, B, true);
        robot
    });
    let mut state = sim.snapshot();
    let mp = PlayerView::from_simulator(&sim, A)
        .unwrap()
        .movement_allowance(robot)
        .unwrap();
    state
        .world_mut(&mut c6_sim::SimRuntime::setup())
        .edit_unit(robot, |u| {
            u.movement = mp;
            u.movement_start = mp;
        });
    let mut sim = Simulator::from_snapshot(state);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(view.is_visible(plot(7)));
    assert!(view.visible_field_target(plot(7)).is_none());
    assert!(c6_sim::movement::can_jump(sim.world(), A, robot, plot(7)));
    let before = sim.snapshot();
    assert!(
        sim.execute(
            A,
            Command::Movement(MovementOrder::Jump {
                unit: robot,
                to: plot(7)
            })
        )
        .is_err()
    );
    assert_eq!(&before, sim.state());
}
