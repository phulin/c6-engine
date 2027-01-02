//! XP2 melee advance charges a formation edge. A stalled attack against a
//! unit charges only the attacker. Defensible districts charge the group.
use super::{AttackPlan, CombatTarget};
use crate::WorldMut;
use crate::movement;
use c6_core::MovementPoints;
use c6_rules::{AttackMode, Domain};

pub(super) fn resolve(w: &mut WorldMut<'_>, order: AttackPlan, victory: bool, combat_prize: bool) {
    let r = w.rules();
    let AttackPlan {
        attacker,
        target_plot: to,
        target,
        mode,
        ..
    } = order;
    if mode != AttackMode::Melee {
        return;
    }
    let Some(u) = w.state().units().get(attacker) else {
        return;
    };
    let owner = u.owner;
    let (cost, legal) = movement::combat_edge(w.state(), attacker, to);
    let group = w.state().escort_group(attacker);
    let defending = w
        .state()
        .units_at(to)
        .filter_map(|id| w.state().units().get(id))
        .any(|v| {
            let d = r.unit(v.kind);
            v.plot == to
                && w.state().is_at_war(owner, v.owner)
                && d.domain != Domain::Air
                && d.on_primary_layer()
                && (if matches!(target, CombatTarget::Unit(_)) {
                    d.is_combat()
                } else {
                    // District capture already removes its owner's garrison.
                    // A remaining visible enemy, even a foreign support
                    // unit, prevents the victorious formation entering.
                    crate::visibility::sees_unit(
                        w.state(),
                        w.state().players().get(owner).unwrap(),
                        v,
                    )
                })
        });
    let advance = victory
        && (legal || combat_prize)
        && !defending
        && super::district::target(w.state(), owner, to).is_none();
    for id in group.members() {
        if id == attacker || advance || !matches!(target, CombatTarget::Unit(_)) {
            charge(w, id, cost);
        }
    }
    if advance && matches!(target, CombatTarget::Unit(_)) {
        movement::capture::clear(w, attacker, to);
    }
    // A combat prize occupies the hex after the other occupants
    // have been resolved. The attempt still charges the approach.
    if advance && !combat_prize {
        let u = w.state().units().get(attacker).unwrap();
        let zoc = movement::is_in_enemy_zoc(w.state(), attacker, to, false);
        let plan = movement::StepPlan {
            unit: attacker,
            from: u.plot,
            to,
            cost,
            parked: false,
            next_embarked: false,
            triggers_zoc: zoc,
        };
        movement::finish_advance(w, plan);
        crate::world::barbarians::enter_camp(w, to, attacker);
        movement::villages::enter(w, to, attacker);
    }
}

/// AttackInto handles a civilian before normal combat. It attempts a normal
/// move after capture and never consumes an attack or awards combat XP.
pub(super) fn civilian(
    w: &mut WorldMut<'_>,

    order: AttackPlan,
    id: c6_core::UnitId,
    attacker_strength: i32,
) -> super::CombatOutcome {
    let r = w.rules();
    let attacker = order.attacker;
    let owner = w.state().units().get(attacker).unwrap().owner;
    w.set_unit_fortified_turns(attacker, 0);
    w.set_unit_orders(attacker, crate::state::UnitOrders::IDLE);
    let captive = movement::capture::try_capture(w, attacker, id, None);
    let killed = matches!(captive, movement::capture::Resolution::Failed);
    if killed {
        // AttackInto awards post-combat effects only on a failed capture.
        // A successful replacement that fails placement still counts as captured.
        // XP2 resolves the defeated support unit before the attacker advances.
        let loser = *w.unit(id);
        super::theology::victory(w, attacker, loser, order.mode);
        super::experience::victory_loyalty(w, attacker, loser.owner);
        super::experience::kill_points(w, attacker, id);
        crate::lifecycle::destroy_unit(w, id);
    }
    let to = order.target_plot;
    if !w
        .state()
        .units_at(to)
        .filter_map(|i| w.state().units().get(i))
        .any(|v| {
            v.plot == to
                && v.hp > 0
                && w.state().is_at_war(owner, v.owner)
                && r.unit(v.kind).on_primary_layer()
                && crate::visibility::sees_unit(
                    w.state(),
                    w.state().players().get(owner).unwrap(),
                    v,
                )
        })
        && let Ok(step) = if w
            .state()
            .board()
            .geometry()
            .is_adjacent(w.unit(attacker).plot, to)
        {
            movement::prepare_directed_step(w.state(), owner, attacker, to, true)
        } else {
            movement::infrastructure::crossing(w.state(), owner, attacker, to)
        }
    {
        movement::apply_step(w, step);
    }
    super::CombatOutcome {
        attacker_strength,
        defender_strength: 0,
        defender_damage: 0,
        attacker_damage: 0,
        wall_damage: 0,
        defender_killed: killed,
        attacker_killed: false,
        city_captured: None,
    }
}

/// An approach without placement still changes the unit's movement.
pub(super) fn charge(w: &mut WorldMut<'_>, id: c6_core::UnitId, cost: MovementPoints) {
    let eligible =
        crate::engine::healing::after_action(w.state(), w.state().units().get(id).unwrap());
    // HasMoved includes an approach that spent movement without taking the destination.
    w.finish_unit_approach(id, cost, eligible);
}
