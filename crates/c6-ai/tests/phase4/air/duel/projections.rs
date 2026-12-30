//! Both player perspectives at a saved late Duel position.
use super::*;
use c6_core::UnitKind;

#[test]
fn sinking_a_linked_carrier_costs_both_the_deck_plane_and_its_interceptor() {
    let (mut sim, (bomber, target, ship, cargo, ace, escort)) = duel(|w, rome, _| {
        let (start, target, sector) = fleet::offshore(w.state(), rome);
        let deck = spawn_at(w, A, UnitKind::AircraftCarrier, start);
        let bomber = plane(w, A, UnitKind::Bomber, Base::Carrier(deck));
        let ship = spawn_at(w, B, UnitKind::AircraftCarrier, target);
        w.edit_unit(ship, |u| u.hp = 1);
        let escort = spawn_at(w, B, UnitKind::Builder, target);
        w.edit_unit(escort, |u| u.embarked = true);
        w.link_escort(ship, escort);
        let cargo = plane(w, B, UnitKind::Bomber, Base::Carrier(ship));
        let ace = plane(w, B, UnitKind::Fighter, Base::Carrier(ship));
        w.patrol(ace, Some(sector));
        // Supply the defending observer with sight of the attacking deck.
        let scout = w
            .state()
            .board()
            .geometry()
            .neighborhood(start, 1)
            .find(|&p| p != start && w.state().board().is_navigable_water(p))
            .unwrap();
        spawn_at(w, B, UnitKind::AircraftCarrier, scout);
        (bomber, target, ship, cargo, ace, escort)
    });
    let mut replay = checkpoint(&sim);
    let v = view(&sim);
    let attack = c6_sim::combat::air::forecast(sim.world(), v.actor(), bomber, target).unwrap();
    assert_eq!(attack.target, CombatTarget::Unit(ship));
    assert_eq!(attack.visible_defense.interceptor, None);
    assert_eq!(
        v.projected_attack(bomber, AttackMode::Bombard, target)
            .unwrap()
            .forecast,
        attack.combat
    );
    let b = PlayerView::from_simulator(&sim, B).unwrap();
    let f = b.forecast_air_defense_at(ship, bomber, target).unwrap();
    assert_eq!(f.strike.combat, attack.combat);
    assert_eq!(f.strike.visible_defense.interceptor, Some(ace));
    assert_eq!(
        b.own_unit(ship)
            .and_then(|u| b.forecast_return_at(ship, bomber, u.plot)),
        Some(attack.combat)
    );
    assert_eq!(f.lost_flights, [cargo, ace]);
    assert_eq!(f.defender_xp, 0);
    assert_eq!(f.interceptor_xp, Some(0));
    assert!(
        b.own_unit(escort)
            .and_then(|u| b.forecast_return_at(escort, bomber, u.plot))
            .is_none()
    );
    assert!(
        b.own_unit(cargo)
            .and_then(|u| b.forecast_return_at(cargo, bomber, u.plot))
            .is_none()
    );
    assert!(sim.state() == replay.state());
    for game in [&mut sim, &mut replay] {
        game.execute(A, strike(bomber, target, AttackMode::Bombard))
            .unwrap();
        for id in [ship, cargo, ace] {
            assert!(game.state().units().get(id).is_none());
            assert!(game.state().flight(id).is_none());
        }
        assert!(game.state().units().get(escort).unwrap().escort.is_none());
    }
    assert!(sim.state() == replay.state());
}

#[test]
fn redeploy_then_evaluate_enemy_patrol_and_resting_flight_without_spending_an_action() {
    let (mut sim, (ace, target, battery, defender, base)) = duel(|w, rome, _| {
        let home = Base::Center(rome);
        let start = home.plot(w.state()).unwrap();
        let target = strip_site(w.state(), start, 2, 3);
        let base = strip(w, B, target);
        let defender = plane(w, B, UnitKind::Fighter, base);
        w.patrol(defender, Some(target));
        let battery = spawn_at(w, B, UnitKind::AntiairGun, target);
        let ace = plane(w, A, UnitKind::Fighter, home);
        (ace, target, battery, defender, home)
    });
    let pos = base.plot(sim.state()).unwrap();
    let deploy = Order::Patrol {
        unit: ace,
        plot: pos,
    };
    let plan =
        c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), view(&sim).actor(), deploy)
            .unwrap();
    assert_eq!((plan.plot, plan.base, plan.patrol), (pos, base, true));
    assert!(c6_sim::combat::air::forecast_order(sim.rules(), sim.state(), B, deploy).is_none());
    let mut replay = checkpoint(&sim);
    for game in [&mut sim, &mut replay] {
        game.execute(A, Command::Air(deploy)).unwrap();
        let v = view(game);
        assert!(c6_sim::combat::air::forecast(game.world(), v.actor(), ace, target).is_none());
        assert!(
            c6_sim::combat::air::forecast_order(
                game.rules(),
                game.state(),
                v.actor(),
                Order::Return { unit: ace }
            )
            .is_none()
        );
        let f = v.projected_attack(ace, AttackMode::Ranged, target).unwrap();
        assert_eq!(f.target, CombatTarget::Unit(defender));
        let b = PlayerView::from_simulator(game, B).unwrap();
        let reply = b.forecast_air_defense_at(defender, ace, target).unwrap();
        assert_eq!(reply.strike.visible_defense.anti_air, Some(battery));
        assert_eq!(reply.strike.visible_defense.interceptor, None);
        assert!(reply.strike.from_anti_air > 0);
        assert!(reply.strike.combat.attacker_damage > reply.strike.from_anti_air);
        assert_eq!(f.forecast, reply.strike.combat);
        assert!(reply.defender_xp > 0);
    }
    assert!(sim.state() == replay.state());
}
