//! Command continuations from late-game saves on the stock Duel map.
use super::*;
use c6_core::{ImprovementKind, UnitKind};
use c6_rules::Device;
use c6_sim::combat::weapons::{Launcher, Strike};

pub(super) fn issue(game: &mut Simulator, cmd: Command) -> Vec<GameEvent> {
    let actor = game.state().active_player();
    let mut resumed = checkpoint(game);
    let report = game
        .execute(actor, cmd.clone())
        .unwrap_or_else(|e| panic!("{actor:?} {cmd:?}: {e:?}"));
    resumed.execute(actor, cmd).unwrap();
    assert_eq!(game.state(), resumed.state());
    report.events
}

pub(super) fn pass_to(game: &mut Simulator, next: PlayerId) {
    for _ in 0..8 {
        issue(game, Command::ForceEndTurn);
        if game.state().active_player() == next {
            return;
        }
    }
    panic!("missing activation {next:?}");
}

#[test]
fn carrier_patrol_intercepts_between_deployment_sortie_and_recovery() {
    let r = stock_rules();
    let (mut game, (ship, fighter, sector, runway, raider, next)) = duel(|w, rome, _| {
        let s = w.state();
        let b = s.board();
        let g = b.geometry();
        let center = Base::Center(rome).plot(s).unwrap();
        let (sector, deck, next) = g
            .in_radius(center, 14)
            .find_map(|(p, d)| {
                if d < 5
                    || !b.is_passable_land(p)
                    || b.owner(p).is_some()
                    || b.improvement(p).is_some()
                    || b.resource(p).is_some()
                    || b.has_goody(p)
                    || b.has_camp(p)
                {
                    return None;
                }
                let mut sea = g
                    .neighborhood(p, 1)
                    .filter(|&q| b.is_navigable_water(q) && b.owner(q).is_none());
                Some((p, sea.next()?, sea.next()?))
            })
            .unwrap();
        let runway = strip_site(s, sector, 3, 4);
        w.set_improvement_by(sector, ImprovementKind::Fort, Some(A));
        let ship = spawn_at(w, A, UnitKind::AircraftCarrier, deck);
        let fighter = plane(w, A, UnitKind::Fighter, Base::Carrier(ship));
        let base = strip(w, B, runway);
        let raider = plane(w, B, UnitKind::Bomber, base);
        (ship, fighter, sector, runway, raider, next)
    });
    issue(
        &mut game,
        Command::Air(Order::Patrol {
            unit: fighter,
            plot: sector,
        }),
    );
    let grant = r.improvement(ImprovementKind::Fort).grant_fortification;
    assert!(grant > 0);
    assert_eq!(
        view(&game).own_unit(fighter).unwrap().fortified_turns,
        grant
    );
    issue(&mut game, step(ship, next));
    assert_eq!(view(&game).own_unit(fighter).unwrap().plot, sector);
    pass_to(&mut game, B);
    let f = PlayerView::from_simulator(&game, B)
        .unwrap()
        .forecast_air_strike(raider, sector)
        .unwrap();
    assert_eq!(f.target, CombatTarget::Location(sector));
    assert_eq!(f.visible_defense.interceptor, Some(fighter));
    assert_eq!(f.combat.defender_damage, 0);
    issue(&mut game, strike(raider, sector, AttackMode::Bombard));
    let hp = game.state().units().get(raider).unwrap().hp;
    assert_eq!(
        game.state().board().is_improvement_pillaged(sector),
        hp >= 50
    );
    assert!(hp < 100 && game.state().units().get(raider).unwrap().xp > 0);
    assert_eq!(
        game.state().flight(fighter).unwrap().last_intercept,
        Some(310)
    );
    let defender = game.state().units().get(fighter).unwrap();
    assert!(defender.hp < 100 && defender.xp > 0);
    pass_to(&mut game, A);
    assert_eq!(
        view(&game)
            .forecast_air_strike(fighter, runway)
            .unwrap()
            .target,
        CombatTarget::Unit(raider)
    );
    issue(&mut game, strike(fighter, runway, AttackMode::Ranged));
    assert_eq!(view(&game).flight(fighter).unwrap().patrol, Some(sector));
    pass_to(&mut game, A);
    issue(&mut game, Command::Air(Order::Return { unit: fighter }));
    let u = view(&game).own_unit(fighter).unwrap();
    assert_eq!((u.plot, u.fortified_turns), (next, 0));
    assert_eq!(view(&game).flight(fighter).unwrap().patrol, None);
    assert_eq!(view(&game).carrier_capacity(ship), Some((1, 2)));
}

#[test]
fn rebuilder_has_its_own_slots_before_the_previous_owner_activates() {
    let (mut game, (base, builder, old, wing, rescue)) = duel(|w, _, qin| {
        let home = Base::Center(qin).plot(w.state()).unwrap();
        let site = strip_site(w.state(), home, 3, 6);
        let base = strip(w, B, site);
        let old = plane(w, B, UnitKind::Fighter, base);
        w.patrol(old, Some(home));
        w.set_improvement(site, ImprovementKind::NONE);
        let engineer = spawn_at(w, A, UnitKind::MilitaryEngineer, site);
        let staging = strip_site(w.state(), site, 3, 8);
        let rear = strip(w, A, staging);
        let wing = std::array::from_fn::<_, 3, _>(|_| plane(w, A, UnitKind::Bomber, rear));
        // Hostile aircraft occupy the departure site and preclude a
        // district evacuation. The old patrol needs a friendly carrier.
        let b = w.state().board();
        let port = b
            .geometry()
            .in_radius(site, 16)
            .find(|&(p, _)| b.is_navigable_water(p) && b.owner(p).is_none())
            .unwrap()
            .0;
        let rescue = Base::Carrier(spawn_at(w, B, UnitKind::AircraftCarrier, port));
        (base, engineer, old, wing, rescue)
    });
    issue(
        &mut game,
        Command::Unit(UnitOrder::ImproveTile {
            builder,
            improvement: ImprovementKind::Airstrip,
        }),
    );
    for unit in wing {
        assert!(view(&game).iter_rebase_targets(unit).any(|p| p == base));
        issue(&mut game, Command::Air(Order::Rebase { unit, base }));
    }
    assert_eq!(game.state().flight(old).unwrap().base, base);
    pass_to(&mut game, B);
    assert_eq!(game.state().flight(old).unwrap().base, rescue);
    for unit in wing {
        assert_eq!(game.state().flight(unit).unwrap().base, base);
    }
}

#[test]
fn patrol_entry_collects_a_village_once_and_keeps_the_reserved_slot() {
    let (mut game, (fighter, site, base)) = duel(|w, rome, _| {
        let base = Base::Center(rome);
        let site = strip_site(w.state(), base.plot(w.state()).unwrap(), 2, 4);
        w.place_village(site);
        (plane(w, A, UnitKind::Fighter, base), site, base)
    });
    let events = issue(
        &mut game,
        Command::Air(Order::Patrol {
            unit: fighter,
            plot: site,
        }),
    );
    assert_eq!(
        events
            .iter()
            .filter(
                |e| matches!(e,GameEvent::VillageClaimed{player,plot} if *player==A && *plot==site)
            )
            .count(),
        1
    );
    assert!(!game.state().board().has_goody(site));
    assert_eq!(game.state().flight(fighter).unwrap().base, base);
    pass_to(&mut game, A);
    let events = issue(&mut game, Command::Air(Order::Return { unit: fighter }));
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, GameEvent::VillageClaimed { .. }))
    );
}

#[test]
fn unpaired_bomber_can_deliver_to_revealed_fog_and_faces_the_hidden_patrol() {
    let (mut game, (bomber, patrol, target)) = duel(|w, _, qin| {
        let target = Base::Center(qin).plot(w.state()).unwrap();
        let from = strip_site(w.state(), target, 7, 10);
        let bomber = spawn_at(w, A, UnitKind::Bomber, from);
        w.edit_unit(bomber, |u| u.hp = 50);
        let patrol = plane(w, B, UnitKind::Fighter, Base::Center(qin));
        w.patrol(patrol, Some(target));
        w.edit_arsenal(A, |a| a.weapons = [1, 0]);
        w.update_player_sight(A, |p, _, _| {
            p.discovered.insert(target.index());
        });
        (bomber, patrol, target)
    });
    let launch = Strike {
        device: Device::Nuclear,
        launcher: Launcher::Unit(bomber),
        target,
    };
    assert!(view(&game).flight(bomber).is_none());
    assert!(!view(&game).is_visible(target));
    assert!(view(&game).forecast_launch(launch).is_none());
    assert!(view(&game).forecast_air_strike(bomber, target).is_none());
    let events = issue(&mut game, Command::Launch(launch));
    assert!(events.iter().any(|e| matches!(
        e,
        GameEvent::DeviceLaunched {
            intercepted: true,
            ..
        }
    )));
    assert!(!game.state().has_fallout());
    assert_eq!(view(&game).player().arsenal.weapons, [0, 0]);
    assert!(game.state().units().get(patrol).unwrap().hp < 100);
    assert_eq!(
        game.state().flight(patrol).unwrap().last_intercept,
        Some(310)
    );
}

#[test]
fn damaged_bomber_at_a_lone_patrol_resolves_both_defenses_without_direct_fire() {
    let r = stock_rules();
    let (mut game, (bomber, jet, target, hidden, battery)) = duel(|w, rome, _| {
        let (deck, target, hidden) = fleet::offshore(w.state(), rome);
        let carrier = spawn_at(w, A, UnitKind::AircraftCarrier, deck);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Carrier(carrier));
        w.edit_unit(bomber, |u| u.hp = 42);
        let battleship = r.units.iter().find(|d| d.key == "battleship").unwrap().kind;
        let battery = spawn_at(w, B, battleship, hidden);
        let site = strip_site(w.state(), target, 3, 8);
        let base = strip(w, B, site);
        let jet = plane(w, B, UnitKind::Fighter, base);
        w.patrol(jet, Some(target));
        (bomber, jet, target, hidden, battery)
    });
    let v = view(&game);
    assert!(!v.is_visible(hidden));
    let f = v.forecast_air_strike(bomber, target).unwrap();
    assert_eq!(f.target, CombatTarget::Location(target));
    assert_eq!(f.visible_defense.interceptor, Some(jet));
    assert_eq!(f.visible_defense.anti_air, None);
    assert!(f.from_anti_air > 0 && f.from_interceptor > 0 && f.to_interceptor > 0);
    assert!(!f.combat.pillaged);
    assert_eq!(
        v.legal_attacks(bomber)
            .iter()
            .find(|a| a.target_plot == target)
            .unwrap()
            .forecast,
        f.combat
    );
    let mut rng = game.state().rng().gameplay;
    for _ in 0..3 {
        rng.below(12);
    }
    let events = issue(&mut game, strike(bomber, target, AttackMode::Bombard));
    assert_eq!(game.state().rng().gameplay, rng);
    assert!(events.iter().any(|e| matches!(
        e,
        GameEvent::CombatResolved {
            attacker_killed: true,
            defender_damage: 0,
            ..
        }
    )));
    let units = game.state().units();
    assert_eq!(units.get(battery).unwrap().xp, 0);
    assert!(units.get(jet).unwrap().xp > 0);
    assert!(game.state().flight(bomber).is_none());
}

#[test]
fn destroying_the_screen_changes_the_next_bombers_target_and_forces_a_landing() {
    let (mut game, (first, second, screen, parked, target, qin)) = duel(|w, _, qin| {
        let center = Base::Center(qin).plot(w.state()).unwrap();
        let target = strip_site(w.state(), center, 3, 5);
        let base = strip(w, B, target);
        let parked = plane(w, B, UnitKind::Fighter, base);
        let screen = spawn_at(w, B, UnitKind::Infantry, target);
        w.edit_unit(screen, |u| u.hp = 1);
        let staging = strip_site(w.state(), target, 3, 4);
        let rear = strip(w, A, staging);
        let [first, second] = std::array::from_fn(|_| plane(w, A, UnitKind::Bomber, rear));
        (first, second, screen, parked, target, qin)
    });
    assert_eq!(
        view(&game)
            .forecast_air_strike(second, target)
            .unwrap()
            .target,
        CombatTarget::Unit(screen)
    );
    issue(&mut game, strike(first, target, AttackMode::Bombard));
    let f = view(&game).forecast_air_strike(second, target).unwrap();
    assert_eq!(f.target, CombatTarget::Location(target));
    assert!(f.combat.pillaged && f.visible_defense.interceptor.is_none());
    issue(&mut game, strike(second, target, AttackMode::Bombard));
    assert!(game.state().board().is_improvement_pillaged(target));
    assert_eq!(game.state().units().get(parked).unwrap().hp, 100);
    pass_to(&mut game, B);
    assert_eq!(game.state().flight(parked).unwrap().base, Base::Center(qin));
    assert!(!game.runtime().units_at(target).any(|id| id == parked));
}

#[test]
fn restored_strip_keeps_a_returning_patrol_in_its_original_slot() {
    let (mut game, (base, engineer, old, reserve)) = duel(|w, rome, _| {
        let home = Base::Center(rome).plot(w.state()).unwrap();
        let site = strip_site(w.state(), home, 3, 6);
        let base = strip(w, A, site);
        let old = plane(w, A, UnitKind::Fighter, base);
        w.patrol(old, Some(home));
        for _ in 0..2 {
            plane(w, A, UnitKind::Bomber, base);
        }
        w.set_improvement(site, ImprovementKind::NONE);
        let engineer = spawn_at(w, A, UnitKind::MilitaryEngineer, site);
        let reserve = plane(w, A, UnitKind::Bomber, Base::Center(rome));
        (base, engineer, old, reserve)
    });
    let order = Order::Return { unit: old };
    assert!(!view(&game).can_order_aircraft(order));
    issue(
        &mut game,
        Command::Unit(UnitOrder::ImproveTile {
            builder: engineer,
            improvement: ImprovementKind::Airstrip,
        }),
    );
    assert!(!view(&game).can_order_aircraft(Order::Rebase {
        unit: reserve,
        base
    }));
    assert!(view(&game).can_order_aircraft(order));
    pass_to(&mut game, A);
    issue(&mut game, Command::Air(order));
    assert_eq!(
        game.state().units().get(old).unwrap().plot,
        base.plot(game.state()).unwrap()
    );
}

#[path = "sustainment.rs"]
mod sustainment;

#[test]
fn ground_crews_cannot_retroactively_heal_a_patrol_but_apply_at_next_restoration() {
    let r = stock_rules();
    let (mut game, (fighter, sector)) = duel(|w, rome, _| {
        let (deck, sector, _) = fleet::offshore(w.state(), rome);
        let carrier = spawn_at(w, A, UnitKind::AircraftCarrier, deck);
        let fighter = plane(w, A, UnitKind::Fighter, Base::Carrier(carrier));
        promote(w, fighter, "interceptor");
        w.edit_unit(fighter, |u| {
            u.hp = 10;
            u.level = 2;
            u.xp = u.xp_for_next_level();
        });
        (fighter, sector)
    });
    issue(
        &mut game,
        Command::Air(Order::Patrol {
            unit: fighter,
            plot: sector,
        }),
    );
    assert_eq!(view(&game).unit_recovery(fighter), Some(0));
    pass_to(&mut game, A);
    let promotion = r
        .promotions
        .iter()
        .find(|p| p.key == "ground_crews")
        .unwrap()
        .kind;
    issue(
        &mut game,
        Command::Unit(UnitOrder::PromoteUnit {
            unit: fighter,
            promotion,
        }),
    );
    assert_eq!(view(&game).own_unit(fighter).unwrap().hp, 60);
    assert_eq!(view(&game).unit_recovery(fighter), Some(0));
    pass_to(&mut game, A);
    assert_eq!(view(&game).own_unit(fighter).unwrap().hp, 60);
    assert_eq!(view(&game).unit_recovery(fighter), Some(10));
    pass_to(&mut game, A);
    assert_eq!(view(&game).own_unit(fighter).unwrap().hp, 70);
}

#[test]
fn trained_patrol_keeps_pending_veteran_promotion_after_replacement() {
    use c6_rules::training::Training;
    let r = stock_rules();
    let (mut sim, (old, home, plot)) = duel(|w, rome, _| {
        let home = Base::Center(rome);
        let plot = home.plot(w.state()).unwrap();
        let old = plane(
            w,
            A,
            r.units.iter().find(|d| d.key == "biplane").unwrap().kind,
            home,
        );
        w.patrol(old, Some(plot));
        for key in ["dogfighting", "interceptor", "ground_crews"] {
            promote(w, old, key);
        }
        w.edit_unit(old, |u| {
            u.level = 3;
            u.xp = 150;
            u.hp = 37;
        });
        w.edit_unit_grants(old, |g| {
            g.training.insert(Training::Hangar);
            g.training.insert(Training::Airport);
        });
        (old, home, plot)
    });
    issue(
        &mut sim,
        Command::Unit(UnitOrder::UpgradeUnit { unit: old }),
    );
    let v = view(&sim);
    let (unit, u) = v
        .owned_units()
        .find(|(_, u)| u.kind == UnitKind::Fighter)
        .unwrap();
    assert_eq!((u.xp, u.level, u.hp), (150, 3, 37));
    assert!(u.can_promote() && v.legal_promotions(unit).is_empty());
    let grants = sim.state().unit_grants(unit);
    assert_eq!(
        (grants.training.xp_bonus(), grants.experience_percent),
        (75, 1)
    );
    assert_eq!(v.flight(unit).unwrap().base, home);
    assert_eq!(v.flight(unit).unwrap().patrol, Some(plot));
    pass_to(&mut sim, A);
    let promotion = r
        .promotions
        .iter()
        .find(|d| d.key == "drop_tanks")
        .unwrap()
        .kind;
    let v = view(&sim);
    assert!(v.legal_promotions(unit).contains(&promotion));
    assert_eq!(v.attack_range(unit, AttackMode::Ranged), Some(5));
    let hp = v.own_unit(unit).unwrap().hp;
    issue(
        &mut sim,
        Command::Unit(UnitOrder::PromoteUnit { unit, promotion }),
    );
    let v = view(&sim);
    let u = v.own_unit(unit).unwrap();
    assert_eq!((u.level, u.xp, u.hp), (4, 150, (hp + 50).min(100)));
    assert_eq!(v.attack_range(unit, AttackMode::Ranged), Some(7));
    assert!(u.eligible_to_heal && u.movement.is_zero());
}

#[test]
fn promoted_bomber_can_pillage_below_half_health_and_still_heal() {
    let (mut sim, (unit, target)) = duel(|w, rome, _| {
        let home = Base::Center(rome);
        let unit = plane(w, A, UnitKind::Bomber, home);
        let target = strip_site(w.state(), home.plot(w.state()).unwrap(), 2, 3);
        strip(w, B, target);
        for key in [
            "box_formation",
            "torpedo_bomber",
            "tactical_maintenance",
            "superfortress",
        ] {
            promote(w, unit, key);
        }
        w.edit_unit(unit, |u| {
            u.hp = 30;
            u.level = 4;
            u.xp = 150;
        });
        (unit, target)
    });
    let v = view(&sim);
    assert!(v.forecast_air_strike(unit, target).unwrap().combat.pillaged);
    assert_eq!(
        v.attack_experience(unit, AttackMode::Bombard, target),
        Some(0)
    );
    issue(&mut sim, strike(unit, target, AttackMode::Bombard));
    assert!(sim.state().board().is_improvement_pillaged(target));
    assert_eq!(view(&sim).unit_recovery(unit), Some(20));
    assert_eq!(view(&sim).own_unit(unit).unwrap().xp, 150);
}

#[test]
fn spent_bomber_can_hold_a_plot_attack_or_replace_it_before_activation() {
    let (mut game, (bomber, target)) = duel(|w, _, qin| {
        let target = Base::Center(qin).plot(w.state()).unwrap();
        let from = strip_site(w.state(), target, 4, 6);
        let base = strip(w, A, from);
        let bomber = plane(w, A, UnitKind::Bomber, base);
        w.edit_unit(bomber, |u| u.movement = MovementPoints::ZERO);
        let scout = w
            .state()
            .board()
            .geometry()
            .neighborhood(target, 1)
            .find(|&p| p != target && w.state().board().is_passable_land(p))
            .unwrap();
        spawn_at(w, A, UnitKind::Scout, scout);
        (bomber, target)
    });
    assert!(view(&game).can_queue_air_attack(bomber, target));
    let report = issue(
        &mut game,
        Command::Combat(CombatOrder::AirAttack {
            attacker: bomber,
            plot: target,
        }),
    );
    assert!(
        !report
            .iter()
            .any(|e| matches!(e, GameEvent::CombatResolved { .. }))
    );
    assert!(view(&game).can_cancel(bomber) && view(&game).can_wake(bomber));
    let mut cancelled = checkpoint(&game);
    issue(
        &mut cancelled,
        Command::Movement(MovementOrder::Wake { unit: bomber }),
    );
    pass_to(&mut cancelled, A);
    assert_eq!(
        view(&cancelled).own_unit(bomber).unwrap().attacks_remaining,
        1
    );
    pass_to(&mut game, A);
    let u = view(&game).own_unit(bomber).unwrap();
    assert_eq!(u.attacks_remaining, 0);
    assert!(!u.has_pending_operation());
}

#[test]
fn held_strike_drops_if_another_launcher_has_spent_the_only_device() {
    let (mut game, (unit, second, target)) = duel(|w, _, qin| {
        let target = Base::Center(qin).plot(w.state()).unwrap();
        let from = strip_site(w.state(), target, 4, 6);
        let base = strip(w, A, from);
        let unit = plane(w, A, UnitKind::Bomber, base);
        let second = plane(w, A, UnitKind::Bomber, base);
        w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
        nuclear::arm(w, target);
        w.edit_arsenal(A, |a| a.weapons = [1, 0]);
        (unit, second, target)
    });
    let launch = |id| {
        Command::Launch(Strike {
            device: Device::Nuclear,
            launcher: Launcher::Unit(id),
            target,
        })
    };
    issue(&mut game, launch(unit));
    assert!(view(&game).can_cancel(unit));
    issue(&mut game, launch(second));
    assert_eq!(view(&game).player().arsenal.weapons, [0, 0]);
    pass_to(&mut game, A);
    assert!(!view(&game).can_cancel(unit));
    assert!(view(&game).ready_to_move(unit));
    assert_eq!(view(&game).player().arsenal.city_hits, 1);
}
