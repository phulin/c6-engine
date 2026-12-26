//! Opening activation resolves aircraft whose bases are disabled before
//! transferring unclaimed, occupied airstrips to the occupying player.
use super::*;

use c6_rules::Feature;
use c6_state::PlayerKind;

pub(crate) fn validate_strip(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    p: PlotId,
) -> Result<(), &'static str> {
    let b = s.board();
    if b.owner(p).is_some_and(|owner| owner != actor) {
        return Err("airstrip requires own or neutral territory");
    }
    let owner = s.players().get(actor).unwrap();
    if b.natural_wonder(p).is_some()
        || b.resource(p).is_some_and(|k| {
            let resource = r.resource(k);
            resource.reveal_tech.is_none_or(|tech| owner.has_tech(tech))
                && resource
                    .reveal_civic
                    .is_none_or(|civic| owner.has_civic(civic))
        })
    {
        return Err("airstrip site obstructed");
    }
    match b.feature(p) {
        Feature::VolcanicSoil => Ok(()),
        Feature::None if !b.is_hills(p) => Ok(()),
        _ => Err("unsuitable airstrip terrain"),
    }
}

pub(super) fn occupied(r: &CompiledRules, s: &GameState, actor: PlayerId, p: PlotId) -> bool {
    s.players()
        .get(actor)
        .is_some_and(|player| player.kind == PlayerKind::Major)
        && s.units().iter().any(|(_, u)| {
            u.hp > 0
                && s.is_at_war(actor, u.owner)
                && r.unit(u.kind).on_primary_layer()
                && r.unit(u.kind).is_combat()
                && position(r, s, u) == p
        })
}

fn is_strip(r: &CompiledRules, s: &GameState, actor: PlayerId, p: PlotId) -> bool {
    let b = s.board();
    b.improvement_owner(p) == Some(actor)
        && b.improvement(p)
            .is_some_and(|k| r.improvement(k).air_slots > 0)
}

// ReBase and GetReBaseLocations pass the improvement collection index as
// the owned improvement plot ID. Activation checks the actual airstrip.
pub(super) fn blocked_destination(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    base: Base,
    p: PlotId,
) -> bool {
    match base {
        Base::Carrier(_) => false,
        Base::Airstrip(_) => {
            let b = s.board();
            let Some(k) = b.improvement(p) else {
                return true;
            };
            let check = PlotId::new(k.index() as u32);
            check.index() < b.plot_count()
                && b.improvement_owner(check) == Some(actor)
                && occupied(r, s, actor, check)
        }
        _ => occupied(r, s, actor, p),
    }
}

fn destination(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    origin: PlotId,
    exclude: Option<CityId>,
) -> Option<(Base, PlotId)> {
    let player = s.players().get(u.owner)?;

    let current = position(r, s, u);
    let map = s.board().geometry();
    let range = 2 * (crate::movement::allowance(r, s, u, current, false).q8() / 256);
    let attempt = |base| {
        let p = base_slot(r, s, u.owner, base, Some(u.id))?;
        if matches!(base, Base::Airstrip(_)) && s.board().is_improvement_pillaged(p) {
            return None;
        }
        (p != origin
            && map.distance(origin, p) <= range
            && exclude.is_none_or(|c| {
                s.board().city_owner(p) != Some(c) || matches!(base, Base::Carrier(_))
            }))
        .then_some((base, p))
    };
    // The forced relocation path checks the *current* base for an
    // occupying enemy before listing district destinations.
    if !occupied(r, s, u.owner, origin) {
        for (_, d) in s.districts().iter() {
            let base = match r.district(d.kind).role {
                DistrictRole::Center => Base::Center(d.city),
                DistrictRole::Aerodrome => Base::Aerodrome(d.id),
                _ => continue,
            };
            if let Some(found) = attempt(base) {
                return Some(found);
            }
        }
    }
    for &id in &player.units {
        if let Some(found) = attempt(Base::Carrier(id)) {
            return Some(found);
        }
    }
    map.in_radius(origin, range).find_map(|(p, _)| {
        let base = Base::Airstrip(p);
        if !player.visible.contains(p.index())
            || !is_strip(r, s, u.owner, p)
            || blocked_destination(r, s, u.owner, base, p)
        {
            return None;
        }
        attempt(base)
    })
}

fn evacuate(r: &CompiledRules, w: &mut WorldMut<'_>, unit: UnitId, exclude: Option<CityId>) {
    let Some(u) = w.state().units().get(unit) else {
        return;
    };
    if let Some((base, destination)) = destination(r, w.state(), u, u.plot, exclude) {
        super::apply(
            w,
            Plan {
                order: Order::Rebase { unit, base },
                destination,
            },
        );
    } else {
        w.remove_unit(unit);
    }
}

pub(crate) fn evacuate_city(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let s = w.state();
    if s.flights().is_empty() {
        return;
    }
    let Some(c) = s.cities().get(city) else {
        return;
    };
    let mut children = Vec::new();
    for &id in &c.districts {
        let Some(d) = s.districts().get(id) else {
            continue;
        };
        let base = if d.plot == c.plot {
            Base::Center(city)
        } else {
            Base::Aerodrome(id)
        };
        children.extend(
            s.flights()
                .iter()
                .filter(|f| f.base == base)
                .map(|f| f.unit),
        );
    }
    for &p in &c.territory {
        if is_strip(r, s, c.owner, p) {
            children.extend(
                s.flights()
                    .iter()
                    .filter(|f| f.base == Base::Airstrip(p))
                    .map(|f| f.unit),
            );
        }
    }
    for id in children {
        evacuate(r, w, id, Some(city))
    }
}

pub(crate) fn annexed(r: &CompiledRules, w: &mut WorldMut<'_>, plot: PlotId) {
    let s = w.state();
    if s.flights().is_empty() {
        return;
    }
    let owner = s.board().improvement_owner(plot);
    let children: Vec<_> = s
        .flights()
        .iter()
        .filter(|f| {
            f.base == Base::Airstrip(plot)
                && s.units()
                    .get(f.unit)
                    .is_some_and(|u| Some(u.owner) != owner)
        })
        .map(|f| f.unit)
        .collect();
    for id in children {
        evacuate(r, w, id, None)
    }
}

pub(crate) fn opening(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let s = w.state();
    if s.board().outside_improvements().is_empty() && s.flights().is_empty() {
        return;
    }
    let mut disabled = Vec::new();
    for f in s.flights() {
        let Some(u) = s.units().get(f.unit).filter(|u| u.owner == actor) else {
            continue;
        };
        let lost = match f.base {
            Base::Carrier(_) => continue,
            Base::Aerodrome(id) => s.districts().get(id).is_none_or(|d| d.pillaged),
            Base::Airstrip(p) => !is_strip(r, s, actor, p) || s.board().is_improvement_pillaged(p),
            Base::Center(_) => false,
        };
        if lost || occupied(r, s, actor, u.plot) {
            disabled.push((f.base, f.unit))
        }
    }
    disabled.sort_by_key(|&(base, _)| match base {
        Base::Center(id) => (
            0,
            s.cities()
                .get(id)
                .and_then(|c| s.board().district(c.plot))
                .map_or(0, |d| d.index()),
        ),
        Base::Aerodrome(id) => (0, id.index()),
        Base::Airstrip(p) => (
            1,
            s.board()
                .outside_improvements()
                .iter()
                .position(|&q| q == p)
                .unwrap_or(p.index()),
        ),
        Base::Carrier(_) => unreachable!(),
    });
    for (_, id) in disabled {
        evacuate(r, w, id, None)
    }
    let s = w.state();
    let mut captures = Vec::new();
    for &p in s.board().outside_improvements() {
        if !is_strip(r, s, actor, p) || !occupied(r, s, actor, p) {
            continue;
        }
        // Capture uses the final surviving unit on the primary layer.
        let captor = s
            .units()
            .iter()
            .filter(|(_, u)| {
                u.hp > 0 && r.unit(u.kind).on_primary_layer() && position(r, s, u) == p
            })
            .max_by_key(|(id, _)| s.arrival_order(*id))
            .map(|(_, u)| u.owner);
        if let Some(owner) = captor {
            captures.push((p, s.board().improvement(p).unwrap(), owner));
        }
    }
    for (p, kind, owner) in captures {
        w.set_improvement_by(p, kind, Some(owner));
        crate::progression::boosts::improvement(r, w, p, true);
    }
}

/// Aircraft are checked after their carriers. Carrier children return
/// without spending movement. Others rebase from the current patrol hex.
pub(crate) fn expel(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, kill: bool) {
    let s = w.state();
    let Some(u) = s.units().get(id) else { return };
    if let Some(f) = s.flight(id)
        && let Base::Carrier(carrier) = f.base
        && s.units().get(carrier).is_some()
    {
        w.patrol(id, None);
        w.edit_unit(id, |u| u.standing_order = StandingOrder::None);
    } else if let Some((base, destination)) = destination(r, s, u, position(r, s, u), None) {
        super::apply(
            w,
            Plan {
                order: Order::Rebase { unit: id, base },
                destination,
            },
        );
    } else if kill {
        w.remove_unit(id);
    }
}
