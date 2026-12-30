use super::*;
use crate::state::StandingOrder;
use crate::{Command, CommandError, MovementOrder, Obligation};
use c6_core::UnitKind;
use c6_rules::Difficulty;

fn resume(s: &GameState) -> Simulator {
    Simulator::from_snapshot(serde_json::from_slice(&serde_json::to_vec(s).unwrap()).unwrap())
        .with_runtime_verification(true)
}

#[test]
fn forcing_an_idle_city_only_removes_human_unassigned_overflow() {
    let base = duel();
    for (human, assigned) in [(true, false), (true, true), (false, false)] {
        let mut state = base.clone();
        let city = capital(&state, ROME);
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if human {
            w.player_mut(ROME)
                .unwrap()
                .set_human_difficulty(Some(Difficulty::Prince));
        }
        w.edit_city(city, |c| {
            c.production_overflow = 707;
            c.overflow_fraction = 13;
            if assigned {
                c.queue.push(ProductionOrder {
                    item: ProductionItem::Unit(UnitKind::Warrior),
                    cost: 4000,
                    progress: 25,
                    fraction: 1,
                });
            }
        });
        let mut sim = resume(&state);
        assert!(matches!(
            sim.execute(ROME, Command::EndTurn),
            Err(CommandError::PendingObligation(Obligation::ChooseTech))
        ));
        let mut saved = resume(sim.state());
        for _ in 0..2 {
            let actor = sim.state().active_player();
            assert_eq!(
                sim.execute(actor, Command::ForceEndTurn).unwrap().events,
                saved.execute(actor, Command::ForceEndTurn).unwrap().events
            );
            assert_eq!(sim.state(), saved.state());
        }
        let c = sim.state().cities().get(city).unwrap();
        assert_eq!(
            (c.production_overflow, c.overflow_fraction),
            if human && !assigned {
                (0, 0)
            } else {
                (707, 13)
            }
        );
        if assigned {
            assert_eq!(c.queue[0].progress, 25);
        }
    }
}

#[test]
fn completed_warrior_interrupts_a_held_human_fortification_only() {
    let base = duel();
    for human in [true, false] {
        let mut state = base.clone();
        let city = capital(&state, ROME);
        let center = state.cities().get(city).unwrap().plot;
        let mut context = crate::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        if human {
            w.player_mut(ROME)
                .unwrap()
                .set_human_difficulty(Some(Difficulty::Prince));
        }
        let unit = spawn_unit(&mut w, ROME, UnitKind::Warrior, center, None);
        w.edit_unit(unit, |u| u.movement = c6_core::MovementPoints::ZERO);
        economy::queue::place_order(
            &mut w,
            city,
            ProductionOrder {
                item: ProductionItem::Unit(UnitKind::Warrior),
                cost: 4000,
                progress: 3999,
                fraction: 0,
            },
            false,
        );
        let mut sim = resume(&state);
        sim.execute(ROME, Command::Movement(MovementOrder::FortifyUnit { unit }))
            .unwrap();
        assert_eq!(
            sim.state().units().get(unit).unwrap().standing_order,
            StandingOrder::HeldFortify
        );
        let mut saved = resume(sim.state());
        let turn = sim.state().turn();
        while sim.state().turn() == turn {
            let actor = sim.state().active_player();
            assert_eq!(
                sim.execute(actor, Command::ForceEndTurn).unwrap().events,
                saved.execute(actor, Command::ForceEndTurn).unwrap().events
            );
        }
        assert_eq!(sim.state(), saved.state());
        assert_eq!(sim.state().active_player(), ROME);
        assert_eq!(
            sim.state()
                .units()
                .iter()
                .filter(|(_, u)| u.plot == center && u.kind == UnitKind::Warrior)
                .count(),
            2
        );
        let u = sim.state().units().get(unit).unwrap();
        assert_eq!(
            u.standing_order,
            if human {
                StandingOrder::None
            } else {
                StandingOrder::Fortify
            }
        );
        assert_eq!(
            sim.validate(ROME, &Command::Movement(MovementOrder::SkipUnit { unit }))
                .is_ok(),
            !human
        );
    }
}

#[test]
fn free_grants_use_occupied_center_without_opening_a_purchase_slot() {
    let r = stock_rules();
    let mut state = duel();
    let city = capital(&state, ROME);
    let center = state.cities().get(city).unwrap().plot;
    let mut context = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut context);
    w.player_mut(ROME)
        .unwrap()
        .set_human_difficulty(Some(Difficulty::Prince));
    let item = ProductionItem::Unit(UnitKind::Builder);
    for _ in 0..2 {
        assert!(economy::construction::grant_in_city(
            &mut w,
            city,
            UnitKind::Builder
        ));
    }
    let builders: Vec<_> = w
        .state()
        .units()
        .iter()
        .filter_map(|(id, u)| (u.kind == UnitKind::Builder && u.plot == center).then_some(id))
        .collect();
    assert_eq!(builders.len(), 2);
    let mut sim = resume(&state);
    for (n, unit) in builders.into_iter().enumerate() {
        assert!(economy::gold_purchase_cost_hundredths(r, sim.state(), city, item).is_none());
        assert!(economy::can_produce(r, sim.state(), city, item).is_ok());
        assert_eq!(
            sim.validate(ROME, &Command::Movement(MovementOrder::Sleep { unit }))
                .is_ok(),
            n == 1
        );
        sim.execute(ROME, Command::Unit(crate::UnitOrder::Delete { unit }))
            .unwrap();
    }
    assert!(economy::gold_purchase_cost_hundredths(r, sim.state(), city, item).is_some());
}
