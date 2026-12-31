//! XP2 Jump tests a visible destination independently of intervening terrain.
use super::*;

pub fn prepare_jump(
    state: &crate::state::GameState,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
) -> Result<StepPlan, &'static str> {
    plan(state, actor, id, to, false)
}
pub fn can_jump(state: &crate::state::GameState, actor: PlayerId, id: UnitId, to: PlotId) -> bool {
    plan(state, actor, id, to, true).is_ok()
}
fn plan(
    state: &crate::state::GameState,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
    observed: bool,
) -> Result<StepPlan, &'static str> {
    let u = state
        .units()
        .get(id)
        .filter(|u| u.owner == actor)
        .ok_or("invalid jumper")?;
    let b = state.board();
    let range = modifiers::unit_bonus(state, u, Channel::JumpRange);
    if range <= 0 || u.movement.is_zero() || u.movement < max_movement(state, id) {
        return Err("jump requires full movement and a jump ability");
    }
    if is_in_enemy_zoc(state, id, u.plot, u.embarked) {
        return Err("jump blocked by zone of control");
    }
    if to.index() >= b.plot_count()
        || to == u.plot
        || !state
            .players()
            .get(actor)
            .unwrap()
            .visible
            .contains(to.index())
        || b.geometry().distance(u.plot, to) as i32 > range
    {
        return Err("jump target outside visible range");
    }
    landing(state, u, to, false, observed)
}

/// Jump and Paradrop check only the first unit on the layer. Airlift
/// checks every occupant and reserves a slot for each formation member.
pub(super) fn landing(
    state: &crate::state::GameState,
    u: &crate::state::Unit,
    to: PlotId,
    lift: bool,
    observed: bool,
) -> Result<StepPlan, &'static str> {
    let r = state.rules();

    let actor = u.owner;
    let b = state.board();
    let member = profile::Member::resolve(state, u).map_err(|_| "invalid movement profile")?;
    if !(b.is_passable_land(to) || b.is_navigable_water(to))
        || !placement::permitted(state, u, &member, to)
    {
        return Err("invalid landing terrain");
    }
    let def = r.unit(u.kind);
    let mut layer = state
        .units_at(to)
        .filter_map(|other| state.units().get(other))
        .filter(|other| {
            r.unit(other.kind).layer_mask() == def.layer_mask()
                && (!observed
                    || other.owner == actor
                    || crate::visibility::sees_unit(
                        state,
                        state.players().get(actor).unwrap(),
                        other,
                    ))
        });
    // CanDropOnLocation checks the first unit in arrival order; placement
    // independently rejects enemy defenders anywhere on the plot.
    if lift {
        if layer.any(|other| {
            let d = r.unit(other.kind);
            other.owner != actor
                || d.formation == def.formation
                || state.escort_group(u.id).others(u.id).any(|id| {
                    let partner = r.unit(state.units().get(id).unwrap().kind);
                    partner.shares_stack_slot(d)
                })
        }) {
            return Err("occupied airlift destination");
        }
    } else {
        if let Some(first) = layer.next() {
            let other = r.unit(first.kind);
            let blocked = if first.owner == actor {
                other.shares_stack_slot(def)
            } else {
                !other.flags.is_trader && !other.flags.spy
            };
            if blocked {
                return Err("occupied landing site");
            }
        }
        if layer.any(|other| other.owner != actor && !r.unit(other.kind).flags.spy) {
            return Err("defended landing site");
        }
    }
    Ok(StepPlan {
        parked: false,
        unit: u.id,
        from: u.plot,
        to,
        cost: if lift {
            MovementPoints::MAX
        } else {
            u.movement
        },
        triggers_zoc: false,
        next_embarked: b.terrain(to).is_water() && !infrastructure::bridge(state, to),
    })
}
