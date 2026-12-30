//! XP2 melee advance charges a formation edge. A stalled attack against a
//! unit charges only the attacker. Defensible districts charge the group.
use super::{AttackPlan, CombatTarget};
use crate::WorldMut;
use crate::movement;
use c6_core::MovementPoints;
use c6_rules::{AttackMode, Domain};

#[derive(Clone, Copy)]
pub(super) struct Advance {
    order: AttackPlan,
    cost: MovementPoints,
    legal: bool,
}
impl Advance {
    pub fn new(world: crate::World<'_>, order: AttackPlan) -> Self {
        // Unit combat needs the pre-combat occupants. District combat
        // prices the approach after Capture has replaced the site.
        let (cost, legal) =
            if order.mode == AttackMode::Melee && matches!(order.target, CombatTarget::Unit(_)) {
                movement::combat_edge(world, order.attacker, order.target_plot)
            } else {
                (MovementPoints::ZERO, false)
            };
        // GenerateMeleeUnitVsUnitCombatResults counts all combat units
        // before damage, across layers and owners. A second defender
        // (even a stationed plane) prevents both occupation and capture.
        let legal = legal
            && match order.target {
                CombatTarget::Unit(defender) => !world
                    .runtime
                    .units_at(order.target_plot)
                    .filter(|&id| id != defender)
                    .filter_map(|id| world.state.units().get(id))
                    .any(|u| u.hp > 0 && world.rules.unit(u.kind).is_combat()),
                _ => true,
            };
        Self { order, cost, legal }
    }
    pub fn resolve(self, w: &mut WorldMut<'_>, victory: bool, combat_prize: bool) -> bool {
        let r = w.rules();
        let AttackPlan {
            attacker,
            target_plot: to,
            target,
            mode,
            ..
        } = self.order;
        if mode != AttackMode::Melee {
            return false;
        }
        let Some(u) = w.state().units().get(attacker) else {
            return false;
        };
        let owner = u.owner;
        // A transferred center can have a better road than the old city.
        // A non-major's raze can instead expose hills or a river crossing.
        let (cost, legal) = if matches!(target, CombatTarget::Unit(_)) {
            (self.cost, self.legal)
        } else {
            movement::combat_edge(w.as_world(), attacker, to)
        };
        let group = w.state().escort_group(attacker);
        let defending = w
            .runtime()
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
                            r,
                            w.state(),
                            w.state().players().get(owner).unwrap(),
                            v,
                        )
                    })
            });
        let advance = victory
            && legal
            && !defending
            && super::district::target(r, w.state(), owner, to).is_none();
        if advance && matches!(target, CombatTarget::Unit(_)) {
            movement::capture::clear(w, attacker, to);
        }
        // A combat prize occupies the hex after the other occupants
        // have been resolved. The attempt still charges the approach.
        if advance && !combat_prize {
            let u = w.state().units().get(attacker).unwrap();
            let zoc = movement::is_in_enemy_zoc(w.as_world(), attacker, to, false);
            let plan = movement::StepPlan {
                unit: attacker,
                from: u.plot,
                to,
                cost,
                parked: false,
                next_embarked: false,
                triggers_zoc: zoc,
            };
            movement::move_and_spend(w, plan);
            if crate::world::barbarians::enter_camp(w, to, attacker) {
                w.notify(crate::GameEvent::CampCleared {
                    player: owner,
                    plot: to,
                });
            }
            return movement::villages::enter(w, to, attacker);
        }
        for id in group.members() {
            // A captured combat prize stops placement only after the
            // formation has paid for its approach.
            if id == attacker || advance || !matches!(target, CombatTarget::Unit(_)) {
                charge(w, id, cost);
            }
        }
        false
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
    w.edit_unit(attacker, |u| {
        u.fortified_turns = 0;
        u.standing_order = crate::state::StandingOrder::None;
    });
    let captive = movement::capture::try_capture(w, attacker, id, None);
    let killed = matches!(captive, movement::capture::Resolution::Failed);
    if killed {
        // AttackInto awards post-combat effects only on a failed capture.
        // A successful replacement that fails placement still counts as captured.
        super::experience::kill_points(w, attacker, id);
        crate::lifecycle::destroy_unit(w, id);
    }
    let to = order.target_plot;
    let mut claimed_village = false;
    if !w
        .runtime()
        .units_at(to)
        .filter_map(|i| w.state().units().get(i))
        .any(|v| {
            v.plot == to
                && v.hp > 0
                && w.state().is_at_war(owner, v.owner)
                && r.unit(v.kind).on_primary_layer()
                && crate::visibility::sees_unit(
                    r,
                    w.state(),
                    w.state().players().get(owner).unwrap(),
                    v,
                )
        })
        && let Ok(step) = movement::prepare_step(w.as_world(), owner, attacker, to)
    {
        let outcome = movement::apply_step(w, step);
        if outcome.cleared_camp {
            w.notify(crate::GameEvent::CampCleared {
                player: owner,
                plot: to,
            });
        }
        claimed_village = outcome.claimed_village;
    }
    super::CombatOutcome {
        attacker_strength,
        defender_strength: 0,
        defender_damage: 0,
        attacker_damage: 0,
        wall_damage: 0,
        defender_killed: killed,
        attacker_killed: false,
        claimed_village,
        city_captured: None,
    }
}

/// An approach without placement still changes the unit's movement.
pub(super) fn charge(w: &mut WorldMut<'_>, id: c6_core::UnitId, cost: MovementPoints) {
    let r = w.rules();
    let eligible =
        crate::engine::healing::after_action(r, w.state(), w.state().units().get(id).unwrap());
    w.edit_unit(id, |u| {
        u.eligible_to_heal = eligible;
        u.acted_this_turn = true;
        u.movement = u.movement.spend(cost);
        // HasMoved includes an approach that spent movement
        // without taking the destination.
        u.has_moved |= u.movement < u.movement_start;
    });
}
