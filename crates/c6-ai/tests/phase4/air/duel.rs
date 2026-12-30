//! Late-game checkpoints of the README match. Use the generated terrain,
//! both capital sites and the default minor seats throughout.
use super::*;
use c6_core::UnitKind;
use c6_rules::{Era, Leader};
use combat::CombatTarget;

fn duel<T>(setup: impl FnOnce(&mut WorldMut<'_>, CityId, CityId) -> T) -> (Simulator, T) {
    let r = stock_rules();
    let mut s = Simulator::new_stock_with_setup(
        Default::default(),
        c6_sim::StockSetup {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
    )
    .unwrap()
    .snapshot();
    let mut context = c6_sim::SimRuntime::setup();
    let mut w = s.world_mut(&mut context);
    for actor in [A, B, C, PlayerId::new(3)] {
        let units = w.state().players().get(actor).unwrap().units.clone();
        let settler = *units
            .iter()
            .find(|&&id| w.state().units().get(id).unwrap().kind == UnitKind::Settler)
            .unwrap();
        let site = lifecycle::can_found_city(r, w.state(), actor, settler).unwrap();
        lifecycle::apply_found_city(&mut w, actor, settler, site, String::new());
        if actor == A || actor == B {
            for id in units {
                if id != settler {
                    w.remove_unit(id);
                }
            }
            let player = w.player_mut(actor).unwrap();
            for t in r.techs.iter().filter(|t| t.era <= Era::Atomic) {
                player.techs.insert(t.kind.index());
            }
            player.strategic_stock[c6_core::ResourceKind::Aluminum.index()] = 40;
            player.set_gold(200_000);
        }
    }
    let rome = w.state().players().get(A).unwrap().capital;
    let qin = w.state().players().get(B).unwrap().capital;
    w.set_turn(310);
    w.set_world_era(Era::Atomic);
    w.set_met(A, B);
    w.set_war(A, B, true);
    w.congress_mut().next_session = 330;
    let data = setup(&mut w, rome, qin);
    c6_sim::visibility::refresh_all(&mut w);
    (Simulator::from_snapshot(s), data)
}

fn checkpoint(sim: &Simulator) -> Simulator {
    let bytes = bincode::serialize(sim.state()).unwrap();
    Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap())
}

fn plane(w: &mut WorldMut<'_>, owner: PlayerId, kind: UnitKind, base: Base) -> UnitId {
    let id = spawn_at(w, owner, kind, base.plot(w.state()).unwrap());
    w.base_aircraft(id, base);
    id
}
fn promote(w: &mut WorldMut<'_>, unit: UnitId, key: &str) {
    let n = stock_rules()
        .promotions
        .iter()
        .position(|p| p.key == key)
        .unwrap();
    w.edit_unit(unit, |u| {
        u.promotions.insert(n);
    });
}
fn view(sim: &Simulator) -> PlayerView<'_> {
    PlayerView::from_simulator(sim, A).unwrap()
}
fn step(unit: UnitId, to: PlotId) -> Command {
    Command::Movement(MovementOrder::MoveUnit { unit, to })
}
fn strike(attacker: UnitId, plot: PlotId, mode: AttackMode) -> Command {
    Command::Combat(CombatOrder::Attack {
        attacker,
        plot,
        mode,
    })
}
fn strip_site(s: &GameState, origin: PlotId, near: u32, far: u32) -> PlotId {
    let b = s.board();
    b.geometry()
        .in_radius(origin, far)
        .find(|&(p, d)| {
            d >= near
                && b.owner(p).is_none()
                && b.is_passable_land(p)
                && !b.is_hills(p)
                && b.improvement(p).is_none()
                && b.natural_wonder(p).is_none()
                && b.resource(p).is_none()
                && !s.units().iter().any(|(_, u)| u.plot == p)
        })
        .unwrap()
        .0
}
fn strip(w: &mut WorldMut<'_>, owner: PlayerId, p: PlotId) -> Base {
    w.set_feature(p, c6_rules::Feature::None);
    w.set_improvement_by(p, c6_core::ImprovementKind::Airstrip, Some(owner));
    Base::Airstrip(p)
}

#[test]
fn patrol_tracks_the_deployed_hex_until_the_carrier_exceeds_range() {
    let (mut sim, (ship, jet, bomber, patrol, next, last)) = duel(|w, _, qin| {
        let b = w.state().board();
        let g = b.geometry();
        let city = w.state().cities().get(qin).unwrap().plot;
        let (start, next, last, patrol) = g
            .in_radius(city, 16)
            .find_map(|(p, _)| {
                let course = [
                    p,
                    g.neighbor(p, c6_core::Direction::East)?,
                    g.neighbor(
                        g.neighbor(p, c6_core::Direction::East)?,
                        c6_core::Direction::East,
                    )?,
                ];
                if !course
                    .iter()
                    .all(|&q| b.is_navigable_water(q) && b.owner(q).is_none())
                {
                    return None;
                }
                let patrol = g
                    .in_radius(p, 7)
                    .find(|&(q, d)| {
                        d == 7
                            && g.distance(q, course[2]) == 9
                            && b.is_navigable_water(q)
                            && b.owner(q).is_none()
                    })?
                    .0;
                Some((p, course[1], course[2], patrol))
            })
            .unwrap();
        let ship = spawn_at(w, A, UnitKind::AircraftCarrier, start);
        let jet = plane(w, A, UnitKind::Fighter, Base::Carrier(ship));
        let bomber = plane(w, A, UnitKind::Bomber, Base::Carrier(ship));
        w.patrol(jet, Some(patrol));
        (ship, jet, bomber, patrol, next, last)
    });
    assert!(available_base(stock_rules(), sim.state(), A, Base::Carrier(ship)).is_none());
    sim.execute(A, step(ship, next)).unwrap();
    assert_eq!(
        view(&sim)
            .own_unit(jet)
            .and_then(|_| sim.state().flight(jet))
            .unwrap()
            .patrol,
        Some(patrol)
    );
    assert_eq!(view(&sim).own_unit(bomber).unwrap().plot, next);
    assert_eq!(view(&sim).own_unit(jet).unwrap().plot, patrol);
    assert!(sim.runtime().units_at(patrol).any(|id| id == jet));
    assert!(!sim.runtime().units_at(next).any(|id| id == jet));
    let mut branch = checkpoint(&sim);
    branch
        .execute(A, Command::Unit(UnitOrder::Delete { unit: ship }))
        .unwrap();
    for id in [ship, jet, bomber] {
        assert!(branch.state().units().get(id).is_none());
    }
    let mut replay = checkpoint(&sim);
    for game in [&mut sim, &mut replay] {
        game.execute(A, step(ship, last)).unwrap();
        assert_eq!(
            view(game)
                .own_unit(jet)
                .and_then(|_| game.state().flight(jet))
                .unwrap()
                .patrol,
            None
        );
        assert_eq!(view(game).own_unit(jet).unwrap().plot, last);
        assert!(game.state().arrival_order(jet) < game.state().arrival_order(bomber));
        assert!(view(game).own_unit(jet).unwrap().movement.is_zero());
        assert!(!view(game).own_unit(bomber).unwrap().movement.is_zero());
    }
    assert!(sim.state() == replay.state());
}

#[test]
fn neutral_airstrip_can_be_bombed_or_overrun_before_the_owners_activation() {
    let (mut sim, (target, bomber, guard, fighter, carrier)) = duel(|w, rome, qin| {
        let b = w.state().board();
        let enemy = w.state().cities().get(qin).unwrap().plot;
        let target = strip_site(w.state(), enemy, 3, 6);
        let from = b
            .geometry()
            .neighborhood(target, 1)
            .find(|&p| p != target && b.is_passable_land(p) && b.owner(p).is_none())
            .unwrap();
        let port = b
            .geometry()
            .in_radius(target, 15)
            .find(|&(p, _)| b.is_navigable_water(p) && b.owner(p).is_none())
            .unwrap()
            .0;
        let staging = strip_site(w.state(), target, 4, 8);
        let base = strip(w, A, staging);
        let bomber = plane(w, A, UnitKind::Bomber, base);
        let base = strip(w, B, target);
        let fighter = plane(w, B, UnitKind::Fighter, base);
        let guard = spawn_at(w, A, UnitKind::Infantry, from);
        let carrier = spawn_at(w, B, UnitKind::AircraftCarrier, port);
        strips::open_turn(w, rome);
        (target, bomber, guard, fighter, carrier)
    });
    let mut branch = checkpoint(&sim);
    let f = c6_sim::combat::air::forecast(branch.world(), view(&branch).actor(), bomber, target)
        .unwrap();
    assert_eq!(f.target, CombatTarget::Location(target));
    assert!(f.combat.pillaged);
    branch
        .execute(A, strike(bomber, target, AttackMode::Bombard))
        .unwrap();
    assert!(branch.state().board().is_improvement_pillaged(target));
    sim.execute(A, step(guard, target)).unwrap();
    assert_eq!(
        sim.state().flight(fighter).unwrap().base,
        Base::Airstrip(target)
    );
    assert_eq!(sim.state().board().improvement_owner(target), Some(B));
    let mut replay = checkpoint(&sim);
    for game in [&mut sim, &mut replay] {
        game.execute(A, Command::EndTurn).unwrap();
        assert_eq!(game.state().board().improvement_owner(target), Some(A));
        assert_eq!(
            game.state().flight(fighter).unwrap().base,
            Base::Carrier(carrier)
        );
    }
    assert!(sim.state() == replay.state());
}

#[test]
fn air_defense_intercepts_a_promoted_bomber_over_ground_and_city() {
    let (mut sim, (bomber, ace, aa, infantry, center, ground)) = duel(|w, _, qin| {
        let center = w.state().cities().get(qin).unwrap().plot;
        let b = w.state().board();
        let ground = b
            .geometry()
            .neighborhood(center, 1)
            .find(|&p| p != center && b.is_passable_land(p))
            .unwrap();
        let start = strip_site(w.state(), center, 4, 7);
        let base = strip(w, A, start);
        let bomber = plane(w, A, UnitKind::Bomber, base);
        let ace = plane(w, B, UnitKind::Fighter, Base::Center(qin));
        w.patrol(ace, Some(center));
        promote(w, ace, "dogfighting");
        promote(w, ace, "interceptor");
        for key in [
            "box_formation",
            "evasive_maneuvers",
            "close_air_support",
            "long_range",
        ] {
            promote(w, bomber, key);
        }
        let aa = spawn_at(w, B, UnitKind::AntiairGun, ground);
        let infantry = spawn_at(w, B, UnitKind::Infantry, ground);
        let scout = w
            .state()
            .board()
            .geometry()
            .neighborhood(center, 1)
            .find(|&p| p != center && p != ground && w.state().board().is_passable_land(p))
            .unwrap();
        spawn_at(w, A, UnitKind::Scout, scout);
        w.edit_city(qin, |c| {
            c.outer_max_hp = 200;
            c.outer_hp = 200;
        });
        (bomber, ace, aa, infantry, center, ground)
    });
    let mut city = checkpoint(&sim);
    for (game, plot) in [(&mut sim, ground), (&mut city, center)] {
        let rng = game.state().rng().gameplay;
        let v = view(game);
        assert_eq!(v.attack_range(bomber, AttackMode::Bombard), Some(12));
        let f = c6_sim::combat::air::forecast(game.world(), v.actor(), bomber, plot).unwrap();
        if plot == ground {
            assert_eq!(f.target, CombatTarget::Unit(infantry));
        } else {
            assert!(matches!(f.target, CombatTarget::City(_)));
            assert!(f.combat.wall_damage > 0);
        }
        assert_eq!(f.visible_defense.interceptor, Some(ace));
        assert_eq!(f.visible_defense.anti_air, Some(aa));
        assert_eq!(
            f.combat.attacker_damage,
            f.from_interceptor + f.from_anti_air
        );
        assert!(f.from_interceptor > 0 && f.from_anti_air > 0 && f.to_interceptor > 0);
        assert_eq!(
            v.iter_legal_attacks(bomber)
                .collect::<Vec<_>>()
                .into_iter()
                .find(|o| o.target_plot == plot)
                .unwrap()
                .forecast,
            f.combat
        );
        assert_eq!(game.state().rng().gameplay, rng);
        let mut replay = checkpoint(game);
        let cmd = strike(bomber, plot, AttackMode::Bombard);
        game.execute(A, cmd.clone()).unwrap();
        replay.execute(A, cmd).unwrap();
        assert!(game.state() == replay.state());
        assert_eq!(game.state().flight(ace).unwrap().last_intercept, Some(310));
        if plot == ground {
            assert!(
                game.state()
                    .units()
                    .get(infantry)
                    .is_none_or(|u| u.hp < 100)
            );
        } else {
            assert!(game.state().city_at_plot(center).unwrap().1.outer_hp < 200);
        }
    }
}

#[test]
fn patrol_closes_the_last_approach_without_projecting_zone_of_control() {
    let r = stock_rules();
    let (mut sim, (district, plane, patrol, base)) = duel(|w, _, qin| {
        let city = w.state().cities().get(qin).unwrap().plot;
        let b = w.state().board();
        let g = b.geometry();
        // Outer district with one neutral approach open to a Roman patrol.
        let (site, patrol) = g
            .in_radius(city, 2)
            .find_map(|(p, d)| {
                if d != 2
                    || !b.is_passable_land(p)
                    || b.owner(p).is_some()
                    || b.improvement(p).is_some()
                {
                    return None;
                }
                let q = g.neighborhood(p, 1).find(|&q| {
                    g.distance(city, q) == 3 && b.owner(q).is_none() && b.is_passable_land(q)
                })?;
                Some((p, q))
            })
            .unwrap();
        let start = strip_site(w.state(), patrol, 3, 6);
        let around = g.neighbors_raw(site);
        w.transfer_territory(qin, site);
        economy::complete_item(
            w,
            qin,
            ProductionItem::District {
                kind: c6_core::DistrictKind::Encampment,
                plot: site,
            },
        );
        let district = w.state().board().district(site).unwrap();
        for p in around.into_iter().filter(|&p| p != patrol && p.is_some()) {
            let b = w.state().board();
            if b.is_passable_land(p) {
                spawn_at(w, A, UnitKind::Archer, p);
            } else if b.is_navigable_water(p) {
                spawn_at(
                    w,
                    A,
                    r.units.iter().find(|d| d.key == "battleship").unwrap().kind,
                    p,
                );
            }
        }
        let base = strip(w, A, start);
        let plane = plane(w, A, UnitKind::Fighter, base);
        (district, plane, patrol, start)
    });
    let siege = |s: &Simulator| {
        PlayerView::from_simulator(s, B)
            .unwrap()
            .own_district(district)
            .map(|_| c6_sim::combat::besieged(s.world(), district))
    };
    assert_eq!(siege(&sim), Some(false));
    let order = Order::Patrol {
        unit: plane,
        plot: patrol,
    };
    assert!(
        c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), view(&sim).actor(), order)
            .is_some()
    );
    sim.execute(A, Command::Air(order)).unwrap();
    assert_eq!(siege(&sim), Some(true));
    assert!(sim.runtime().units_at(base).all(|id| id != plane));
    assert_eq!(view(&sim).own_unit(plane).unwrap().plot, patrol);
    let mut replay = checkpoint(&sim);
    assert_eq!(siege(&replay), Some(true));
    replay
        .execute(A, Command::Unit(UnitOrder::Delete { unit: plane }))
        .unwrap();
    assert_eq!(siege(&replay), Some(false));
}

#[test]
fn city_capture_removes_the_actual_patrol_and_opens_the_seized_center_for_rebasing() {
    let (mut sim, (target, site, infantry, patrol, reinforcement, spare)) = duel(|w, _, qin| {
        let home = w.state().cities().get(qin).unwrap().plot;
        let b = w.state().board();
        let (site, from) = b
            .geometry()
            .in_radius(home, 8)
            .find_map(|(p, d)| {
                if d < 5
                    || !b.is_passable_land(p)
                    || b.owner(p).is_some()
                    || b.improvement(p).is_some()
                    || b.natural_wonder(p).is_some()
                    || w.state()
                        .cities()
                        .iter()
                        .any(|(_, c)| b.geometry().distance(c.plot, p) < 4)
                {
                    return None;
                }
                let from = b.geometry().neighborhood(p, 1).find(|&q| {
                    q != p && b.is_passable_land(q) && b.owner(q).is_none() && !b.has_camp(q)
                })?;
                Some((p, from))
            })
            .unwrap();
        let settler = spawn_at(w, B, UnitKind::Settler, site);
        let target = lifecycle::apply_found_city(w, B, settler, site, "Frontier".into());
        w.edit_city(target, |c| c.hp = 1);
        let patrol = plane(w, B, UnitKind::Fighter, Base::Center(qin));
        w.patrol(patrol, Some(site));
        w.name_veteran(patrol, "Guard".into());
        let infantry = spawn_at(w, A, UnitKind::Infantry, from);
        let start = strip_site(w.state(), site, 4, 12);
        let base = strip(w, A, start);
        let reinforcement = plane(w, A, UnitKind::Fighter, base);
        let spare = plane(w, A, UnitKind::Bomber, base);
        (target, site, infantry, patrol, reinforcement, spare)
    });
    let rebase = |unit| Order::Rebase {
        unit,
        base: Base::Center(target),
    };
    assert_eq!(
        sim.state()
            .units()
            .get(patrol)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(patrol)),
        Some("Guard")
    );
    assert_eq!(
        sim.state()
            .cities()
            .get(target)
            .filter(|c| c.owner == view(&sim).actor() || view(&sim).is_visible(c.plot))
            .map(|c| c.name.as_str()),
        Some("Frontier")
    );
    assert!(
        !c6_sim::combat::air::forecast_order(
            sim.rules(),
            sim.state(),
            view(&sim).actor(),
            rebase(reinforcement)
        )
        .is_some()
    );
    sim.execute(A, strike(infantry, site, AttackMode::Melee))
        .unwrap();
    assert!(sim.state().units().get(patrol).is_none());
    assert_eq!(
        sim.state()
            .units()
            .get(patrol)
            .filter(|u| u.owner == view(&sim).actor()
                || c6_sim::visibility::sees_unit(sim.rules(), sim.state(), view(&sim).player(), u))
            .and_then(|_| sim.state().unit_name(patrol)),
        None
    );
    let mut replay = checkpoint(&sim);
    for game in [&mut sim, &mut replay] {
        game.execute(
            A,
            Command::City(CityOrder::ResolveCapture {
                city: target,
                disposition: Choice::Keep,
            }),
        )
        .unwrap();
        assert_eq!(
            game.state()
                .cities()
                .get(target)
                .filter(|c| c.owner == view(game).actor() || view(game).is_visible(c.plot))
                .map(|c| c.name.as_str()),
            Some("Frontier")
        );
        game.execute(
            A,
            Command::City(CityOrder::NameCity {
                city: target,
                name: "Limes".into(),
            }),
        )
        .unwrap();
        assert_eq!(
            game.state()
                .cities()
                .get(target)
                .filter(|c| c.owner == view(game).actor() || view(game).is_visible(c.plot))
                .map(|c| c.name.as_str()),
            Some("Limes")
        );
        assert!(
            c6_sim::combat::air::forecast_order(
                game.rules(),
                game.state(),
                view(game).actor(),
                rebase(reinforcement)
            )
            .is_some()
        );
        game.execute(A, Command::Air(rebase(reinforcement)))
            .unwrap();
        assert!(
            !c6_sim::combat::air::forecast_order(
                game.rules(),
                game.state(),
                view(game).actor(),
                rebase(spare)
            )
            .is_some()
        );
        assert_eq!(view(game).own_unit(reinforcement).unwrap().plot, site);
        assert!(game.runtime().units_at(site).any(|id| id == infantry));
    }
    assert!(sim.state() == replay.state());
}

#[test]
fn docking_resolves_the_center_before_the_carrier_and_a_full_deck_reserves_returns() {
    let (mut sim, (city, ship, wing, home, patrol)) = duel(|w, rome, _| {
        let b = w.state().board();
        let origin = w.state().cities().get(rome).unwrap().plot;
        let coast = b
            .geometry()
            .in_radius(origin, 13)
            .find(|&(p, d)| {
                d >= 4
                    && b.is_coastal_land(p)
                    && b.is_passable_land(p)
                    && b.owner(p).is_none()
                    && b.improvement(p).is_none()
                    && b.natural_wonder(p).is_none()
                    && w.state()
                        .cities()
                        .iter()
                        .all(|(_, c)| b.geometry().distance(c.plot, p) >= 4)
            })
            .unwrap()
            .0;
        let settler = spawn_at(w, A, UnitKind::Settler, coast);
        let city = lifecycle::apply_found_city(w, A, settler, coast, "Port".into());
        let ship = spawn_at(w, A, UnitKind::AircraftCarrier, coast);
        let start = strip_site(w.state(), coast, 4, 12);
        let base = strip(w, A, start);
        let wing = std::array::from_fn::<_, 3, _>(|_| plane(w, A, UnitKind::Fighter, base));
        let patrol = plane(w, A, UnitKind::Fighter, Base::Carrier(ship));
        let sector = w
            .state()
            .board()
            .geometry()
            .neighborhood(coast, 1)
            .find(|&p| w.state().board().is_navigable_water(p))
            .unwrap();
        w.patrol(patrol, Some(sector));
        (city, ship, wing, coast, patrol)
    });
    let order = |unit| Order::Rebase {
        unit,
        base: Base::Carrier(ship),
    };
    for unit in wing[..2].iter().copied() {
        sim.execute(A, Command::Air(order(unit))).unwrap();
    }
    assert_eq!(
        view(&sim)
            .own_unit(wing[0])
            .and_then(|_| sim.state().flight(wing[0]))
            .unwrap()
            .base,
        Base::Center(city)
    );
    assert_eq!(
        view(&sim)
            .own_unit(wing[1])
            .and_then(|_| sim.state().flight(wing[1]))
            .unwrap()
            .base,
        Base::Carrier(ship)
    );
    assert!(
        !c6_sim::combat::air::forecast_order(
            sim.rules(),
            sim.state(),
            view(&sim).actor(),
            order(wing[2])
        )
        .is_some()
    );
    let mut resumed = checkpoint(&sim);
    resumed
        .execute(A, Command::Air(Order::Return { unit: patrol }))
        .unwrap();
    assert_eq!(view(&resumed).own_unit(patrol).unwrap().plot, home);
    resumed
        .execute(A, Command::Unit(UnitOrder::Delete { unit: ship }))
        .unwrap();
    assert!(
        view(&resumed)
            .own_unit(wing[0])
            .and_then(|_| resumed.state().flight(wing[0]))
            .is_some()
    );
    assert!(
        view(&resumed)
            .own_unit(wing[1])
            .and_then(|_| resumed.state().flight(wing[1]))
            .is_none()
    );
    assert!(
        view(&resumed)
            .own_unit(patrol)
            .and_then(|_| resumed.state().flight(patrol))
            .is_none()
    );
}

#[test]
fn a_damaged_hangar_does_not_evict_the_patrol_or_allow_new_planes() {
    let r = stock_rules();
    let (mut sim, (rome, fighter, other, base)) = duel(|w, rome, _| {
        let c = w.state().cities().get(rome).unwrap();
        let plot = c
            .territory
            .iter()
            .copied()
            .find(|&p| {
                p != c.plot
                    && w.state().board().is_passable_land(p)
                    && !w.state().board().is_hills(p)
            })
            .unwrap();
        let site = r
            .districts
            .iter()
            .find(|d| d.role == c6_rules::DistrictRole::Aerodrome)
            .unwrap()
            .kind;
        let hangar = r.buildings.iter().find(|b| b.key == "hangar").unwrap().kind;
        economy::complete_item(w, rome, ProductionItem::District { kind: site, plot });
        w.add_city_building(rome, hangar);
        let base = Base::Aerodrome(w.state().board().district(plot).unwrap());
        let fighter = plane(w, A, UnitKind::Fighter, base);
        for _ in 0..2 {
            plane(w, A, UnitKind::Bomber, base);
        }
        let center = w.state().cities().get(rome).unwrap().plot;
        w.patrol(fighter, Some(center));
        let start = strip_site(w.state(), plot, 4, 12);
        let strip = strip(w, A, start);
        let other = plane(w, A, UnitKind::Fighter, strip);
        w.pillage_building(rome, hangar);
        (rome, fighter, other, base)
    });
    assert_eq!(view(&sim).aerodrome_capacity(rome), Some((3, 3)));
    assert!(
        !c6_sim::combat::air::forecast_order(
            sim.rules(),
            sim.state(),
            view(&sim).actor(),
            Order::Rebase { unit: other, base }
        )
        .is_some()
    );
    let order = Order::Return { unit: fighter };
    assert!(
        c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), view(&sim).actor(), order)
            .is_some()
    );
    sim.execute(A, Command::Air(order)).unwrap();
    assert_eq!(
        view(&sim).own_unit(fighter).unwrap().plot,
        base.plot(sim.state()).unwrap()
    );
}

#[path = "duel/nuclear.rs"]
mod nuclear;

#[path = "duel/fleet.rs"]
mod fleet;

#[path = "duel/veterans.rs"]
mod veterans;

#[path = "duel/batteries.rs"]
mod batteries;

#[path = "duel/pairing.rs"]
mod pairing;

#[test]
fn duel_peace_moves_both_sides_and_keeps_the_patrol_parent_across_a_checkpoint() {
    let (mut sim, (guard, support, plane, base)) = duel(|w, rome, qin| {
        w.set_turn(321);
        let border = |city| {
            let s = w.state();
            let c = s.cities().get(city).unwrap();
            c.territory
                .iter()
                .copied()
                .find(|&p| p != c.plot && s.board().is_passable_land(p))
                .unwrap()
        };
        let visit = border(qin);
        let patrol = border(rome);
        let guard = spawn_at(w, A, UnitKind::Infantry, visit);
        let support = spawn_at(w, A, UnitKind::MilitaryEngineer, visit);
        w.link_escort(guard, support);
        let base = Base::Center(qin);
        let plane = plane(w, B, UnitKind::Fighter, base);
        w.patrol(plane, Some(patrol));
        (guard, support, plane, base)
    });
    sim.execute(
        A,
        Command::Diplomacy(c6_sim::DiplomacyOrder::MakePeace { target: B }),
    )
    .unwrap();
    let mut other = checkpoint(&sim);
    for game in [&mut sim, &mut other] {
        super::super::pacts::accept_peace(game, A, B);
        let s = game.state();
        let flight = s.flight(plane).unwrap();
        assert_eq!((flight.base, flight.patrol), (base, None));
        assert_ne!(s.board().owner(s.units().get(plane).unwrap().plot), Some(A));
        let to = s.units().get(guard).unwrap().plot;
        assert_ne!(s.board().owner(to), Some(B));
        assert_eq!(s.units().get(support).unwrap().plot, to);
        assert_eq!(
            s.escort_group(guard).members().collect::<Vec<_>>(),
            [guard, support]
        );
    }
    assert_eq!(sim.state(), other.state());
}

#[path = "duel/deployment.rs"]
mod deployment;
#[path = "duel/missions.rs"]
mod missions;

#[path = "duel/projections.rs"]
mod projections;

#[test]
fn concealed_scout_blocks_rebasing_only_when_resolving_the_order() {
    let (sim, (unit, base, guard, plot)) = duel(|w, rome, _| {
        let base = Base::Center(rome);
        let plot = base.plot(w.state()).unwrap();
        let site = strip_site(w.state(), plot, 4, 6);
        let field = strip(w, A, site);
        let unit = plane(w, A, UnitKind::Fighter, field);
        let guard = spawn_at(w, B, UnitKind::Scout, plot);
        promote(w, guard, "camouflage");
        (unit, base, guard, plot)
    });
    let order = Order::Rebase { unit, base };
    for mut game in [checkpoint(&sim), sim] {
        let v = view(&game);
        assert!(v.is_visible(plot));
        assert!(!v.iter_visible_foreign_units().any(|u| u.id == guard));
        assert!(
            c6_sim::combat::air::rebase_targets(game.rules(), game.state(), v.actor(), unit)
                .any(|b| b == base)
        );
        assert!(
            c6_sim::combat::air::forecast_order(game.rules(), game.state(), v.actor(), order)
                .is_some()
        );
        assert_eq!(
            c6_sim::combat::air::forecast_order(game.rules(), game.state(), v.actor(), order)
                .unwrap()
                .base,
            base
        );
        assert!(
            c6_sim::combat::air::patrol_targets(game.rules(), game.state(), v.actor(), unit)
                .any(|p| p == plot)
        );
        let before = game.snapshot();
        for attempt in [order, Order::Patrol { unit, plot }] {
            assert!(game.execute(A, Command::Air(attempt)).is_err());
            assert_eq!(game.state(), &before);
        }
    }
}
