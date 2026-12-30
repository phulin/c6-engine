//! Branches on the generated Duel coastline, with no terrain replacement.
//! Both default Prince seats receive +10% combat XP. Awards round
//! up after this multiplier, so 3 and 4 raw XP become 4 and 5.
use super::*;
use c6_core::PromotionKind;
use c6_core::UnitKind;

fn kind(key: &str) -> UnitKind {
    stock_rules()
        .units
        .iter()
        .find(|u| u.key == key)
        .unwrap()
        .kind
}

pub(super) fn offshore(s: &GameState, city: CityId) -> (PlotId, PlotId, PlotId) {
    let b = s.board();
    let g = b.geometry();
    let home = s.cities().get(city).unwrap().plot;
    let water = |p| {
        b.is_navigable_water(p)
            && b.owner(p).is_none()
            && !s.units().iter().any(|(_, u)| u.plot == p)
    };
    g.in_radius(home, 18)
        .find_map(|(start, d)| {
            if d < 6 || !water(start) {
                return None;
            }
            g.in_radius(start, 4).find_map(|(target, d)| {
                if d != 4 || !water(target) {
                    return None;
                }
                let hidden = g
                    .neighborhood(target, 1)
                    .find(|&p| water(p) && g.distance(start, p) == 5 && g.distance(home, p) > 4)?;
                Some((start, target, hidden))
            })
        })
        .unwrap()
}

#[test]
fn patrol_reserves_a_deck_slot_and_promotion_reopens_the_rebase_picker() {
    let r = stock_rules();
    let (mut sim, (ship, fighter, incoming, sector)) = duel(|w, rome, _| {
        let (start, sector, _) = offshore(w.state(), rome);
        let ship = spawn_at(w, A, UnitKind::AircraftCarrier, start);
        let fighter = plane(w, A, UnitKind::Fighter, Base::Carrier(ship));
        plane(w, A, UnitKind::Bomber, Base::Carrier(ship));
        let p = strip_site(w.state(), start, 3, 10);
        let strip = strip(w, A, p);
        let incoming = plane(w, A, UnitKind::Bomber, strip);
        w.edit_unit(ship, |u| u.xp = 15);
        (ship, fighter, incoming, sector)
    });
    let deck = Base::Carrier(ship);
    assert_eq!(
        c6_sim::combat::air::carrier_capacity(sim.rules(), sim.state(), view(&sim).actor(), ship),
        Some((2, 2))
    );
    assert_eq!(
        c6_sim::combat::air::carrier_capacity(sim.rules(), sim.state(), B, ship),
        None
    );
    assert!(
        c6_sim::combat::air::patrol_targets(sim.rules(), sim.state(), view(&sim).actor(), fighter)
            .any(|p| p == sector)
    );
    assert!(
        c6_sim::combat::air::patrol_targets(sim.rules(), sim.state(), view(&sim).actor(), incoming)
            .next()
            .is_none()
    );
    sim.execute(
        A,
        Command::Air(Order::Patrol {
            unit: fighter,
            plot: sector,
        }),
    )
    .unwrap();
    assert!(view(&sim).own_unit(fighter).unwrap().movement.is_zero());
    assert_eq!(view(&sim).own_unit(fighter).unwrap().attacks_remaining, 1);
    assert!(
        !c6_sim::combat::air::rebase_targets(
            sim.rules(),
            sim.state(),
            view(&sim).actor(),
            incoming
        )
        .any(|b| b == deck)
    );
    assert_eq!(
        c6_sim::combat::air::carrier_capacity(sim.rules(), sim.state(), view(&sim).actor(), ship),
        Some((2, 2))
    );
    let mut copy = checkpoint(&sim);
    let promotion = PromotionKind::new(
        r.promotions
            .iter()
            .position(|p| p.key == "flight_deck")
            .unwrap() as u16,
    );
    for game in [&mut sim, &mut copy] {
        game.execute(
            A,
            Command::Unit(UnitOrder::PromoteUnit {
                unit: ship,
                promotion,
            }),
        )
        .unwrap();
        assert_eq!(
            c6_sim::combat::air::carrier_capacity(
                game.rules(),
                game.state(),
                view(game).actor(),
                ship
            ),
            Some((2, 3))
        );
        assert!(
            c6_sim::combat::air::rebase_targets(
                game.rules(),
                game.state(),
                view(game).actor(),
                incoming
            )
            .any(|b| b == deck)
        );
        game.execute(
            A,
            Command::Air(Order::Rebase {
                unit: incoming,
                base: deck,
            }),
        )
        .unwrap();
        assert_eq!(
            c6_sim::combat::air::carrier_capacity(
                game.rules(),
                game.state(),
                view(game).actor(),
                ship
            ),
            Some((3, 3))
        );
        assert_eq!(
            view(game)
                .own_unit(fighter)
                .and_then(|_| game.state().flight(fighter))
                .unwrap()
                .patrol,
            Some(sector)
        );
        assert_eq!(
            view(game)
                .own_unit(incoming)
                .and_then(|_| game.state().flight(incoming))
                .unwrap()
                .base,
            deck
        );
        assert_eq!(view(game).own_unit(incoming).unwrap().attacks_remaining, 1);
        assert!(
            c6_sim::combat::air::rebase_targets(
                game.rules(),
                game.state(),
                view(game).actor(),
                incoming
            )
            .next()
            .is_none()
        );
    }
    assert!(sim.state() == copy.state());
}

#[test]
fn hidden_escort_and_interceptor_resolve_without_disclosing_ids_in_attack_filters() {
    let (mut sim, (bomber, target, escort, ace, ship, hidden)) = duel(|w, rome, _| {
        let (start, target, hidden) = offshore(w.state(), rome);
        let deck = spawn_at(w, A, UnitKind::AircraftCarrier, start);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Carrier(deck));
        promote(w, bomber, "box_formation");
        promote(w, bomber, "torpedo_bomber");
        let ship = spawn_at(w, B, UnitKind::AircraftCarrier, target);
        let escort = spawn_at(w, B, kind("battleship"), hidden);
        promote(w, escort, "proximity_fuses");
        let ace = plane(w, B, UnitKind::Fighter, Base::Carrier(ship));
        w.patrol(ace, Some(hidden));
        (bomber, target, escort, ace, ship, hidden)
    });
    let v = view(&sim);
    assert!(!v.is_visible(hidden));
    let rng = sim.state().rng().gameplay;
    let f = c6_sim::combat::air::forecast(sim.world(), v.actor(), bomber, target).unwrap();
    assert_eq!(f.target, CombatTarget::Unit(ship));
    assert_eq!(f.visible_defense, Default::default());
    assert_eq!(f.from_interceptor, combat::compute_damage(100, 92, 6, 100));
    assert_eq!(f.from_anti_air, combat::compute_damage(97, 102, 6, 100));
    let choice = v
        .iter_attacks_matching(bomber, |plan| {
            assert_eq!(plan.defense, Default::default());
            plan.target_plot == target
        })
        .next()
        .unwrap();
    assert_eq!(choice.forecast, f.combat);
    assert_eq!(sim.state().rng().gameplay, rng);
    let mut rolls = rng;
    let interception = combat::compute_damage(100, 92, rolls.below(12) as i32, 100);
    let counter = combat::compute_damage(92, 100, rolls.below(12) as i32, 100);
    let aa = combat::compute_damage(97, 102, rolls.below(12) as i32, 100);
    rolls.below(12);
    let mut copy = checkpoint(&sim);
    for game in [&mut sim, &mut copy] {
        game.execute(A, strike(bomber, target, AttackMode::Bombard))
            .unwrap();
        assert_eq!(game.state().rng().gameplay, rolls);
        let units = game.state().units();
        assert_eq!(
            units.get(bomber).unwrap().hp,
            100 - (aa + interception) as i16
        );
        assert_eq!(units.get(bomber).unwrap().xp, 5);
        assert_eq!(units.get(escort).unwrap().xp, 0);
        assert!(units.get(ship).is_none() && units.get(ace).is_none());
        assert!(counter < 100);
        assert!(game.runtime().units_at(hidden).all(|id| id != ace));
    }
    assert!(sim.state() == copy.state());
}

#[test]
fn aircraft_and_observation_units_see_over_the_same_mountain_as_their_forecast() {
    for unit in [
        UnitKind::Fighter,
        kind("observation_balloon"),
        kind("drone"),
    ] {
        let (mut sim, (id, start, target)) = duel(|w, rome, _| {
            let s = w.state();
            let b = s.board();
            let g = b.geometry();
            let home = s.cities().get(rome).unwrap().plot;
            let (start, target) = g
                .in_radius(home, 25)
                .find_map(|(p, d)| {
                    if d < 6
                        || !b.is_passable_land(p)
                        || b.owner(p).is_some()
                        || b.improvement(p).is_some()
                        || b.is_hills(p)
                        || b.resource(p).is_some()
                        || b.natural_wonder(p).is_some()
                    {
                        return None;
                    }
                    c6_core::Direction::ALL.into_iter().find_map(|dir| {
                        let ridge = g.neighbor(p, dir)?;
                        let target = g.neighbor(ridge, dir)?;
                        (b.terrain(ridge) == Terrain::Mountain
                            && b.is_passable_land(target)
                            && b.owner(target).is_none()
                            && g.distance(home, target) > 4
                            && !s
                                .units()
                                .iter()
                                .any(|(_, u)| u.plot == target || u.plot == p))
                        .then_some((p, target))
                    })
                })
                .unwrap();
            let id = if unit == UnitKind::Fighter {
                let base = strip(w, A, start);
                plane(w, A, unit, base)
            } else {
                spawn_at(w, A, unit, start)
            };
            spawn_at(w, B, UnitKind::Infantry, target);
            (id, start, target)
        });
        let v = view(&sim);
        let mut footprint = vec![];
        c6_sim::visibility::projected_sight(sim.rules(), sim.state(), v.actor(), id, start, |p| {
            footprint.push(p)
        });
        assert!(footprint.contains(&target) && v.is_visible(target));
        assert_eq!(
            footprint.len(),
            v.plots_within(start, stock_rules().unit(unit).sight as u32)
                .count()
        );
        let mut removed = checkpoint(&sim);
        removed
            .execute(A, Command::Unit(UnitOrder::Delete { unit: id }))
            .unwrap();
        assert!(!view(&removed).is_visible(target));
        if unit == UnitKind::Fighter {
            assert!(c6_sim::combat::air::forecast(sim.world(), v.actor(), id, target).is_some());
            sim.execute(A, strike(id, target, AttackMode::Ranged))
                .unwrap();
            assert_eq!(view(&sim).own_unit(id).unwrap().attacks_remaining, 0);
        }
    }
}

#[test]
fn unpaired_aircraft_can_attack_from_its_location_but_cannot_deploy() {
    let (mut sim, (id, target, ship)) = duel(|w, rome, _| {
        let (start, target, _) = offshore(w.state(), rome);
        let id = spawn_at(w, A, UnitKind::Fighter, start);
        w.edit_unit(id, |u| u.attacks_remaining = 2);
        let ship = spawn_at(w, B, kind("battleship"), target);
        promote(w, ship, "proximity_fuses");
        (id, target, ship)
    });
    let v = view(&sim);
    assert!(
        v.own_unit(id)
            .and_then(|_| sim.state().flight(id))
            .is_none()
            && c6_sim::combat::air::patrol_targets(sim.rules(), sim.state(), v.actor(), id)
                .next()
                .is_none()
    );
    let f = c6_sim::combat::air::forecast(sim.world(), v.actor(), id, target).unwrap();
    assert_eq!(f.target, CombatTarget::Unit(ship));
    assert_eq!(f.combat.defender_strength, 97);
    let mut rng = sim.state().rng().gameplay;
    let hit = combat::compute_damage(100, 97, rng.below(12) as i32, 100);
    let retaliation = combat::compute_damage(97, 100, rng.below(12) as i32, 100);
    let result = sim
        .trace_decision(A, strike(id, target, AttackMode::Ranged))
        .unwrap();
    assert!(result.iter().any(|e| matches!(e,c6_sim::Observation::CombatResolved {outcome:c6_sim::combat::CombatOutcome{defender_damage,attacker_damage,..},..} if *defender_damage==hit && *attacker_damage==retaliation)));
    assert_eq!(sim.state().rng().gameplay, rng);
    let u = view(&sim).own_unit(id).unwrap();
    assert_eq!((u.xp, u.attacks_remaining), (4, 1));
    assert!(u.movement.is_zero());
    assert_eq!(sim.state().units().get(ship).unwrap().xp, 4);
    assert!(!view(&sim).can_attack(id, AttackMode::Ranged, target));
}

#[test]
fn naval_barrage_and_bombing_resolve_independent_coastal_wall_rolls() {
    let (sim, (ship, bomber, city, fort, center, site)) = duel(|w, _, qin| {
        let s = w.state();
        let b = s.board();
        let g = b.geometry();
        let home = s.cities().get(qin).unwrap().plot;
        let (center, site, port, deck) = g
            .in_radius(home, 18)
            .find_map(|(p, d)| {
                if d < 5
                    || !b.is_passable_land(p)
                    || !b.is_coastal_land(p)
                    || b.owner(p).is_some()
                    || b.improvement(p).is_some()
                    || b.natural_wonder(p).is_some()
                    || s.cities().iter().any(|(_, c)| g.distance(p, c.plot) < 4)
                {
                    return None;
                }
                let site = g.neighborhood(p, 1).find(|&q| {
                    q != p
                        && b.is_passable_land(q)
                        && b.owner(q).is_none()
                        && b.natural_wonder(q).is_none()
                        && b.improvement(q).is_none()
                })?;
                let port = g
                    .neighborhood(p, 1)
                    .find(|&q| b.is_navigable_water(q) && b.owner(q).is_none())?;
                let deck = g
                    .in_radius(p, 3)
                    .find(|&(q, d)| d >= 2 && b.is_navigable_water(q) && b.owner(q).is_none())?
                    .0;
                Some((p, site, port, deck))
            })
            .unwrap();
        let settler = spawn_at(w, B, UnitKind::Settler, center);
        let city = lifecycle::apply_found_city(w, B, settler, center, "Outpost".into());
        economy::complete_item(
            w,
            city,
            ProductionItem::District {
                kind: c6_core::DistrictKind::Encampment,
                plot: site,
            },
        );
        let fort = w.state().board().district(site).unwrap();
        w.edit_city(city, |c| {
            c.outer_max_hp = 200;
            c.outer_hp = 200;
        });
        let ship = spawn_at(w, A, kind("battleship"), port);
        for key in ["bombardment", "rolling_barrage"] {
            promote(w, ship, key);
        }
        let carrier = spawn_at(w, A, UnitKind::AircraftCarrier, deck);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Carrier(carrier));
        (ship, bomber, city, fort, center, site)
    });
    for (id, mode, strength) in [
        (ship, AttackMode::Ranged, 87),
        (bomber, AttackMode::Bombard, 110),
    ] {
        for (target, plot) in [
            (CombatTarget::City(city), center),
            (CombatTarget::District(fort), site),
        ] {
            let mut branch = checkpoint(&sim);
            let v = view(&branch);
            let f = v
                .iter_legal_attacks(id)
                .collect::<Vec<_>>()
                .into_iter()
                .find(|a| a.target_plot == plot)
                .unwrap();
            assert_eq!(f.target, target);
            assert_eq!(f.forecast.attacker_strength, strength);
            assert_eq!(f.forecast.defender_damage, 1);
            if id == bomber {
                assert_eq!(
                    c6_sim::combat::air::forecast(branch.world(), v.actor(), id, plot)
                        .unwrap()
                        .combat,
                    f.forecast
                );
            }
            let mut rng = branch.state().rng().gameplay;
            rng.below(12);
            rng.below(12);
            let result = branch.trace_decision(A, strike(id, plot, mode)).unwrap();
            assert_eq!(branch.state().rng().gameplay, rng);
            let wall = result
                .iter()
                .find_map(|e| match e {
                    c6_sim::Observation::CombatResolved {
                        outcome: c6_sim::combat::CombatOutcome { wall_damage, .. },
                        ..
                    } => Some(*wall_damage),
                    _ => None,
                })
                .unwrap();
            let c = branch.state().cities().get(city).unwrap();
            let d = branch.state().districts().get(fort).unwrap();
            assert_eq!(
                c.outer_hp,
                if plot == center {
                    200 - wall as i16
                } else {
                    200
                }
            );
            if plot == site {
                assert_eq!(d.outer_hp, 200 - wall as i16);
            }
            let u = branch.state().units().get(id).unwrap();
            assert_eq!((u.xp, u.attacks_remaining), (4, 0));
            assert!(u.movement.is_zero());
        }
    }
}

#[test]
fn land_recon_uses_the_land_ranged_penalty_against_a_ship() {
    let (mut sim, (ranger, ship, target)) = duel(|w, rome, _| {
        let b = w.state().board();
        let home = w.state().cities().get(rome).unwrap().plot;
        let (shore, target) = b
            .geometry()
            .in_radius(home, 18)
            .find_map(|(p, _)| {
                if !b.is_passable_land(p) || b.owner(p).is_some() {
                    return None;
                }
                let target = b
                    .geometry()
                    .neighborhood(p, 1)
                    .find(|&q| b.is_navigable_water(q) && b.owner(q).is_none())?;
                Some((p, target))
            })
            .unwrap();
        (
            spawn_at(w, A, kind("ranger"), shore),
            spawn_at(w, B, kind("frigate"), target),
            target,
        )
    });
    let v = view(&sim);
    let f = v
        .projected_attack(ranger, AttackMode::Ranged, target)
        .unwrap();
    assert_eq!(f.forecast.attacker_strength, 43);
    assert_eq!(f.forecast.defender_strength, 45);
    let mut rng = sim.state().rng().gameplay;
    let damage = combat::compute_damage(43, 45, rng.below(12) as i32, 100);
    sim.execute(A, strike(ranger, target, AttackMode::Ranged))
        .unwrap();
    assert_eq!(
        sim.state().units().get(ship).unwrap().hp,
        100 - damage as i16
    );
    assert_eq!(sim.state().rng().gameplay, rng);
}
