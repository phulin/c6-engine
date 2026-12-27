//! XP2 Jump tests a visible destination independently of intervening terrain.
use super::*;

pub fn prepare_jump(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
) -> Result<StepPlan, &'static str> {
    plan(r, s, rt, actor, id, to, false)
}
pub fn can_jump(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
) -> bool {
    plan(r, s, rt, actor, id, to, true).is_ok()
}
fn plan(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    id: UnitId,
    to: PlotId,
    observed: bool,
) -> Result<StepPlan, &'static str> {
    let u = s
        .units()
        .get(id)
        .filter(|u| u.owner == actor)
        .ok_or("invalid jumper")?;
    let b = s.board();
    let range = modifiers::unit_bonus(r, s, u, Channel::JumpRange);
    if range <= 0 || u.movement.is_zero() || u.movement < max_movement(r, s, id) {
        return Err("jump requires full movement and a jump ability");
    }
    if is_in_enemy_zoc(r, s, rt, id, u.plot, u.embarked) {
        return Err("jump blocked by zone of control");
    }
    if to.index() >= b.plot_count()
        || to == u.plot
        || !s.players().get(actor).unwrap().visible.contains(to.index())
        || b.geometry().distance(u.plot, to) as i32 > range
    {
        return Err("jump target outside visible range");
    }
    landing(r, s, rt, u, to, false, observed)
}

/// Jump and Paradrop check only the first unit on the layer. Airlift
/// checks every occupant and reserves a slot for each formation member.
pub(super) fn landing(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    u: &c6_state::Unit,
    to: PlotId,
    lift: bool,
    observed: bool,
) -> Result<StepPlan, &'static str> {
    let actor = u.owner;
    let b = s.board();
    let member = profile::Member::resolve(r, s, u).map_err(|_| "invalid movement profile")?;
    if !(b.is_passable_land(to) || b.is_navigable_water(to))
        || !placement::permitted(r, s, u, &member, to)
    {
        return Err("invalid landing terrain");
    }
    let def = r.unit(u.kind);
    let mut layer = rt
        .units_at(to)
        .filter_map(|other| s.units().get(other))
        .filter(|other| {
            r.unit(other.kind).layer_mask() == def.layer_mask()
                && (!observed
                    || other.owner == actor
                    || crate::visibility::sees_unit(r, s, s.players().get(actor).unwrap(), other))
        });
    // CanDropOnLocation checks the first unit in arrival order; placement
    // independently rejects enemy defenders anywhere on the plot.
    if lift {
        if layer.any(|other| {
            let d = r.unit(other.kind);
            other.owner != actor
                || d.formation == def.formation
                || s.escort_group(u.id).others(u.id).any(|id| {
                    let partner = r.unit(s.units().get(id).unwrap().kind);
                    partner.domain == d.domain && partner.formation == d.formation
                })
        }) {
            return Err("occupied airlift destination");
        }
    } else {
        if let Some(first) = layer.next() {
            let other = r.unit(first.kind);
            let blocked = if first.owner == actor {
                other.domain == def.domain
                    && other.formation == def.formation
                    && !other.flags.is_trader
            } else {
                !other.flags.is_trader && !other.flags.spy
            };
            if blocked {
                return Err("occupied landing site");
            }
        }
        if layer.any(|other| s.is_at_war(actor, other.owner) && r.unit(other.kind).is_combat()) {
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
        exit_cost: MovementPoints::ZERO,
        next_embarked: b.terrain(to).is_water() && !infrastructure::bridge(r, s, to),
    })
}
