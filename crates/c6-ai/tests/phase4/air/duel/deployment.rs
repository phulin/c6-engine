//! Operation timing on the stock Duel board. Replay each command from a save.
use super::*;
use c6_core::EntityId;
use c6_core::UnitKind;
use c6_rules::Device;
use combat::weapons::{Launcher, Strike};
use missions::{issue, pass_to};

struct Sortie {
    deck: UnitId,
    fighter: UnitId,
    bomber: UnitId,
    origin: PlotId,
    next: PlotId,
    enemy: PlotId,
    field: Base,
}

fn sortie(bomber_hp: i16) -> (Simulator, Sortie) {
    duel(|w, rome, _| {
        let b = w.state().board();
        let g = b.geometry();
        let water = |p| {
            b.is_navigable_water(p)
                && b.owner(p).is_none()
                && !w.state().units().iter().any(|(_, u)| u.plot == p)
        };
        let (origin, next, enemy) = g
            .in_radius(Base::Center(rome).plot(w.state()).unwrap(), 20)
            .find_map(|(p, _)| {
                if !water(p) {
                    return None;
                }
                let next = g.neighborhood(p, 1).find(|&q| q != p && water(q))?;
                let enemy = g
                    .in_radius(p, 2)
                    .find(|&(q, d)| d == 2 && water(q) && g.distance(next, q) == 2)?
                    .0;
                Some((p, next, enemy))
            })
            .unwrap();
        let site = strip_site(w.state(), origin, 3, 12);
        let field = strip(w, A, site);
        let fighter = plane(w, A, UnitKind::Fighter, field);
        let deck = spawn_at(w, A, UnitKind::AircraftCarrier, origin);
        let foreign = spawn_at(w, B, UnitKind::AircraftCarrier, enemy);
        let bomber = plane(w, B, UnitKind::Bomber, Base::Carrier(foreign));
        w.edit_unit(bomber, |u| u.hp = bomber_hp);
        w.edit_arsenal(B, |a| a.weapons = [1, 0]);
        Sortie {
            deck,
            fighter,
            bomber,
            origin,
            next,
            enemy,
            field,
        }
    })
}

#[test]
fn exhausted_deploy_replaces_a_held_sortie_and_intercepts_over_the_departed_deck() {
    let (
        mut game,
        Sortie {
            deck,
            fighter,
            bomber,
            origin,
            next,
            enemy,
            field,
        },
    ) = sortie(50);
    let base = Base::Carrier(deck);
    issue(
        &mut game,
        Command::Air(Order::Rebase {
            unit: fighter,
            base,
        }),
    );
    issue(
        &mut game,
        Command::Combat(CombatOrder::AirAttack {
            attacker: fighter,
            plot: enemy,
        }),
    );
    let v = view(&game);
    assert!(v.can_cancel(fighter));
    let deploy = Order::Patrol {
        unit: fighter,
        plot: next,
    };
    assert!(
        c6_sim::combat::air::patrol_targets(game.rules(), game.state(), v.actor(), fighter)
            .any(|p| p == next)
    );
    assert!(
        !c6_sim::combat::air::forecast_order(
            game.rules(),
            game.state(),
            v.actor(),
            Order::Patrol {
                unit: fighter,
                plot: enemy
            }
        )
        .is_some()
    );
    let prediction =
        c6_sim::combat::air::forecast_order(game.rules(), game.state(), v.actor(), deploy).unwrap();
    assert_eq!(
        (prediction.plot, prediction.base, prediction.patrol),
        (origin, base, true)
    );
    let stamp = game.state().arrival_order(fighter);
    issue(&mut game, Command::Air(deploy));
    assert_eq!(game.state().arrival_order(fighter), stamp);
    assert_eq!(
        view(&game)
            .own_unit(fighter)
            .and_then(|_| game.state().flight(fighter))
            .unwrap()
            .patrol,
        Some(origin)
    );
    assert!(!view(&game).can_cancel(fighter));
    assert_eq!(view(&game).own_unit(fighter).unwrap().attacks_remaining, 1);
    for order in [
        Order::Rebase {
            unit: fighter,
            base: field,
        },
        Order::Return { unit: fighter },
    ] {
        assert!(
            !c6_sim::combat::air::forecast_order(
                game.rules(),
                game.state(),
                view(&game).actor(),
                order
            )
            .is_some()
        );
        assert!(game.validate(A, &Command::Air(order)).is_err());
    }
    issue(&mut game, step(deck, next));
    assert_eq!(view(&game).own_unit(fighter).unwrap().plot, origin);
    pass_to(&mut game, B);
    let launch = Strike {
        launcher: Launcher::Unit(bomber),
        device: Device::Nuclear,
        target: origin,
    };
    let forecast = c6_sim::combat::weapons::project(game.world(), B, launch).unwrap();
    assert_eq!(forecast.defense.interceptor, Some(fighter));
    assert!(forecast.delivery.intercepted && forecast.interceptor_damage > 0);
    issue(&mut game, Command::Launch(launch));

    assert!(!game.state().has_fallout());
    assert_eq!(
        game.state().players().get(B).unwrap().arsenal.weapons,
        [0, 0]
    );
    assert!(game.state().units().get(fighter).unwrap().hp < 100);
    pass_to(&mut game, A);
    let u = view(&game).own_unit(fighter).unwrap();
    assert_eq!(
        (u.plot, u.attacks_remaining, u.movement),
        (origin, 1, u.movement_start)
    );
    assert_eq!(
        view(&game)
            .own_unit(fighter)
            .and_then(|_| game.state().flight(fighter))
            .unwrap()
            .patrol,
        Some(origin)
    );
    issue(&mut game, Command::Air(Order::Return { unit: fighter }));
    assert_eq!(view(&game).own_unit(fighter).unwrap().plot, next);
}

#[test]
fn held_attack_suspends_interception_and_only_update_restores_it_at_the_new_position() {
    let (
        mut game,
        Sortie {
            deck,
            fighter,
            bomber,
            origin,
            next,
            enemy,
            ..
        },
    ) = sortie(1);
    issue(
        &mut game,
        Command::Air(Order::Rebase {
            unit: fighter,
            base: Base::Carrier(deck),
        }),
    );
    pass_to(&mut game, A);
    issue(
        &mut game,
        Command::Air(Order::Patrol {
            unit: fighter,
            plot: next,
        }),
    );
    let defense = |game: &Simulator| {
        c6_sim::combat::air::forecast(game.world(), B, bomber, origin)
            .unwrap()
            .visible_defense
            .interceptor
    };
    assert_eq!(defense(&game), Some(fighter));
    issue(
        &mut game,
        Command::Combat(CombatOrder::AirAttack {
            attacker: fighter,
            plot: enemy,
        }),
    );
    assert_eq!(defense(&game), None);
    assert_eq!(view(&game).own_unit(fighter).unwrap().plot, next);
    assert_eq!(
        view(&game)
            .own_unit(fighter)
            .and_then(|_| game.state().flight(fighter))
            .unwrap()
            .patrol,
        None
    );
    let mut canceled = checkpoint(&game);
    issue(
        &mut canceled,
        Command::Movement(MovementOrder::Cancel { unit: fighter }),
    );
    assert_eq!(defense(&canceled), None);
    pass_to(&mut canceled, A);
    assert_eq!(
        view(&canceled).own_unit(fighter).unwrap().attacks_remaining,
        1
    );
    assert_eq!(
        view(&canceled)
            .own_unit(fighter)
            .and_then(|_| canceled.state().flight(fighter))
            .unwrap()
            .patrol,
        None
    );
    // Move through the original patrol plot and back while HOLD is active.
    issue(&mut game, step(deck, next));
    issue(&mut game, step(deck, origin));
    assert_eq!(view(&game).own_unit(fighter).unwrap().plot, origin);
    let target = game
        .runtime()
        .units_at(enemy)
        .find(|&id| id != bomber)
        .unwrap();
    pass_to(&mut game, A);
    let u = view(&game).own_unit(fighter).unwrap();
    assert_eq!(
        (u.plot, u.attacks_remaining, u.standing_order),
        (origin, 0, StandingOrder::None)
    );
    assert_eq!(
        view(&game)
            .own_unit(fighter)
            .and_then(|_| game.state().flight(fighter))
            .unwrap()
            .patrol,
        Some(origin)
    );
    assert!(game.state().units().get(bomber).is_none());
    assert!(game.state().units().get(target).is_some());
}

#[test]
fn deploying_in_place_finishes_moves_without_changing_existing_healing_eligibility() {
    let (mut game, (fighter, plot)) = duel(|w, rome, _| {
        let base = Base::Center(rome);
        let unit = plane(w, A, UnitKind::Fighter, base);
        w.edit_unit(unit, |u| u.hp = 40);
        (unit, base.plot(w.state()).unwrap())
    });
    let recovery = view(&game)
        .own_unit(fighter)
        .map(|u| c6_sim::movement::orders::recovery(game.world(), u))
        .unwrap();
    assert!(recovery > 0);
    issue(
        &mut game,
        Command::Air(Order::Patrol {
            unit: fighter,
            plot,
        }),
    );
    assert!(view(&game).own_unit(fighter).unwrap().movement.is_zero());
    assert_eq!(
        view(&game)
            .own_unit(fighter)
            .map(|u| c6_sim::movement::orders::recovery(game.world(), u)),
        Some(recovery)
    );
    pass_to(&mut game, A);
    assert_eq!(view(&game).own_unit(fighter).unwrap().hp, 40 + recovery);
    assert_eq!(
        view(&game)
            .own_unit(fighter)
            .map(|u| c6_sim::movement::orders::recovery(game.world(), u)),
        Some(0)
    );
}

#[test]
fn capital_breach_needs_a_second_strike_and_a_ground_capture_after_the_siege_check() {
    let (mut game, (city, center, first, second, guard, infantry)) = duel(|w, _, city| {
        let center = Base::Center(city).plot(w.state()).unwrap();
        let runway = strip_site(w.state(), center, 3, 7);
        let base = strip(w, A, runway);
        let first = plane(w, A, UnitKind::Bomber, base);
        let second = plane(w, A, UnitKind::Bomber, base);
        let guard = spawn_at(w, B, UnitKind::Warrior, center);
        w.add_city_building(city, c6_core::BuildingKind::AncientWalls);
        w.edit_city(city, |c| {
            c.hp = 2;
            c.outer_hp = 100;
            c.outer_max_hp = 100;
        });
        let mut infantry = None;
        for p in w
            .state()
            .board()
            .geometry()
            .neighbors_raw(center)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if w.state().board().is_passable_land(p) {
                if infantry.is_none() {
                    infantry = Some(spawn_at(w, A, UnitKind::Infantry, p));
                } else {
                    spawn_at(w, A, UnitKind::Archer, p);
                }
            } else if w.state().board().is_navigable_water(p) {
                spawn_at(w, A, UnitKind::AircraftCarrier, p);
            }
        }
        (city, center, first, second, guard, infantry.unwrap())
    });
    assert_eq!(view(&game).visible_siege(center), Some(true));
    for (id, hp) in [(first, 1), (second, 0)] {
        let mut rng = game.state().rng().gameplay;
        let f =
            c6_sim::combat::air::forecast(game.world(), view(&game).actor(), id, center).unwrap();
        assert_eq!(f.target, CombatTarget::City(city));
        if id == first {
            assert_eq!(f.combat.defender_damage, 1);
            assert!(f.combat.wall_damage >= 100);
        } else {
            assert!(f.combat.defender_damage > 1);
        }
        rng.below(12);
        rng.below(12);
        let events = issue(&mut game, strike(id, center, AttackMode::Bombard));
        assert!(events.iter().any(|e| matches!(
            e,
            c6_sim::Observation::CombatResolved {
                outcome: c6_sim::combat::CombatOutcome {
                    city_captured: None,
                    defender_killed: false,
                    ..
                },
                ..
            }
        )));
        assert_eq!(rng, game.state().rng().gameplay);
        let c = game.state().cities().get(city).unwrap();
        assert_eq!((c.owner, c.hp, c.outer_hp), (B, hp, 0));
        assert_eq!(game.state().units().get(guard).unwrap().hp, 100);
    }
    let district = game.state().board().district(center).unwrap();
    assert_eq!(
        game.state()
            .districts()
            .get(district)
            .unwrap()
            .last_damage_turn,
        Some(310)
    );
    let mut relieved = checkpoint(&game);
    issue(
        &mut relieved,
        Command::Unit(UnitOrder::Delete { unit: infantry }),
    );
    assert_eq!(view(&relieved).visible_siege(center), Some(false));
    pass_to(&mut relieved, A);
    assert_eq!(relieved.state().cities().get(city).unwrap().hp, 20);
    pass_to(&mut game, A);
    assert_eq!(game.state().cities().get(city).unwrap().hp, 0);
    let events = issue(&mut game, strike(infantry, center, AttackMode::Melee));
    assert!(events.iter().any(
        |e| matches!(e,c6_sim::Observation::CombatResolved {outcome:c6_sim::combat::CombatOutcome{city_captured:Some(id),..},..} if *id==city)
    ));
    assert!(game.state().units().get(guard).is_none());
    assert_eq!(game.state().units().get(infantry).unwrap().plot, center);
    let c = game.state().cities().get(city).unwrap();
    assert_eq!((c.owner, c.original_owner, c.hp), (A, B, c.max_hp / 2));
    assert_eq!(game.state().pending_capture().unwrap().city, city);
    issue(
        &mut game,
        Command::City(CityOrder::ResolveCapture {
            city,
            disposition: Choice::Keep,
        }),
    );
    assert_eq!(game.state().victory().unwrap().winner, A);
}
