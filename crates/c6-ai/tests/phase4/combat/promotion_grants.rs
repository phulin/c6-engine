use super::*;
use c6_core::NaturalWonderKind;
use c6_core::UnitKind;
use c6_sim::espionage::Order;
use c6_sim::state::{
    diplomacy::{Deal, Terms},
    espionage::{Assignment, Mission, Spy, Station},
};

#[test]
fn only_the_revealing_recon_unit_gets_wonder_xp_once_even_with_shared_sight() {
    let wonder = NaturalWonderKind::new(0);
    for (kind, initial, expected) in [
        (UnitKind::Scout, 0, 12),
        (UnitKind::Scout, 14, 15),
        (UnitKind::Scout, 15, 15),
        (UnitKind::Warrior, 0, 0),
    ] {
        let (mut sim, (unit, other)) = scenario(&[PlayerKind::Major; 2], |w| {
            found(w, A, 2);
            found(w, B, 20);
            w.set_met(A, B);
            w.add_deal(Deal {
                from: A,
                to: B,
                active: true,
                expires: 20,
                terms: Terms {
                    alliance: Some(c6_rules::Alliance::Military),
                    ..Default::default()
                },
            });
            w.set_alliance_points(A, B, 320);
            w.set_natural_wonder(plot(9), wonder);
            w.set_natural_wonder(plot(10), wonder);
            let unit = spawn(w, A, kind, 6);
            w.set_unit_xp(unit, initial);
            w.set_unit_experience_percent(unit, 25);
            (unit, spawn(w, B, UnitKind::Scout, 16))
        });
        let step = |x| Command::Movement(MovementOrder::MoveUnit { unit, to: plot(x) });
        assert_eq!(sim.state().units().get(unit).unwrap().xp, initial);
        sim.execute(A, step(7)).unwrap();
        for p in [A, B] {
            assert!(
                sim.state()
                    .players()
                    .get(p)
                    .unwrap()
                    .visible
                    .contains(plot(9).index())
            );
        }
        assert_eq!(sim.state().units().get(unit).unwrap().xp, expected);
        assert_eq!(sim.state().units().get(other).unwrap().xp, 0);
        let state: GameState =
            serde_json::from_slice(&serde_json::to_vec(sim.state()).unwrap()).unwrap();
        let mut loaded = Simulator::from_snapshot(state);
        loaded.execute(A, step(8)).unwrap();
        assert_eq!(loaded.state().units().get(unit).unwrap().xp, expected);
    }
}

#[test]
fn full_sight_discovery_has_one_source_and_promotion_sight_precedes_xp_unlock() {
    let r = stock_rules();
    let wonder = NaturalWonderKind::new(0);
    let (sim, (first, later)) = scenario(&[PlayerKind::Major; 2], |w| {
        w.set_natural_wonder(plot(8), wonder);
        (
            spawn(w, A, UnitKind::Scout, 6),
            spawn(w, A, UnitKind::Scout, 10),
        )
    });
    assert_eq!(sim.state().units().get(first).unwrap().xp, 10);
    assert_eq!(sim.state().units().get(later).unwrap().xp, 0);
    let spyglass = r.promotions.iter().find(|p| p.key == "spyglass").unwrap();
    let (mut sim, unit) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        w.set_natural_wonder(plot(9), wonder);
        let unit = spawn(w, A, UnitKind::Scout, 6);
        {
            w.set_unit_xp(unit, 15);
            w.grant_unit_promotion(unit, spyglass.parents[0].index());
        };
        unit
    });
    sim.execute(
        A,
        Command::Unit(UnitOrder::PromoteUnit {
            unit,
            promotion: spyglass.kind,
        }),
    )
    .unwrap();
    let u = sim.state().units().get(unit).unwrap();
    assert_eq!(u.xp, 15);
    assert!(
        sim.state()
            .players()
            .get(A)
            .unwrap()
            .visible
            .contains(plot(9).index())
    );
    assert!(u.movement.is_zero());
}

#[test]
fn upgraded_multiplier_integer_part_is_reapplied_as_a_percent_before_combat_rounding() {
    let (mut sim, warrior) = scenario(&[PlayerKind::Major; 2], |w| {
        found(w, A, 2);
        found(w, B, 20);
        w.set_war(A, B, true);
        {
            w.grant_tech(A, c6_core::TechKind::IronWorking);
        };
        {
            w.set_resource_stock(
                A,
                c6_core::ResourceKind::new((c6_core::ResourceKind::Iron.index()) as u16),
                40,
            );
            w.set_gold(A, 100_000);
        };
        spawn(w, B, UnitKind::Warrior, 4);
        spawn(w, A, UnitKind::Warrior, 3)
    });
    sim.execute(A, Command::Unit(UnitOrder::UpgradeUnit { unit: warrior }))
        .unwrap();
    let mut state = sim.snapshot();
    let unit = state.players().get(A).unwrap().units[0];
    assert_eq!(state.unit_grants(unit).experience_percent, 1);
    {
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_movement(unit, MovementPoints::from_whole(2));
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_attacks_remaining(unit, 1);
        state
            .world_mut(&mut c6_sim::SimRuntime::setup())
            .set_unit_acted(unit, false);
    };
    let mut sim = Simulator::from_snapshot(state);
    sim.execute(
        A,
        Command::Combat(CombatOrder::Attack {
            attacker: unit,
            mode: AttackMode::Melee,
            plot: plot(4),
        }),
    )
    .unwrap();
    assert_eq!(sim.state().units().get(unit).unwrap().xp, 5);
}

#[test]
fn terracotta_uses_on_map_spy_roster_and_preserves_pending_choices_during_travel() {
    let r = stock_rules();
    let promo = r
        .promotions
        .iter()
        .find(|p| p.unit_class == c6_rules::UnitClass::Spy)
        .unwrap()
        .kind;
    let (mut sim, ()) = scenario(&[PlayerKind::Major; 2], |w| {
        let home = found(w, A, 2);
        let target = found(w, B, 20);
        w.set_met(A, B);
        let mut pending = Spy::default();
        pending.choices.insert(promo.index());
        let mut travelling = Spy {
            rank: 1,
            station: Some(Station {
                city: target,
                owner: B,
                assignment: Some(Assignment {
                    mission: Mission::Travel,
                    completes: 5,
                    siphon: 0,
                }),
            }),
            ..Default::default()
        };
        travelling.promotions.insert(promo.index());
        w.recruit_spy(
            A,
            Spy {
                rank: 3,
                ..Default::default()
            },
        );
        w.recruit_spy(A, pending);
        w.recruit_spy(A, travelling);
        w.recruit_spy(
            A,
            Spy {
                captured_by: Some(B),
                ..Default::default()
            },
        );
        let kind = r
            .wonders
            .iter()
            .find(|d| d.key == "terracotta_army")
            .unwrap()
            .kind;
        let mut expected = w.state().rng().gameplay;
        // The wonder claims two tiles from the empty second ring before
        // the spy promotion shuffle. Both draws use the gameplay stream.
        expected.draw_index(12);
        expected.draw_index(11);
        for n in (1..=r
            .promotions
            .iter()
            .filter(|p| p.unit_class == c6_rules::UnitClass::Spy)
            .count())
            .rev()
        {
            expected.draw_index(n);
        }
        economy::complete_item(
            w,
            home,
            c6_sim::state::ProductionItem::Wonder {
                kind,
                plot: plot(3),
            },
        );
        assert_eq!(w.state().cities().get(home).unwrap().plots_acquired, 8);
        assert_eq!(w.state().rng().gameplay, expected);
    });
    let view = PlayerView::from_simulator(&sim, A).unwrap();
    let offered: Vec<_> = sim
        .rules()
        .promotions
        .iter()
        .map(|p| p.kind)
        .filter(|&promotion| {
            view.can_order_spy(c6_sim::espionage::Order::Promote { spy: 0, promotion })
        })
        .collect();
    assert_eq!(offered.len(), 3);
    assert_eq!(
        sim.rules()
            .promotions
            .iter()
            .map(|p| p.kind)
            .filter(|&promotion| view
                .can_order_spy(c6_sim::espionage::Order::Promote { spy: 1, promotion }))
            .collect::<Vec<_>>(),
        [promo]
    );
    for index in [2, 3] {
        assert_eq!(
            view.player().espionage.spies[index]
                .unwrap()
                .choices
                .count(),
            0
        );
    }
    let promotion = *offered.iter().find(|&&p| p != promo).unwrap();
    sim.execute(A, Command::Espionage(Order::Promote { spy: 0, promotion }))
        .unwrap();
    let sim = super::super::espionage::advance(sim.snapshot(), 5);
    let p = sim.state().players().get(A).unwrap();
    assert_eq!(p.espionage.spies[0].unwrap().rank, 4);
    assert!(p.promotion_history.contains(&(promo, 1)));
    assert!(p.promotion_history.contains(&(promotion, 1)));
    assert!(
        p.espionage.spies[1]
            .unwrap()
            .choices
            .contains(promo.index())
    );
}
