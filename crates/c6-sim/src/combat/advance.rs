//! XP2 melee advance charges a formation edge. A stalled attack against a
//! unit charges only the attacker. Defensible districts charge the group.
use super::{AttackPlan, CombatTarget};
use crate::WorldMut;
use crate::{SimRuntime, movement};
use c6_core::MovementPoints;
use c6_rules::{AttackMode, CompiledRules, Domain};
use crate::state::GameState;

#[derive(Clone, Copy)]
pub(super) struct Advance {
    order: AttackPlan,
    cost: MovementPoints,
    legal: bool,
}
impl Advance {
    pub fn new(r: &CompiledRules, s: &GameState, rt: &SimRuntime, order: AttackPlan) -> Self {
        // Unit combat needs the pre-combat occupants. District combat
        // prices the approach after Capture has replaced the site.
        let (cost, legal) =
            if order.mode == AttackMode::Melee && matches!(order.target, CombatTarget::Unit(_)) {
                movement::combat_edge(r, s, rt, order.attacker, order.target_plot)
            } else {
                (MovementPoints::ZERO, false)
            };
        // GenerateMeleeUnitVsUnitCombatResults counts all combat units
        // before damage, across layers and owners. A second defender
        // (even a stationed plane) prevents both occupation and capture.
        let legal = legal
            && match order.target {
                CombatTarget::Unit(defender) => !rt
                    .units_at(order.target_plot)
                    .filter(|&id| id != defender)
                    .filter_map(|id| s.units().get(id))
                    .any(|u| u.hp > 0 && r.unit(u.kind).is_combat()),
                _ => true,
            };
        Self { order, cost, legal }
    }
    pub fn resolve(
        self,
        r: &CompiledRules,
        w: &mut WorldMut<'_>,

        victory: bool,
        combat_prize: bool,
    ) -> bool {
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
            movement::combat_edge(r, w.state(), w.runtime(), attacker, to)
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
            movement::capture::clear(r, w, attacker, to);
        }
        // A combat prize occupies the hex after the other occupants
        // have been resolved. The attempt still charges the approach.
        if advance && !combat_prize {
            let u = w.state().units().get(attacker).unwrap();
            let zoc = movement::is_in_enemy_zoc(r, w.state(), w.runtime(), attacker, to, false);
            let plan = movement::StepPlan {
                unit: attacker,
                from: u.plot,
                to,
                cost,
                parked: false,
                next_embarked: false,
                triggers_zoc: zoc,
            };
            movement::move_and_spend(r, w, plan);
            if crate::world::barbarians::enter_camp(r, w, to, attacker) {
                w.report_camp_cleared(owner, to);
            }
            return movement::villages::enter(r, w, to, attacker);
        }
        for id in group.members() {
            // A captured combat prize stops placement only after the
            // formation has paid for its approach.
            if id == attacker || advance || !matches!(target, CombatTarget::Unit(_)) {
                charge(r, w, id, cost);
            }
        }
        false
    }
}

/// AttackInto handles a civilian before normal combat. It attempts a normal
/// move after capture and never consumes an attack or awards combat XP.
pub(super) fn civilian(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,

    order: AttackPlan,
    id: c6_core::UnitId,
    attacker_strength: i32,
) -> super::CombatOutcome {
    let attacker = order.attacker;
    let owner = w.state().units().get(attacker).unwrap().owner;
    w.edit_unit(attacker, |u| {
        u.fortified_turns = 0;
        u.standing_order = crate::state::StandingOrder::None;
    });
    let captive = movement::capture::try_capture(r, w, attacker, id, None);
    let killed = matches!(captive, movement::capture::Resolution::Failed);
    if killed {
        // AttackInto awards post-combat effects only on a failed capture.
        // A successful replacement that fails placement still counts as captured.
        super::experience::kill_points(r, w, attacker, id);
        crate::lifecycle::destroy_unit(r, w, id);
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
        && let Ok(step) = movement::prepare_step(r, w.state(), w.runtime(), owner, attacker, to)
    {
        let outcome = movement::apply_step(r, w, step);
        if outcome.cleared_camp {
            w.report_camp_cleared(owner, to);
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
pub(super) fn charge(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: c6_core::UnitId,
    cost: MovementPoints,
) {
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
