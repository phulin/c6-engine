//! A queued operation belongs to its issuer. Activity (waiting, awake)
//! and the remaining movement of a formation are independent of its queue.
use crate::WorldMut;
pub use crate::engine::healing::recovery;
use crate::state::{GameState, Unit, UnitOrders};
use c6_core::{PlayerId, UnitId};
use c6_rules::{CompiledRules, Domain};

fn interruptible(s: &GameState, actor: PlayerId, id: UnitId) -> Option<&Unit> {
    s.units().get(id).filter(|u| {
        u.owner == actor
            && u.plot.is_some()
            && u.hp > 0
            && !crate::economy::trade::is_active_trader(s, id)
            && s.flight(id).is_none_or(|f| f.patrol.is_none())
    })
}

/// XP2 admits component IDs independently of current visibility.
pub fn can_target_unit(
    s: &GameState,
    actor: PlayerId,
    id: UnitId,
    target: UnitId,
    waiting: bool,
) -> bool {
    let Some(u) = interruptible(s, actor, id) else {
        return false;
    };
    waiting
        || s.units()
            .get(target)
            .is_some_and(|other| u.plot != other.plot)
}

/// MoveTo::CanStart excludes units with dedicated movement operations.
/// Their restored movement still pays for dispatch, transfer or flight.
pub(super) fn accepts_move_to(r: &CompiledRules, u: &Unit) -> bool {
    let d = r.unit(u.kind);
    u.plot.is_some() && !d.flags.spy && !d.flags.is_trader && d.domain != Domain::Air
}

pub fn can_move_to(
    s: &GameState,
    actor: PlayerId,
    id: UnitId,
    destination: c6_core::PlotId,
) -> bool {
    let r = s.rules();
    let Some(u) = s.units().get(id).filter(|u| u.owner == actor) else {
        return false;
    };
    destination.index() < s.board().plot_count()
        && destination != s.formation_plot(u)
        && accepts_move_to(r, u)
}

/// Unlike a movement order, deletion needs no remaining movement. The
/// trade operation refuses interruptions even when its owner wants to disband.
pub fn can_delete(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    let r = s.rules();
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
            && u.plot.is_some()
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

pub fn can_finish_moves(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    let r = s.rules();
    // Major AI players use the same tactical call as city-states, e.g.
    // China's warrior after entering a village (Online, turn 4).
    s.players().get(actor).is_some_and(|p| {
        p.human_difficulty.is_none()
            && (p.kind != crate::state::PlayerKind::Major || p.computer_difficulty().is_some())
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
pub(crate) fn friendly_slot(s: &GameState, u: &Unit, other: &Unit) -> bool {
    let r = s.rules();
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

/// Placement::GetFriendlyUnitsOfTypeCount tests every member, regardless
/// of enemy occupancy or terrain legality.
pub fn friendly_blocker(
    state: &GameState,
    actor: PlayerId,
    unit: UnitId,
    plot: c6_core::PlotId,
) -> bool {
    let Some(u) = state.units().get(unit).filter(|u| u.owner == actor) else {
        return true;
    };
    if u.plot == plot {
        return false;
    }
    let group = state.escort_group(unit);
    state
        .units_at(plot)
        .filter_map(|id| state.units().get(id))
        .any(|other| {
            group.members().any(|id| {
                state
                    .units()
                    .get(id)
                    .is_some_and(|m| friendly_slot(state, m, other))
            })
        })
}

// Placement uses the largest count for any single member.
pub(crate) fn crowded(state: &crate::state::GameState, u: &Unit) -> bool {
    crowded_with(state, u, || state.units_at(u.plot))
}

/// Founding and creating a work validate the whole formation on its layer
/// even when invoked by a preview without a spatial index.
pub(crate) fn crowded_on_board(s: &GameState, u: &Unit) -> bool {
    crowded_with(s, u, || {
        s.units()
            .iter()
            .filter_map(|(id, other)| (other.plot == u.plot).then_some(id))
    })
}

fn crowded_with<I: Iterator<Item = UnitId>>(
    s: &GameState,
    u: &Unit,
    occupants: impl Fn() -> I,
) -> bool {
    let r = s.rules();
    let layer = r.unit(u.kind).layer_mask();
    s.escort_group(u.id).members().any(|id| {
        let member = s.units().get(id).unwrap();
        crowded_member(s, occupants(), member, layer)
    })
}

pub fn observed_crowded(state: &crate::state::GameState, u: &Unit) -> bool {
    crowded_for(state, u, u.owner)
}

pub(super) fn crowded_for(state: &crate::state::GameState, u: &Unit, observer: PlayerId) -> bool {
    let Some(viewer) = state.players().get(observer) else {
        return false;
    };
    crowded_with(state, u, || {
        state.units_at(u.plot).filter(|&id| {
            state.units().get(id).is_some_and(|other| {
                other.owner == observer || crate::visibility::sees_unit(state, viewer, other)
            })
        })
    })
}

fn crowded_member(
    s: &GameState,
    occupants: impl Iterator<Item = UnitId>,
    u: &Unit,
    layer: u16,
) -> bool {
    let r = s.rules();
    occupants
        .filter_map(|id| s.units().get(id))
        .filter(|other| r.unit(other.kind).layer_mask() == layer && friendly_slot(s, u, other))
        .nth(1)
        .is_some()
}

/// Additional occupancy test for a reachable plot. Safety permits a
/// civilian capture, while wandering avoids any visible enemy on this layer.
pub fn tactical_stop(
    state: &crate::state::GameState,
    actor: PlayerId,
    unit: UnitId,
    plot: c6_core::PlotId,
    allow_capture: bool,
) -> bool {
    let r = state.rules();

    let Some(u) = state.units().get(unit).filter(|u| u.owner == actor) else {
        return false;
    };
    if plot.index() >= state.board().plot_count() {
        return false;
    }
    let layer = r.unit(u.kind).layer_mask();
    let group = state.escort_group(unit);
    let owner = state.players().get(actor).unwrap();
    state
        .units_at(plot)
        .filter_map(|id| state.units().get(id))
        .all(|other| {
            let def = r.unit(other.kind);
            if group.members().any(|id| id == other.id)
                || def.layer_mask() != layer
                || other.owner != actor && !crate::visibility::sees_unit(state, owner, other)
            {
                return true;
            }
            if state.is_at_war(actor, other.owner) {
                return allow_capture && !def.is_combat();
            }
            // HasRivalUnit reports religious rivals as combatants in
            // the formation overload used by the safety pass.
            if allow_capture && other.owner != actor && def.religious_strength > 0 {
                return false;
            }
            group
                .members()
                .all(|id| !friendly_slot(state, state.units().get(id).unwrap(), other))
        })
}

pub(crate) fn must_disperse(state: &crate::state::GameState, u: &Unit) -> bool {
    let r = state.rules();
    let d = r.unit(u.kind);
    u.plot.is_some()
        && !d.flags.spy
        && !d.flags.is_trader
        && crowded_member(state, state.units_at(u.plot), u, d.layer_mask())
}

pub fn needs_dispersion(state: &crate::state::GameState, actor: PlayerId) -> bool {
    state.players().get(actor).is_some_and(|p| {
        p.human_difficulty.is_none()
            && p.units_in_slot_order()
                .filter_map(|id| state.units().get(id))
                .any(|u| must_disperse(state, u))
    })
}

fn available(state: &crate::state::GameState, u: &Unit) -> bool {
    !u.is_waiting() && (u.fortified_turns > 0 || !human(state, u.owner) || !crowded(state, u))
}

/// Whether this formation can fortify, independent of its current orders.
pub fn defensible(r: &CompiledRules, u: &Unit) -> bool {
    let d = r.unit(u.kind);
    d.domain == Domain::Land && d.is_combat() && !u.embarked
}

pub fn can_fortify(state: &crate::state::GameState, actor: PlayerId, id: UnitId) -> bool {
    state
        .units()
        .get(id)
        .is_some_and(|u| u.owner == actor && defensible(state.rules(), u) && available(state, u))
}

pub fn can_sleep(state: &crate::state::GameState, actor: PlayerId, id: UnitId) -> bool {
    interruptible(state, actor, id)
        .is_some_and(|u| !defensible(state.rules(), u) && available(state, u))
}

pub fn can_skip(state: &crate::state::GameState, actor: PlayerId, id: UnitId) -> bool {
    interruptible(state, actor, id).is_some_and(|u| {
        !human(state, actor)
            || (u.fortified_turns == 0
                && (!u.is_waiting()
                    || matches!(u.orders, UnitOrders::SENTRY | UnitOrders::ALERT_SENTRY))
                && !crowded(state, u))
    })
}

pub(crate) fn healing_blocked(s: &GameState, u: &Unit) -> bool {
    super::borders::territory(s, u.owner, u.plot) != super::borders::Territory::Friendly
        && crate::modifiers::Evaluation::for_player(s, u.owner)
            .has_flag(c6_rules::RuleFlag::NoForeignHealing)
}

pub fn can_heal(state: &crate::state::GameState, actor: PlayerId, id: UnitId) -> bool {
    can_fortify(state, actor, id)
        && state
            .units()
            .get(id)
            .is_some_and(|u| u.hp < Unit::MAX_HP && !healing_blocked(state, u))
}

/// RestRepair excludes unembarked land units with positive melee
/// strength. Its access and rate checks apply when starting the operation.
pub fn can_rest_repair(state: &crate::state::GameState, actor: PlayerId, id: UnitId) -> bool {
    let r = state.rules();

    use crate::engine::healing;
    interruptible(state, actor, id).is_some_and(|u| {
        let d = r.unit(u.kind);
        !d.great_person
            && u.hp < Unit::MAX_HP
            && !u.is_waiting()
            && !(d.domain == Domain::Land && !u.embarked && d.melee > 0)
            && healing::resource_available(state, u)
            && healing::rate(state, u) > 0
    })
}

/// FinishMoves spends the issuer's movement without marking it as having
/// acted or spent the other members' movement.

/// IsReadyToMove uses every formation member, unlike the individual
/// CanMove test for commands such as promotion. A ZoC lock prevents
/// departure, but CanMove still sees the personal action balance.
pub fn ready_to_move(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    s.units().get(id).is_some_and(|u| u.owner == actor)
        && s.escort_group(id).members().all(|member| {
            interruptible(s, actor, member)
                .is_some_and(|u| !u.movement.is_zero() && u.orders == UnitOrders::IDLE)
        })
}

pub(crate) fn clear(w: &mut WorldMut<'_>, id: UnitId, wake: bool) {
    let u = w.state().units().get(id).unwrap();
    if matches!(
        u.orders.kind(),
        Some(crate::state::UnitOperation::EstablishTradeRoute { .. })
    ) && !super::placement::cancel_active_trade(w, id)
    {
        // Deactivate finishes moves even if the route has already gone.
        super::finish_preserving_activity(w, id);
    }
    let u = w.unit(id);
    // Clearing a pending retry preserves the original waiting activity.
    // A sentry stays on duty after the next movement refresh, unlike Skip.
    let after = if !wake && u.is_waiting() && u.orders != UnitOrders::ALERT_SENTRY {
        u.orders.without_operation()
    } else {
        UnitOrders::IDLE
    };
    if u.has_pending_operation() {
        // Manager::Clear also drops the formation's cached path. Other
        // members retain their own destinations and replan if necessary.
        for partner in w.state().escort_group(id).others(id) {
            w.take_waypoints(partner);
        }
    }
    w.set_unit_orders(id, after);
}

/// HasMoved compares the current balance with the live maximum. This
/// includes acquiring a commander aura after the unit was activated.
pub(crate) fn fortify(w: &mut WorldMut<'_>, id: UnitId, healing: bool) {
    let r = w.rules();
    let u = w.state().units().get(id).unwrap();
    let moved = u.movement < super::allowance(w.state(), u, u.plot, u.embarked);
    if !moved && !w.unit(id).movement.is_zero() && defensible(r, w.unit(id)) {
        w.set_unit_fortified_turns(
            id,
            u.fortified_turns
                .saturating_add(1)
                .min(Unit::MAX_FORTIFY_TURNS),
        );
    }
    w.set_unit_orders(
        id,
        match (healing, w.unit(id).movement.is_zero()) {
            (true, true) => UnitOrders::held(crate::state::UnitOperation::Heal),
            (true, false) => UnitOrders::active(crate::state::UnitOperation::Heal),
            (false, true) => UnitOrders::held(crate::state::UnitOperation::Fortify),
            (false, false) => UnitOrders::active(crate::state::UnitOperation::Fortify),
        },
    );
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
        u.orders,
        UnitOrders {
            operation: Some(crate::state::Operation::Active(
                crate::state::UnitOperation::Fortify
            )),
            ..
        } | UnitOrders::SENTRY
    ) {
        clear(w, id, true);
    }
}

/// Only the source unit's sight plots participate. An allied scout or
/// city can detect a concealed unit there, but cannot extend the radius.
pub(crate) fn enemy_in_sight(state: &crate::state::GameState, u: &Unit) -> bool {
    let r = state.rules();

    let Some(observer) = state.players().get(u.owner) else {
        return false;
    };
    let mut found = false;
    crate::visibility::units::geometry::visit_placed(
        state,
        crate::state::UnitInstance::Unit(u.id),
        crate::visibility::units::Source::resolve(state, u),
        |i, _| {
            if !found && observer.visible.contains(i) {
                found = state.units_at(c6_core::PlotId::new(i as u32)).any(|id| {
                    state.units().get(id).is_some_and(|other| {
                        other.hp > 0
                            && u.owner != other.owner
                            && state.is_at_war(u.owner, other.owner)
                            && r.unit(other.kind).on_primary_layer()
                            && crate::visibility::sees_unit(state, observer, other)
                    })
                });
            }
        },
    );
    found
}

pub fn can_alert(state: &crate::state::GameState, actor: PlayerId, id: UnitId) -> bool {
    interruptible(state, actor, id).is_some_and(|u| {
        state.rules().unit(u.kind).is_combat()
            && !u.embarked
            && (u.fortified_turns > 0 || !human(state, actor) || !crowded(state, u))
            && !enemy_in_sight(state, u)
    })
}
