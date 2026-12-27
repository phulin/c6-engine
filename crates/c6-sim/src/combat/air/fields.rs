//! Opening activation resolves aircraft whose bases are disabled before
//! transferring occupied improvements on unclaimed land to the occupier.
use super::*;

use c6_state::PlayerKind;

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
pub(crate) fn blocked_destination(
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

    destinations(r, s, u, player, origin, exclude).next()
}

/// GetReBaseLocations lists districts, carriers and visible intact
/// improvements in that order. Explicit ReBase validation separately
/// checks occupation at the receiving district.
pub fn rebase_targets<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    actor: PlayerId,
    unit: UnitId,
) -> impl Iterator<Item = Base> + 'a {
    s.units()
        .get(unit)
        .filter(move |u| {
            u.owner == actor && r.unit(u.kind).domain == Domain::Air && !u.movement.is_zero()
        })
        .into_iter()
        .flat_map(move |u| {
            destinations(r, s, u, s.players().get(actor).unwrap(), u.plot, None)
                .map(|(base, _)| base)
        })
}

fn destinations<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    u: &'a Unit,
    player: &'a c6_state::Player,
    origin: PlotId,
    exclude: Option<CityId>,
) -> impl Iterator<Item = (Base, PlotId)> + 'a {
    let current = position(r, s, u);
    let map = s.board().geometry();
    let range = 2 * (crate::movement::allowance(r, s, u, current, false).q8() / 256);
    let attempt = move |base| {
        let p = base_slot(r, s, u.owner, base, Some(u.id))?;
        if matches!(base, Base::Airstrip(_)) && s.board().is_improvement_pillaged(p) {
            return None;
        }
        ((p != current || s.flight(u.id).is_some_and(|f| f.patrol.is_some()))
            && map.distance(origin, p) <= range
            && exclude.is_none_or(|c| {
                s.board().city_owner(p) != Some(c) || matches!(base, Base::Carrier(_))
            }))
        .then_some((base, p))
    };
    // The forced relocation path checks the *current* base for an
    // occupying enemy before listing district destinations.
    let districts = (!occupied(r, s, u.owner, origin))
        .then_some(())
        .into_iter()
        .flat_map(move |_| player.districts_in_slot_order())
        .filter_map(move |id| s.districts().get(id))
        .filter_map(move |d| match r.district(d.kind).role {
            DistrictRole::Center => Some(Base::Center(d.city)),
            DistrictRole::Aerodrome => Some(Base::Aerodrome(d.id)),
            _ => None,
        });
    let carriers = player.units_in_slot_order().map(Base::Carrier);
    let strips = map.neighborhood(origin, range as u16).filter_map(move |p| {
        let base = Base::Airstrip(p);
        (player.visible.contains(p.index())
            && is_strip(r, s, u.owner, p)
            && !blocked_destination(r, s, u.owner, base, p))
        .then_some(base)
    });
    districts.chain(carriers).chain(strips).filter_map(attempt)
}

fn evacuate(r: &CompiledRules, w: &mut WorldMut<'_>, unit: UnitId, exclude: Option<CityId>) {
    let Some(u) = w.state().units().get(unit) else {
        return;
    };
    let origin = w
        .state()
        .flight(unit)
        .and_then(|f| f.base.plot(w.state()))
        .unwrap_or(u.plot);
    if let Some((base, destination)) = destination(r, w.state(), u, origin, exclude) {
        super::apply(
            w,
            Plan {
                order: Order::Rebase { unit, base },
                destination,
            },
        );
    } else {
        w.delay_unit_death(unit);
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
    // Cities::Destroy visits purchased plots in descending map order.
    let mut strips: Vec<_> = c
        .territory
        .iter()
        .copied()
        .filter(|&p| is_strip(r, s, c.owner, p))
        .collect();
    strips.sort_unstable_by_key(|&p| std::cmp::Reverse(p));
    for p in strips {
        children.extend(
            s.flights()
                .iter()
                .filter(|f| f.base == Base::Airstrip(p))
                .map(|f| f.unit),
        );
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
            Base::Center(id) => disabled_center(s, id),
        };
        if lost || occupied(r, s, actor, f.base.plot(s).unwrap_or(u.plot)) {
            disabled.push((f.base, f.unit))
        }
    }
    let slot = |id| {
        s.players()
            .get(actor)
            .and_then(|p| p.district_slot(id))
            .unwrap_or(usize::MAX)
    };
    disabled.sort_by_key(|&(base, _)| match base {
        Base::Center(id) => (
            0,
            s.cities()
                .get(id)
                .and_then(|c| s.board().district(c.plot))
                .map_or(0, slot),
        ),
        Base::Aerodrome(id) => (0, slot(id)),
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
    // ExecuteImprovementCaptures applies to every stock improvement
    // buildable outside borders. Air slots only govern forced rebasing.
    // Improvements built for a city-state also grant sight, but its
    // tiles never change hands through occupation alone.
    let b = s.board();
    for &p in b.outside_improvements() {
        let Some(kind) = b.improvement(p) else {
            continue;
        };
        if b.improvement_owner(p) != Some(actor)
            || b.city_owner(p).is_some()
            || !r.improvement(kind).neutral_site
            || !occupied(r, s, actor, p)
        {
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
            captures.push((p, kind, owner));
        }
    }
    for (p, kind, owner) in captures {
        w.set_improvement_by(p, kind, Some(owner));
        crate::progression::constructed_improvement(r, w, p);
    }
}

/// Aircraft are checked after their carriers. Carrier children return
/// without spending movement. Others rebase from the current patrol hex.
pub(crate) fn expel(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, kill: bool) {
    let s = w.state();
    let Some(u) = s.units().get(id) else { return };
    if let Some(f) = s.flight(id)
        && let Base::Carrier(carrier) = f.base
        && let Some(parent) = s.units().get(carrier)
    {
        // ExpelFromPlot uses a validated Set for a carrier child. When
        // even its parent is stranded, the child wakes at its own plot.
        let to = parent.plot;
        if crate::movement::placement::valid_at(r, s, u, to) {
            w.patrol(id, None);
            let turns = crate::movement::placement::fortification(r, w.state(), to);
            w.edit_unit(id, |u| u.fortified_turns = turns);
        } else {
            w.base_aircraft(id, f.base);
        }
        crate::movement::orders::clear(w, id, true);
    } else if let Some((base, destination)) = destination(r, s, u, position(r, s, u), None) {
        super::apply(
            w,
            Plan {
                order: Order::Rebase { unit: id, base },
                destination,
            },
        );
    } else if kill {
        w.delay_unit_death(id);
    }
}
