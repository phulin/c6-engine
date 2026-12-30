use super::*;
use c6_sim::CombatOrder;
use c6_sim::state::diplomacy::{Deal, Terms};
use combat::{AttackPlan, CombatTarget};
fn kind_for(key: &str) -> UnitKind {
    stock_rules()
        .0
        .units
        .iter()
        .find(|d| d.key == key)
        .unwrap()
        .kind
}

fn prepare(sim: &Simulator, unit: UnitId, mode: AttackMode) -> AttackPlan {
    combat::prepare_unit_attack(
        stock_rules().0,
        sim.state(),
        sim.runtime(),
        A,
        unit,
        mode,
        plot(6),
    )
    .unwrap()
}
fn preview(sim: &Simulator, plan: AttackPlan) -> combat::CombatForecast {
    combat::forecast_attack(stock_rules().0, sim.state(), sim.runtime(), plan)
}
fn execute(sim: &mut Simulator, plan: AttackPlan) {
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: plan.attacker,
            mode: plan.mode,
            plot: plan.target_plot,
        }),
    )
    .unwrap();
}

#[test]
fn independent_patrol_and_battery_exchange_in_rng_order() {
    let (_, ids) = stock_rules();
    let (mut sim, (plane, fighter, aa, infantry)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let enemy = found(w, B, 10);
        let plane = train(w, home, ids.bomber);
        let fighter = train(w, enemy, kind_for("biplane"));
        w.patrol(fighter, Some(plot(6)));
        let aa = spawn(w, B, ids.antiair_gun, 7);
        let infantry = spawn(w, B, ids.infantry, 6);
        w.set_war(A, B, true);
        (plane, fighter, aa, infantry)
    });
    let plan = prepare(&sim, plane, AttackMode::Bombard);
    assert_eq!(plan.target, CombatTarget::Unit(infantry));
    assert_eq!(plan.defense.interceptor, Some(fighter));
    assert_eq!(plan.defense.anti_air, Some(aa));
    let mut rng = sim.state().rng().gameplay;
    let forecast = preview(&sim, plan);
    // 80 vs 85, then 90 vs 85. The final bombardment bears the
    // cumulative wound penalty in addition to -17 against land.
    assert_eq!(forecast.attacker_damage, 25 + 36);
    assert_eq!(
        (forecast.attacker_strength, forecast.defender_strength),
        (87, 75)
    );
    assert_eq!(forecast.defender_damage, 48);
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(
        view.legal_attacks(plane)
            .into_iter()
            .find(|p| p.target_plot == plot(6))
            .unwrap()
            .forecast,
        forecast
    );
    assert_eq!(sim.state().rng().gameplay, rng);
    let mut roll = || rng.below(12) as i32;
    let patrol_hit = combat::compute_damage(80, 85, roll(), 100);
    let counter = combat::compute_damage(85, 80, roll(), 100);
    let battery_hit = combat::compute_damage(90, 85, roll(), 100);
    let damage = patrol_hit + battery_hit;
    let exponent = ((18 * 256 - damage * 256 / 100 * 10) * 10) >> 8;
    let strike = ((24 + roll()) as f32 * (exponent as f32 / 256.0).exp()).round() as i16;
    execute(&mut sim, plan);
    assert_eq!(sim.state().rng().gameplay, rng);
    let units = sim.state().units();
    assert_eq!(units.get(plane).unwrap().hp, 100 - damage as i16);
    assert_eq!(units.get(infantry).unwrap().hp, 100 - strike);
    assert_eq!(units.get(fighter).unwrap().hp, 100 - counter as i16);
    assert_eq!(units.get(fighter).unwrap().xp, 4);
    assert_eq!(units.get(plane).unwrap().xp, 3);
    assert_eq!(units.get(infantry).unwrap().xp, 3);
    assert_eq!(units.get(aa).unwrap().xp, 0);
}

#[test]
fn third_parties_and_allies_supply_defense_but_attackers_own_units_do_not() {
    let (_, ids) = stock_rules();
    for ally in [None, Some(A), Some(B)] {
        let (sim, (plane, aa, patrol)) = scenario(&[PlayerKind::Major; 3], |w| {
            let home = found(w, A, 3);
            found(w, B, 17);
            let other = found(w, C, 10);
            let plane = train(w, home, ids.bomber);
            let patrol = train(w, other, kind_for("biplane"));
            w.patrol(patrol, Some(plot(7)));
            let aa = spawn(w, C, ids.antiair_gun, 7);
            spawn(w, A, kind_for("mobile_sam"), 5);
            let carrier = spawn(w, A, ids.aircraft_carrier, 4);
            let own = spawn(w, A, kind_for("jet_fighter"), 4);
            w.base_aircraft(own, Base::Carrier(carrier));
            w.patrol(own, Some(plot(5)));
            spawn(w, B, ids.infantry, 6);
            w.set_war(A, B, true);
            if let Some(from) = ally {
                w.add_deal(Deal {
                    from,
                    to: C,
                    terms: Terms {
                        alliance: Some(c6_rules::Alliance::Research),
                        ..Default::default()
                    },
                    expires: 21,
                    active: true,
                });
            }
            (plane, aa, patrol)
        });
        let plan = prepare(&sim, plane, AttackMode::Bombard);
        assert_eq!(plan.defense.interceptor, Some(patrol));
        assert_eq!(plan.defense.anti_air, Some(aa));
    }
}

#[test]
fn on_tile_priority_adjacent_support_and_lethal_interceptor_counterfire() {
    let (_, ids) = stock_rules();
    let (mut sim, (plane, interceptor, aa)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let enemy = found(w, B, 10);
        let far = found(w, B, 15);
        let plane = train(w, home, ids.bomber);
        let interceptor = train(w, enemy, kind_for("biplane"));
        let strong = train(w, far, kind_for("jet_fighter"));
        w.edit_unit(interceptor, |u| u.hp = 1);
        w.patrol(interceptor, Some(plot(6)));
        w.patrol(strong, Some(plot(7)));
        spawn(w, B, ids.infantry, 6);
        let aa = spawn(w, B, ids.antiair_gun, 6);
        let sam = spawn(w, B, kind_for("mobile_sam"), 7);
        w.edit_unit(sam, |u| u.hp = 50);
        w.set_war(A, B, true);
        (plane, interceptor, aa)
    });
    let plan = prepare(&sim, plane, AttackMode::Bombard);
    assert_eq!(plan.defense.interceptor, Some(interceptor));
    assert_eq!(plan.defense.anti_air, Some(aa));
    // The adjacent fighter grants +5, and the half-health SAM +2.5.
    assert_eq!(preview(&sim, plan).attacker_damage, 20 + 40);
    execute(&mut sim, plan);
    assert!(sim.state().units().get(interceptor).is_none());
    assert!(sim.state().flight(interceptor).is_none());
    assert_eq!(sim.state().flights().len(), 2);
}

#[test]
fn fighter_targets_patrol_but_bomber_resolves_location_and_neither_targets_civilians() {
    let (_, ids) = stock_rules();
    for (kind, mode) in [
        (kind_for("biplane"), AttackMode::Ranged),
        (ids.bomber, AttackMode::Bombard),
    ] {
        let (sim, (plane, enemy)) = scenario(&[PlayerKind::Major; 2], |w| {
            let home = found(w, A, 3);
            let base = found(w, B, 10);
            let plane = train(w, home, kind);
            let enemy = train(w, base, kind_for("biplane"));
            w.patrol(enemy, Some(plot(6)));
            spawn(w, B, ids.builder, 5);
            w.set_war(A, B, true);
            (plane, enemy)
        });
        let view = PlayerView::from_simulator(&sim, A).unwrap();
        assert!(!view.can_attack(plane, mode, plot(5)));
        if mode == AttackMode::Bombard {
            let plan = prepare(&sim, plane, mode);
            assert_eq!(plan.target, CombatTarget::Location(plot(6)));
            assert_eq!(plan.defense.interceptor, Some(enemy));
            assert!(!preview(&sim, plan).pillaged);
        } else {
            let plan = prepare(&sim, plane, mode);
            assert_eq!(plan.target, CombatTarget::Unit(enemy));
            assert_eq!(plan.defense.interceptor, None);
            let forecast = preview(&sim, plan);
            assert_eq!(
                (forecast.attacker_strength, forecast.defender_strength),
                (80, 80)
            );
            assert_eq!(
                (forecast.attacker_damage, forecast.defender_damage),
                (30, 30)
            );
            assert!(
                view.legal_attacks(plane)
                    .iter()
                    .any(|p| p.target == plan.target)
            );
        }
    }
}

#[test]
fn primary_aa_returns_fire_after_support_and_does_not_intercept_twice() {
    let (_, ids) = stock_rules();
    let (sim, (plane, aa, sam)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 13);
        let plane = train(w, home, ids.bomber);
        let aa = spawn(w, B, ids.antiair_gun, 6);
        w.edit_unit(aa, |u| u.fortified_turns = 2);
        let sam = spawn(w, B, kind_for("mobile_sam"), 7);
        w.set_war(A, B, true);
        (plane, aa, sam)
    });
    let plan = prepare(&sim, plane, AttackMode::Bombard);
    assert_eq!(plan.target, CombatTarget::Unit(aa));
    assert_eq!(plan.defense.anti_air, Some(sam));
    let f = preview(&sim, plan);
    assert_eq!((f.attacker_strength, f.defender_strength), (88, 95));
    assert_eq!(f.attacker_damage, 54 + 40);
}

#[test]
fn embarked_batteries_require_combat_at_sea_and_robot_uses_aa_rating() {
    let (_, ids) = stock_rules();
    let (sim, (plane, robot)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 13);
        let plane = train(w, home, ids.bomber);
        spawn(w, B, ids.infantry, 6);
        let robot = spawn(w, B, kind_for("giant_death_robot"), 7);
        let sam = spawn(w, B, kind_for("mobile_sam"), 5);
        for id in [robot, sam] {
            w.edit_unit(id, |u| u.embarked = true);
        }
        w.set_war(A, B, true);
        (plane, robot)
    });
    let plan = prepare(&sim, plane, AttackMode::Bombard);
    assert_eq!(plan.defense.anti_air, Some(robot));
    // The ineligible SAM still contributes support to the selected robot.
    assert_eq!(preview(&sim, plan).attacker_damage, 44);
}

#[test]
fn a_fighter_can_strike_from_patrol_and_remain_deployed() {
    let (_, ids) = stock_rules();
    let (mut sim, plane) = scenario(&[PlayerKind::Major; 2], |w| {
        let base = found(w, A, 1);
        found(w, B, 15);
        let plane = train(w, base, ids.fighter);
        w.patrol(plane, Some(plot(7)));
        spawn(w, B, ids.infantry, 9);
        w.set_war(A, B, true);
        plane
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(
        view.legal_attacks(plane)
            .iter()
            .any(|p| p.target_plot == plot(9))
    );
    let enemy = PlayerView::from_simulator(&sim, B).unwrap();
    assert_eq!(
        enemy
            .iter_visible_foreign_units()
            .find(|u| u.id == plane)
            .unwrap()
            .plot,
        plot(7)
    );
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: plane,
            plot: plot(9),
            mode: AttackMode::Ranged,
        }),
    )
    .unwrap();
    assert_eq!(sim.state().flight(plane).unwrap().patrol, Some(plot(7)));
}

#[test]
fn deployment_requires_sight_free_air_slot_and_reach_from_base() {
    let (_, ids) = stock_rules();
    let (sim, plane) = scenario(&[PlayerKind::Major; 2], |w| {
        let base = found(w, A, 1);
        let plane = train(w, base, ids.fighter);
        found(w, B, 17);
        spawn(w, A, ids.scout, 8);
        spawn(w, B, ids.infantry, 7);
        w.set_war(A, B, true);
        plane
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let legal = |x| {
        view.can_order_aircraft(Order::Patrol {
            unit: plane,
            plot: plot(x),
        })
    };
    assert!(!legal(7));
    assert!(legal(8)); // Seven tiles away, within movement but beyond attack range.
    assert!(!legal(10));
}

#[test]
fn city_aa_uses_victor_and_rolls_garrison_and_walls_even_on_a_lethal_hit() {
    use c6_rules::{GovernorKind::Victor, GovernorPromotion::AirDefenseInitiative};
    let (_, ids) = stock_rules();
    let (mut sim, (plane, city)) = scenario(&[PlayerKind::Major; 2], |w| {
        let base = found(w, A, 2);
        let city = found(w, B, 6);
        let plane = train(w, base, ids.bomber);
        w.edit_unit(plane, |u| u.hp = 80);
        w.edit_city(city, |c| {
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        w.edit_governors(B, |gov, assignments| {
            assignments[Victor as usize] = city;
            gov.earned[Victor as usize] = AirDefenseInitiative.bit();
            gov.sites.push((Victor, city, Victor.turns_to_establish()));
        });
        spawn(w, B, ids.antiair_gun, 7);
        w.set_war(A, B, true);
        (plane, city)
    });
    let plan = prepare(&sim, plane, AttackMode::Bombard);
    let f = preview(&sim, plan);
    assert_eq!(f.attacker_damage, combat::compute_damage(115, 83, 6, 100));
    assert_eq!(f.defender_damage, 1);
    assert!(f.wall_damage > 0);
    let mut rng = sim.state().rng().gameplay;
    let damage = combat::compute_damage(115, 83, rng.below(12) as i32, 100);
    rng.below(12);
    rng.below(12);
    execute(&mut sim, plan);
    assert_eq!(sim.state().rng().gameplay, rng);
    assert!(damage >= 80);
    assert!(sim.state().units().get(plane).is_none());
    assert!(sim.state().cities().get(city).unwrap().outer_hp < 100);
}

#[test]
fn ranked_patrol_uses_opponent_promotions_and_battery_uses_formation_aa() {
    let (r, ids) = stock_rules();
    let promo = |key: &str| r.promotions.iter().position(|p| p.key == key).unwrap();
    let (sim, (plane, ace, ship)) = scenario(&[PlayerKind::Major; 2], |w| {
        let base = found(w, A, 3);
        let east = found(w, B, 11);
        let west = found(w, B, 1);
        let plane = train(w, base, ids.bomber);
        let green = train(w, east, ids.fighter);
        let ace = train(w, west, ids.fighter);
        w.patrol(green, Some(plot(7)));
        w.patrol(ace, Some(plot(5)));
        w.edit_unit(ace, |u| {
            u.promotions.insert(promo("interceptor"));
        });
        w.edit_unit(plane, |u| {
            u.promotions.insert(promo("box_formation"));
            u.promotions.insert(promo("evasive_maneuvers"));
        });
        w.set_terrain(plot(7), Terrain::Coast, false);
        let ship = spawn(w, B, kind_for("battleship"), 7);
        w.edit_unit(ship, |u| u.formation = c6_rules::MilitaryFormation::Army);
        spawn(w, B, ids.infantry, 6);
        w.set_war(A, B, true);
        (plane, ace, ship)
    });
    let plan = prepare(&sim, plane, AttackMode::Bombard);
    assert_eq!(plan.defense.interceptor, Some(ace));
    assert_eq!(plan.defense.anti_air, Some(ship));
    // +7 against bombers and +5 from the other patrol. Both support attacks face
    // 85 + 7, while the naval formation has only +7 AA even at army rank.
    assert_eq!(
        preview(&sim, plan).attacker_damage,
        combat::compute_damage(112, 92, 6, 100) + combat::compute_damage(97, 92, 6, 100)
    );
}

#[test]
fn incoming_projection_uses_only_observed_aircraft_and_keeps_interceptor_xp_cap() {
    let (_, i) = stock_rules();
    let (mut sim, (bomber, ace, primary, aa)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let base = found(w, B, 10);
        let bomber = train(w, home, i.bomber);
        let ace = train(w, base, i.fighter);
        w.edit_unit(ace, |u| u.xp = u.xp_for_next_level() - 1);
        w.patrol(ace, Some(plot(6)));
        let primary = spawn(w, B, i.infantry, 6);
        let aa = spawn(w, B, i.antiair_gun, 6);
        w.set_war(A, B, true);
        (bomber, ace, primary, aa)
    });
    let b = PlayerView::from_simulator(&sim, B).unwrap();
    let f = b.forecast_air_defense_at(primary, bomber, plot(6)).unwrap();
    assert_eq!(
        f.strike.visible_defense,
        combat::air::Defense {
            interceptor: Some(ace),
            anti_air: Some(aa)
        }
    );
    assert_eq!(f.interceptor_xp, Some(1));
    assert_eq!(b.forecast_return(primary, bomber), Some(f.strike.combat));
    let plan = prepare(&sim, bomber, AttackMode::Bombard);
    assert_eq!(preview(&sim, plan), f.strike.combat);
    let a = PlayerView::from_simulator(&sim, A).unwrap();
    assert!(a.forecast_return(primary, bomber).is_none());
    execute(&mut sim, plan);
    assert!(sim.state().units().get(ace).unwrap().can_promote());
    assert_eq!(sim.state().units().get(aa).unwrap().xp, 0);
}

#[test]
fn air_reward_primary_defender_receives_the_post_combat_heal_for_an_interceptor_kill() {
    let (_, i) = stock_rules();
    let (mut sim, (plane, ace, defender)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let base = found(w, B, 10);
        w.player_mut(B)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::Tomyris));
        let plane = train(w, home, i.fighter);
        w.edit_unit(plane, |u| u.hp = 1);
        let ace = train(w, base, i.fighter);
        w.patrol(ace, Some(plot(7)));
        let defender = spawn(w, B, i.infantry, 6);
        w.edit_unit(defender, |u| u.hp = 70);
        w.set_war(A, B, true);
        (plane, ace, defender)
    });
    let plan = prepare(&sim, plane, AttackMode::Ranged);
    assert_eq!(plan.defense.interceptor, Some(ace));
    let result = sim
        .execute(
            A,
            Command::Combat(CombatOrder::Attack {
                attacker: plane,
                mode: plan.mode,
                plot: plan.target_plot,
            }),
        )
        .unwrap();
    let damage = result
        .events
        .iter()
        .find_map(|e| match e {
            GameEvent::CombatResolved {
                defender_damage, ..
            } => Some(*defender_damage),
            _ => None,
        })
        .unwrap();
    assert!(sim.state().units().get(plane).is_none());
    assert_eq!(
        sim.state().units().get(defender).unwrap().hp,
        100 - damage as i16
    );
}
#[test]
fn air_reward_location_interception_never_pays_a_primary_kill_yield() {
    let (_, i) = stock_rules();
    let (mut sim, (bomber, ace)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let base = found(w, B, 10);
        w.player_mut(A)
            .unwrap()
            .set_leader(Some(c6_rules::Leader::Gorgo));
        let bomber = train(w, home, i.bomber);
        let ace = train(w, base, i.fighter);
        w.edit_unit(ace, |u| u.hp = 1);
        w.patrol(ace, Some(plot(6)));
        w.set_war(A, B, true);
        (bomber, ace)
    });
    let plan = prepare(&sim, bomber, AttackMode::Bombard);
    assert_eq!(plan.target, CombatTarget::Location(plot(6)));
    let before = sim.state().players().get(A).unwrap().culture_overflow;
    execute(&mut sim, plan);
    assert!(sim.state().units().get(ace).is_none());
    assert_eq!(
        sim.state().players().get(A).unwrap().culture_overflow,
        before
    );
}

#[test]
fn air_reward_defense_forecast_excludes_a_hidden_launcher_and_unexplored_destinations() {
    let (_, i) = stock_rules();
    let (sim, (bomber, infantry, hidden)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        let remote = found(w, A, 18);
        found(w, B, 10);
        let bomber = train(w, home, i.bomber);
        let hidden = train(w, remote, i.bomber);
        let infantry = spawn(w, B, i.infantry, 6);
        spawn(w, B, i.scout, 4);
        w.set_war(A, B, true);
        (bomber, infantry, hidden)
    });
    let b = PlayerView::from_simulator(&sim, B).unwrap();
    assert!(b.forecast_return(infantry, bomber).is_some());
    assert!(b.forecast_return(infantry, hidden).is_none());
    assert!(b.forecast_return_at(infantry, bomber, plot(23)).is_none());
    assert!(
        b.forecast_return_at(infantry, bomber, PlotId::NONE)
            .is_none()
    );
}

#[test]
fn air_reward_a_docked_return_forecasts_the_city_slot_before_the_carrier() {
    let (_, i) = stock_rules();
    let (mut sim, (city, ship, ace)) = scenario(&[PlayerKind::Major; 2], |w| {
        let city = found(w, A, 3);
        found(w, B, 10);
        let ship = spawn(w, A, i.aircraft_carrier, 3);
        let ace = spawn(w, A, i.fighter, 3);
        w.base_aircraft(ace, Base::Carrier(ship));
        w.patrol(ace, Some(plot(4)));
        (city, ship, ace)
    });
    let order = Order::Return { unit: ace };
    let a = PlayerView::from_simulator(&sim, A).unwrap();
    let placement = a.forecast_air_order(order).unwrap();
    assert_eq!(placement.base, Base::Center(city));
    assert_eq!(a.carrier_capacity(ship), Some((1, 2)));
    sim.execute(A, Command::Air(order)).unwrap();
    let a = PlayerView::from_simulator(&sim, A).unwrap();
    assert_eq!(a.flight(ace).unwrap().base, placement.base);
    assert_eq!(a.own_unit(ace).unwrap().plot, placement.plot);
    assert_eq!(a.carrier_capacity(ship), Some((0, 2)));
}
