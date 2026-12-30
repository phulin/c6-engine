use super::*;
use c6_core::{ResourceKind, TechKind, UnitKind};
use c6_sim::UnitOrder;
use c6_sim::state::{
    air::Base,
    diplomacy::{Deal, Terms},
    game::Waypoint,
};

fn upgrade(sim: &mut Simulator, unit: UnitId) -> UnitId {
    let old = sim.state().players().get(A).unwrap().units.clone();
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit }))
        .unwrap();
    let new = sim
        .state()
        .players()
        .get(A)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|id| !old.contains(id))
        .unwrap();
    assert!(sim.state().units().get(unit).is_none());
    assert_ne!(unit, new);
    assert!(sim.state().units().get(new).unwrap().movement.is_zero());
    new
}

#[test]
fn replacement_detaches_and_preserves_experience_in_allied_and_suzerain_territory() {
    let r = stock_rules();
    for host in [B, C] {
        let (mut sim, (old, builder)) = scenario(
            &[PlayerKind::Major, PlayerKind::Major, PlayerKind::CityState],
            |w| {
                found(w, A, 2);
                found(w, B, 10);
                found(w, C, 19);
                let x = if host == B { 9 } else { 18 };
                let old = spawn(w, A, UnitKind::Warrior, x);
                let builder = spawn(w, A, UnitKind::Builder, x);
                w.link_escort(old, builder);
                w.edit_unit(old, |u| {
                    u.hp = 74;
                    u.xp = 21;
                    u.level = 1;
                    u.promotions.insert(
                        r.promotions
                            .iter()
                            .find(|d| d.unit_class == r.unit(UnitKind::Warrior).class)
                            .unwrap()
                            .kind
                            .index(),
                    );
                    u.has_moved = true;
                    u.acted_this_turn = true;
                    u.eligible_to_heal = false;
                    u.movement = MovementPoints::ONE;
                    u.standing_order = StandingOrder::MoveTo {
                        destination: plot(5),
                        allow_attack: false,
                    };
                });
                w.set_waypoints(
                    old,
                    vec![Waypoint {
                        unseen: false,
                        plot: plot(5),
                        turn: 2,
                        tunnel: false,
                    }],
                );
                w.edit_player(A, |p| {
                    p.set_gold(50000);
                });
                w.edit_player_facts(A, |p| {
                    p.techs.insert(TechKind::IronWorking.index());
                });
                w.edit_player(A, |p| {
                    p.strategic_stock[ResourceKind::Iron.index()] = 20;
                });
                w.set_met(A, host);
                assert!(economy::actions::prepare_upgrade(r, w.state(), A, old).is_err());
                if host == B {
                    w.add_deal(Deal {
                        from: A,
                        to: B,
                        terms: Terms {
                            alliance: Some(c6_rules::Alliance::Military),
                            ..Default::default()
                        },
                        active: true,
                        expires: 31,
                    });
                } else {
                    w.add_envoys(A, C, 3);
                }
                (old, builder)
            },
        );
        let promotions = sim.state().units().get(old).unwrap().promotions;
        assert!(
            PlayerView::from_simulator(&sim, A)
                .unwrap()
                .upgrade_quote(old)
                .is_some()
        );
        let new = upgrade(&mut sim, old);
        let mut restored: GameState =
            bincode::deserialize(&bincode::serialize(sim.state()).unwrap()).unwrap();
        let u = restored.units().get(new).unwrap();
        assert_eq!(
            (u.kind, u.hp, u.xp, u.level, u.promotions),
            (UnitKind::Swordsman, 74, 21, 1, promotions)
        );
        assert_eq!(u.standing_order, StandingOrder::None);
        assert!(u.escort.is_none() && restored.units().get(builder).unwrap().escort.is_none());
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = restored.world_mut(&mut context);
        assert!(w.take_waypoints(old).is_empty() && w.take_waypoints(new).is_empty());
    }
}

#[test]
fn upgraded_aircraft_preserves_base_pairing_and_intercept_activity() {
    let r = stock_rules();
    let (mut sim, (home, old)) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 3);
        found(w, B, 18);
        let biplane = r.units.iter().find(|u| u.key == "biplane").unwrap();
        let plane = spawn(w, A, biplane.kind, 3);
        w.base_aircraft(plane, Base::Center(home));
        // Upgrade tests the deployed plot for friendly territory.
        w.patrol(plane, Some(plot(4)));
        let next = r.unit(UnitKind::Fighter);
        w.edit_player(A, |p| {
            p.set_gold(100000);
        });
        w.edit_player_facts(A, |p| {
            p.techs.insert(next.prereq_tech.unwrap().index());
        });
        w.edit_player(A, |p| {
            p.strategic_stock[next.prereq_resource.unwrap().index()] = 5;
        });
        (home, plane)
    });
    let new = upgrade(&mut sim, old);
    assert!(sim.state().flight(old).is_none());
    let flight = sim.state().flight(new).unwrap();
    assert_eq!(
        (flight.base, flight.patrol),
        (Base::Center(home), Some(plot(4)))
    );
    assert_eq!(sim.state().units().get(new).unwrap().plot, plot(4));
    assert_eq!(
        sim.state().units().get(new).unwrap().kind,
        UnitKind::Fighter
    );
}

#[test]
fn upgrade_copies_the_activity_but_never_the_operation_or_its_remaining_queue() {
    for (order, turns, expected) in [
        (StandingOrder::AlertSentry, 2, StandingOrder::Sentry),
        (StandingOrder::Fortify, 2, StandingOrder::Sentry),
        (StandingOrder::Fortify, 1, StandingOrder::None),
        (StandingOrder::Alert, 1, StandingOrder::None),
        (StandingOrder::Sleep, 0, StandingOrder::Sleep),
    ] {
        let (mut game, old) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 3);
            found(w, B, 17);
            w.edit_player(A, |player| {
                player.set_gold(50000);
            });
            w.edit_player_facts(A, |player| {
                player.techs.insert(TechKind::IronWorking.index());
            });
            w.edit_player(A, |player| {
                player.strategic_stock[ResourceKind::Iron.index()] = 20;
            });
            let unit = spawn(w, A, UnitKind::Warrior, 3);
            w.edit_unit(unit, |u| {
                u.standing_order = order;
                u.fortified_turns = turns;
            });
            unit
        });
        let bytes = bincode::serialize(game.state()).unwrap();
        let mut replay = Simulator::from_snapshot(bincode::deserialize(&bytes).unwrap());
        let new = upgrade(&mut game, old);
        assert_eq!(upgrade(&mut replay, old), new);
        assert_eq!(game.state(), replay.state());
        let v = PlayerView::from_simulator(&game, A).unwrap();
        let u = v.own_unit(new).unwrap();
        assert_eq!((u.standing_order, u.fortified_turns), (expected, 0));
        assert!(!v.can_cancel(new));
        assert_eq!(
            c6_sim::movement::orders::can_wake(game.state(), A, new),
            expected != StandingOrder::None
        );
    }
}
