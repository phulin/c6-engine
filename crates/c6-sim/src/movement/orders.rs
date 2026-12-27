//! A queued operation belongs to its issuer. Activity (waiting, awake)
//! and the remaining movement of a formation are independent of its queue.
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
    let d = r.unit(u.kind);
    destination.index() < s.board().plot_count()
        && destination != s.formation_plot(u)
        && !d.flags.spy
        && !d.flags.is_trader
        && d.domain != Domain::Air
}

pub fn can_cancel(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    interruptible(s, actor, id).is_some_and(Unit::has_pending_operation)
}

pub fn can_wake(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    interruptible(s, actor, id).is_some_and(Unit::is_waiting)
}

fn human(s: &GameState, owner: PlayerId) -> bool {
    s.players()
        .get(owner)
        .is_some_and(|p| p.human_difficulty.is_some())
}

// Placement uses the largest count for any single member. Cargo,
// commercial units, spies and religious rivals do not use a friendly slot.
fn crowded(r: &CompiledRules, s: &GameState, rt: &crate::SimRuntime, u: &Unit) -> bool {
    let layer = r.unit(u.kind).layer_mask();
    s.escort_group(u.id).members().any(|id| {
        let member = s.units().get(id).unwrap();
        let d = r.unit(member.kind);
        rt.units_at(u.plot)
            .filter_map(|id| s.units().get(id))
            .filter(|other| {
                let b = r.unit(other.kind);
                if b.layer_mask() != layer
                    || b.flags.is_trader
                    || b.flags.spy
                    || b.domain == Domain::Air
                {
                    return false;
                }
                if other.owner == u.owner {
                    return d.domain != Domain::Air
                        && d.domain == b.domain
                        && d.formation == b.formation;
                }
                !s.is_at_war(u.owner, other.owner)
                    && !(d.religious_strength > 0
                        && b.religious_strength > 0
                        && member.religion != other.religion
                        && !s.same_team(u.owner, other.owner))
            })
            .nth(1)
            .is_some()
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

/// IsReadyToMove uses every formation member, unlike the individual
/// CanMove test for commands such as promotion.
pub fn ready_to_move(s: &GameState, actor: PlayerId, id: UnitId) -> bool {
    s.units().get(id).is_some_and(|u| u.owner == actor)
        && s.escort_group(id).members().all(|member| {
            interruptible(s, actor, member)
                .is_some_and(|u| !u.movement.is_zero() && u.standing_order == StandingOrder::None)
        })
}

pub(crate) fn clear(w: &mut WorldMut<'_>, id: UnitId, wake: bool) {
    let u = w.state().units().get(id).unwrap();
    let held = u.is_waiting();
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

pub(crate) fn fortify(u: &mut Unit) {
    if u.movement.is_zero() {
        u.standing_order = StandingOrder::HeldFortify;
        return;
    }
    u.standing_order = StandingOrder::Fortify;
    if !u.has_moved {
        u.fortified_turns = u
            .fortified_turns
            .saturating_add(1)
            .min(Unit::MAX_FORTIFY_TURNS);
    }
}
pub(crate) fn heal(u: &mut Unit) {
    fortify(u);
    u.standing_order = if u.movement.is_zero() {
        StandingOrder::HeldHeal
    } else {
        StandingOrder::FortifyUntilHealed
    };
}
