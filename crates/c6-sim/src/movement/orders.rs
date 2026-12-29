//! A queued operation belongs to its issuer. Activity (waiting, awake)
//! and the remaining movement of a formation are independent of its queue.
pub use crate::engine::healing::recovery;
use c6_core::{PlayerId, UnitId};
use c6_rules::{CompiledRules, Domain};
use c6_state::{GameState, StandingOrder, Unit, WorldMut};

fn interruptible(s: &GameState, actor: PlayerId, id: UnitId) -> Option<&Unit> {
    s.units().get(id).filter(|u| {
        u.owner == actor
            && u.hp > 0
            && !crate::economy::trade::is_active_trader(s, id)
            && s.flight(id).is_none_or(|f| f.patrol.is_none())
    })
}

/// MoveToUnit and WaitFor take component identities. An undiscovered or
/// concealed foreign unit is indistinguishable from an invalid target.
pub fn can_target_unit(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: UnitId,
    target: UnitId,
    waiting: bool,
) -> bool {
    let Some(u) = interruptible(s, actor, id) else {
        return false;
    };
    let Some(other) = s.units().get(target) else {
        return false;
    };
    (other.owner == actor
        || s.players()
            .get(actor)
            .is_some_and(|p| crate::visibility::sees_unit(r, s, p, other)))
        && (waiting || u.plot != other.plot)
}

/// MoveTo::CanStart excludes units with dedicated movement operations.
/// Their restored movement still pays for dispatch, transfer or flight.
pub(super) fn accepts_move_to(r: &CompiledRules, u: &Unit) -> bool {
    let d = r.unit(u.kind);
    !d.flags.spy && !d.flags.is_trader && d.domain != Domain::Air
}

pub fn can_move_to(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: UnitId,
    destination: c6_core::PlotId,
) -> bool {
    let Some(u) = s.units().get(id).filter(|u| u.owner == actor) else {
        return false;
    };
    destination.index() < s.board().plot_count()
        && destination != s.formation_plot(u)
        && accepts_move_to(r, u)
}

/// Unlike a movement order, deletion needs no remaining movement. The
/// trade operation refuses interruptions even when its owner wants to disband.
pub fn can_delete(r: &CompiledRules, s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    s.units().get(id).is_some_and(|u| {
        u.owner == actor
            && u.hp >= Unit::MAX_HP
            && !r.unit(u.kind).flags.can_found_religion
            && !s.diplomacy().is_levied(id)
            && !crate::economy::trade::is_active_trader(s, id)
    })
}

pub fn can_cancel(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    // A deployed fighter can hold a subsequent AirAttack. Cancel
    // acts on its pending operation independently of the reserved base.
    s.units().get(id).is_some_and(|u| {
        u.owner == actor
            && u.hp > 0
            && u.has_pending_operation()
            && !crate::economy::trade::is_active_trader(s, id)
    })
}

pub fn can_wake(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    interruptible(s, actor, id).is_some_and(Unit::is_waiting)
}

fn human(s: &GameState, owner: PlayerId) -> bool {
    s.players()
        .get(owner)
        .is_some_and(|p| p.human_difficulty.is_some())
}

fn npc(s: &GameState, owner: PlayerId) -> bool {
    s.players()
        .get(owner)
        .is_some_and(|p| p.kind != c6_state::PlayerKind::Major && p.human_difficulty.is_none())
}

pub fn can_finish_moves(r: &CompiledRules, s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    // Major AI players use the same tactical call as city-states, e.g.
    // China's warrior after entering a village (Online, turn 4).
    s.players().get(actor).is_some_and(|p| {
        p.human_difficulty.is_none()
            && (p.kind != c6_state::PlayerKind::Major || p.computer_difficulty().is_some())
    }) && interruptible(s, actor, id).is_some_and(|u| {
        let d = r.unit(u.kind);
        // An idle trader can spend the turn replacing a dispatch
        // (Online 53926). interruptible excludes traders already en route.
        !u.movement.is_zero() && !d.flags.spy
    })
}

// XP2 AreTheSameType excludes air on the owner's side. Another peaceful
// player's units count regardless of class (Instance::IsCargo is false,
// including for aircraft paired with a carrier).
pub(crate) fn friendly_slot(r: &CompiledRules, s: &GameState, u: &Unit, other: &Unit) -> bool {
    let d = r.unit(u.kind);
    let b = r.unit(other.kind);
    if b.flags.is_trader || b.flags.spy || s.is_at_war(u.owner, other.owner) {
        return false;
    }
    if other.owner == u.owner {
        return d.shares_stack_slot(b);
    }
    !(d.religious_strength > 0
        && b.religious_strength > 0
        && u.religion != other.religion
        && !s.same_team(u.owner, other.owner))
}

// Placement uses the largest count for any single member.
pub(crate) fn crowded(r: &CompiledRules, s: &GameState, rt: &crate::SimRuntime, u: &Unit) -> bool {
    crowded_with(r, s, u, || rt.units_at(u.plot))
}

/// Founding and creating a work validate the whole formation on its layer
/// even when invoked by a preview without a spatial index.
pub(crate) fn crowded_on_board(r: &CompiledRules, s: &GameState, u: &Unit) -> bool {
    crowded_with(r, s, u, || {
        s.units()
            .iter()
            .filter_map(|(id, other)| (other.plot == u.plot).then_some(id))
    })
}

fn crowded_with<I: Iterator<Item = UnitId>>(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    occupants: impl Fn() -> I,
) -> bool {
    let layer = r.unit(u.kind).layer_mask();
    s.escort_group(u.id).members().any(|id| {
        let member = s.units().get(id).unwrap();
        crowded_member(r, s, occupants(), member, layer)
    })
}

pub fn observed_crowded(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    u: &Unit,
) -> bool {
    crowded_for(r, s, rt, u, u.owner)
}

pub(super) fn crowded_for(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    u: &Unit,
    observer: PlayerId,
) -> bool {
    let Some(viewer) = s.players().get(observer) else {
        return false;
    };
    crowded_with(r, s, u, || {
        rt.units_at(u.plot).filter(|&id| {
            s.units().get(id).is_some_and(|other| {
                other.owner == observer || crate::visibility::sees_unit(r, s, viewer, other)
            })
        })
    })
}

fn crowded_member(
    r: &CompiledRules,
    s: &GameState,
    occupants: impl Iterator<Item = UnitId>,
    u: &Unit,
    layer: u8,
) -> bool {
    occupants
        .filter_map(|id| s.units().get(id))
        .filter(|other| r.unit(other.kind).layer_mask() == layer && friendly_slot(r, s, u, other))
        .nth(1)
        .is_some()
}

/// Additional occupancy test for a reachable plot. Safety permits a
/// civilian capture, while wandering avoids any visible enemy on this layer.
pub fn tactical_stop(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: PlayerId,
    unit: UnitId,
    plot: c6_core::PlotId,
    allow_capture: bool,
) -> bool {
    let Some(u) = s.units().get(unit).filter(|u| u.owner == actor) else {
        return false;
    };
    if plot.index() >= s.board().plot_count() {
        return false;
    }
    let layer = r.unit(u.kind).layer_mask();
    let group = s.escort_group(unit);
    let owner = s.players().get(actor).unwrap();
    rt.units_at(plot)
        .filter_map(|id| s.units().get(id))
        .all(|other| {
            let def = r.unit(other.kind);
            if def.layer_mask() != layer
                || other.owner != actor && !crate::visibility::sees_unit(r, s, owner, other)
            {
                return true;
            }
            if s.is_at_war(actor, other.owner) {
                return allow_capture && !def.is_combat();
            }
            // HasRivalUnit reports religious rivals as combatants in
            // the formation overload used by the safety pass.
            if allow_capture && other.owner != actor && def.religious_strength > 0 {
                return false;
            }
            group
                .members()
                .all(|id| !friendly_slot(r, s, s.units().get(id).unwrap(), other))
        })
}

pub(crate) fn must_disperse(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    u: &Unit,
) -> bool {
    let d = r.unit(u.kind);
    !d.flags.spy
        && !d.flags.is_trader
        && crowded_member(r, s, rt.units_at(u.plot), u, d.layer_mask())
}

pub fn needs_dispersion(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: PlayerId,
) -> bool {
    npc(s, actor)
        && s.players().get(actor).is_some_and(|p| {
            p.units_in_slot_order()
                .filter_map(|id| s.units().get(id))
                .any(|u| must_disperse(r, s, rt, u))
        })
}

fn available(r: &CompiledRules, s: &GameState, rt: &crate::SimRuntime, u: &Unit) -> bool {
    !u.is_waiting() && (u.fortified_turns > 0 || !human(s, u.owner) || !crowded(r, s, rt, u))
}

fn defensible(r: &CompiledRules, u: &Unit) -> bool {
    let d = r.unit(u.kind);
    d.domain == Domain::Land && d.is_combat() && !u.embarked
}

pub fn can_fortify(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: PlayerId,
    id: UnitId,
) -> bool {
    s.units()
        .get(id)
        .is_some_and(|u| u.owner == actor && defensible(r, u) && available(r, s, rt, u))
}

pub fn can_sleep(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: PlayerId,
    id: UnitId,
) -> bool {
    interruptible(s, actor, id).is_some_and(|u| !defensible(r, u) && available(r, s, rt, u))
}

pub fn can_skip(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: PlayerId,
    id: UnitId,
) -> bool {
    interruptible(s, actor, id).is_some_and(|u| {
        !human(s, actor) || (u.fortified_turns == 0 && !u.is_waiting() && !crowded(r, s, rt, u))
    })
}

pub(crate) fn healing_blocked(r: &CompiledRules, s: &GameState, u: &Unit) -> bool {
    super::borders::territory(s, u.owner, u.plot) != super::borders::Territory::Friendly
        && crate::modifiers::has_flag(
            r,
            s,
            c6_rules::RuleFlag::NoForeignHealing,
            &crate::modifiers::EvalContext::for_player(u.owner),
        )
}

pub fn can_heal(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: PlayerId,
    id: UnitId,
) -> bool {
    can_fortify(r, s, rt, actor, id)
        && s.units()
            .get(id)
            .is_some_and(|u| u.hp < Unit::MAX_HP && !healing_blocked(r, s, u))
}

/// RestRepair excludes unembarked land units with positive melee
/// strength. Its access and rate checks apply when starting the operation.
pub fn can_rest_repair(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: PlayerId,
    id: UnitId,
) -> bool {
    use crate::engine::healing;
    interruptible(s, actor, id).is_some_and(|u| {
        let d = r.unit(u.kind);
        !d.great_person
            && u.hp < Unit::MAX_HP
            && !u.is_waiting()
            && !(d.domain == Domain::Land && !u.embarked && d.melee > 0)
            && healing::resource_available(r, s, u)
            && healing::rate(r, s, rt, u) > 0
    })
}

/// FinishMoves spends the issuer's movement without marking it as having
/// acted or spent the other members' movement.
pub(crate) fn rest_repair(u: &mut Unit) {
    u.standing_order = if u.movement.is_zero() {
        StandingOrder::HeldRestRepair
    } else {
        u.movement = c6_core::MovementPoints::ZERO;
        StandingOrder::RestRepair
    }
}

/// IsReadyToMove uses every formation member, unlike the individual
/// CanMove test for commands such as promotion. A ZoC lock prevents
/// departure, but CanMove still sees the personal action balance.
pub fn ready_to_move(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    s.units().get(id).is_some_and(|u| u.owner == actor)
        && s.escort_group(id).members().all(|member| {
            interruptible(s, actor, member)
                .is_some_and(|u| !u.movement.is_zero() && u.standing_order == StandingOrder::None)
        })
}

pub(crate) fn clear(w: &mut WorldMut<'_>, id: UnitId, wake: bool) {
    let u = w.state().units().get(id).unwrap();
    let held = u.is_waiting() && u.standing_order != StandingOrder::AlertSentry;
    if u.has_pending_operation() {
        // Manager::Clear also drops the formation's cached path. Other
        // members retain their own destinations and replan if necessary.
        for partner in w.state().escort_group(id).others(id) {
            w.take_waypoints(partner);
        }
    }
    w.edit_unit(id, |u| {
        u.standing_order = if held && !wake {
            StandingOrder::Skip
        } else {
            StandingOrder::None
        }
    });
}

/// HasMoved compares the current balance with the live maximum. This
/// includes acquiring a commander aura after the unit was activated.
pub(crate) fn fortify(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, healing: bool) {
    let u = w.state().units().get(id).unwrap();
    let moved = u.movement < super::allowance(r, w.state(), u, u.plot, u.embarked);
    w.edit_unit(id, |u| {
        if !moved && !u.movement.is_zero() && defensible(r, u) {
            u.fortified_turns = u
                .fortified_turns
                .saturating_add(1)
                .min(Unit::MAX_FORTIFY_TURNS);
        }
        u.standing_order = match (healing, u.movement.is_zero()) {
            (true, true) => StandingOrder::HeldHeal,
            (true, false) => StandingOrder::FortifyUntilHealed,
            (false, true) => StandingOrder::HeldFortify,
            (false, false) => StandingOrder::Fortify,
        };
    });
}

/// ResolveCombat clears the defender's queue. It also wakes a sentry
/// whose ordinary fortification has already completed. Timed holds and
/// sleep are activities, not operations, and survive a hit.
pub(crate) fn attacked(w: &mut WorldMut<'_>, id: UnitId) {
    let Some(u) = w.state().units().get(id) else {
        return;
    };
    if u.has_pending_operation() {
        clear(w, id, false);
    } else if matches!(
        u.standing_order,
        StandingOrder::Fortify | StandingOrder::Sentry
    ) {
        clear(w, id, true);
    }
}

/// Only the source unit's sight plots participate. An allied scout or
/// city can detect a concealed unit there, but cannot extend the radius.
pub(crate) fn enemy_in_sight(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    u: &Unit,
) -> bool {
    let Some(observer) = s.players().get(u.owner) else {
        return false;
    };
    let mut found = false;
    crate::visibility::units::Source::resolve(r, s, u).visit(
        r,
        s.board(),
        s.districts(),
        |i, _| {
            if !found && observer.visible.contains(i) {
                found = rt.units_at(c6_core::PlotId::new(i as u32)).any(|id| {
                    s.units().get(id).is_some_and(|other| {
                        other.hp > 0
                            && u.owner != other.owner
                            && s.is_at_war(u.owner, other.owner)
                            && r.unit(other.kind).on_primary_layer()
                            && crate::visibility::sees_unit(r, s, observer, other)
                    })
                });
            }
        },
    );
    found
}

pub fn can_alert(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    actor: PlayerId,
    id: UnitId,
) -> bool {
    interruptible(s, actor, id).is_some_and(|u| {
        r.unit(u.kind).is_combat()
            && !u.embarked
            && (u.fortified_turns > 0 || !human(s, actor) || !crowded(r, s, rt, u))
            && !enemy_in_sight(r, s, rt, u)
    })
}

/// Alert fortifies even after a move, and only enters sentry if the
/// defender was at the cap before this update.
pub(crate) fn alert(r: &CompiledRules, u: &mut Unit) {
    u.standing_order = if u.movement.is_zero() {
        StandingOrder::HeldAlert
    } else if !defensible(r, u) {
        StandingOrder::Alert
    } else if u.fortified_turns < Unit::MAX_FORTIFY_TURNS {
        u.fortified_turns += 1;
        StandingOrder::Alert
    } else {
        StandingOrder::AlertSentry
    };
}
