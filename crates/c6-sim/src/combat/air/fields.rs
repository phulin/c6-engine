//! Opening activation resolves aircraft whose bases are disabled before
//! transferring occupied improvements on unclaimed land to the occupier.
use super::*;

use crate::state::PlayerKind;

mod improvements;

pub(super) fn occupied(r: &CompiledRules, s: &GameState, actor: PlayerId, p: PlotId) -> bool {
    check_occupation(r, s, actor, p, false)
}

// IsOccupiedByEnemy inspects the full primary layer. An order preview
// may only rule out a base using known occupants.
pub(super) fn check_occupation(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    p: PlotId,
    observed: bool,
) -> bool {
    let Some(player) = s
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return false;
    };
    s.units().iter().any(|(_, u)| {
        u.hp > 0
            && s.is_at_war(actor, u.owner)
            && r.unit(u.kind).on_primary_layer()
            && r.unit(u.kind).is_combat()
            && position(r, s, u) == p
            && (!observed || crate::visibility::sees_unit(r, s, player, u))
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
    observed: bool,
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
                && check_occupation(r, s, actor, check, observed)
        }
        _ => check_occupation(r, s, actor, p, observed),
    }
}

#[derive(Clone, Copy)]
enum Loss {
    Transfer(CityId),
    Raze(CityId),
}

impl Loss {
    fn allows(self, state: &GameState, base: Base, plot: PlotId) -> bool {
        // Transfer removes improvements before destroying the city.
        // Razing leaves them available until the purchased plots are cleared.
        let city = match self {
            Self::Transfer(city) => city,
            Self::Raze(_) if matches!(base, Base::Airstrip(_)) => return true,
            Self::Raze(city) => city,
        };
        matches!(base, Base::Carrier(_)) || state.board().city_owner(plot) != Some(city)
    }
}

fn destination(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    origin: PlotId,
    exclude: Option<Loss>,
) -> Option<(Base, PlotId)> {
    let player = s.players().get(u.owner)?;

    destinations(r, s, u, player, origin, exclude, false).next()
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
            destinations(r, s, u, s.players().get(actor).unwrap(), u.plot, None, true)
                .map(|(base, _)| base)
        })
}

fn destinations<'a>(
    r: &'a CompiledRules,
    s: &'a GameState,
    u: &'a Unit,
    player: &'a crate::state::Player,
    origin: PlotId,
    exclude: Option<Loss>,
    observed: bool,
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
            && exclude.is_none_or(|loss| loss.allows(s, base, p)))
        .then_some((base, p))
    };
    // The forced relocation path checks the *current* base for an
    // occupying enemy before listing district destinations.
    let districts = (!check_occupation(r, s, u.owner, origin, observed))
        .then_some(())
        .into_iter()
        .flat_map(move |_| player.districts_in_slot_order())
        .filter_map(move |id| s.districts().get(id))
        .filter_map(move |d| district_base(r, d));
    let carriers = player.units_in_slot_order().map(Base::Carrier);
    let strips = map.neighborhood(origin, range as u16).filter_map(move |p| {
        let base = Base::Airstrip(p);
        (player.visible.contains(p.index())
            && is_strip(r, s, u.owner, p)
            && !blocked_destination(r, s, u.owner, base, p, observed))
        .then_some(base)
    });
    districts.chain(carriers).chain(strips).filter_map(attempt)
}

fn evacuate(r: &CompiledRules, w: &mut WorldMut<'_>, unit: UnitId, exclude: Option<Loss>) {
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
            r,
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

// Snapshot one parent at a time. Arrivals from an earlier base are
// appended after existing children and participate when this base is visited.
fn evacuate_base(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    base: Base,
    exclude: Option<Loss>,
) {
    let s = w.state();
    let children: Vec<_> = s
        .flights()
        .iter()
        .filter(|f| f.base == base && s.units().get(f.unit).is_some_and(|u| u.owner == actor))
        .map(|f| f.unit)
        .collect();
    for id in children {
        evacuate(r, w, id, exclude)
    }
}

pub(super) fn district_base(r: &CompiledRules, d: &crate::state::District) -> Option<Base> {
    match r.district(d.kind).role {
        DistrictRole::Center => Some(Base::Center(d.city)),
        DistrictRole::Aerodrome => Some(Base::Aerodrome(d.id)),
        _ => None,
    }
}

/// The transfer's removed airstrips can still have children. Walk those
/// parents after districts, without offering any removed strip as a target.
pub(crate) fn evacuate_city(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    strips: impl Iterator<Item = PlotId>,
) {
    evacuate_sites(r, w, city, Loss::Transfer(city), strips)
}

pub(crate) fn evacuate_razed_city(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let s = w.state();
    if s.flights().is_empty() {
        return;
    }
    let Some(c) = s.cities().get(city) else {
        return;
    };
    // Razing keeps airstrips available for a relay during district loss.
    let mut strips: Vec<_> = c
        .territory
        .iter()
        .copied()
        .filter(|&p| is_strip(r, s, c.owner, p))
        .collect();
    strips.sort_unstable_by_key(|&p| std::cmp::Reverse(p));
    evacuate_sites(r, w, city, Loss::Raze(city), strips.into_iter())
}

fn evacuate_sites(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    loss: Loss,
    strips: impl Iterator<Item = PlotId>,
) {
    let s = w.state();
    if s.flights().is_empty() {
        return;
    }
    let Some(c) = s.cities().get(city) else {
        return;
    };
    let actor = c.owner;
    let districts: Vec<_> = c
        .districts
        .iter()
        .filter_map(|&id| district_base(r, s.districts().get(id)?))
        .collect();
    for base in districts.into_iter().chain(strips.map(Base::Airstrip)) {
        evacuate_base(r, w, actor, base, Some(loss))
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
    if !s.flights().is_empty() {
        let Some(player) = s.players().get(actor) else {
            return;
        };
        let disabled: Vec<_> = player
            .districts_in_slot_order()
            .filter_map(|id| s.districts().get(id))
            .filter_map(|d| {
                let base = district_base(r, d)?;
                (d.completed && (d.pillaged || occupied(r, s, actor, d.plot))).then_some(base)
            })
            .collect();
        // Lost improvement sites are absent from the live acquisition list.
        let mut detached: Vec<_> = s
            .flights()
            .iter()
            .filter_map(|f| match f.base {
                Base::Airstrip(p)
                    if !is_strip(r, s, actor, p) && s.units().get(f.unit)?.owner == actor =>
                {
                    Some(p)
                }
                _ => None,
            })
            .collect();
        detached.sort_unstable();
        detached.dedup();
        for base in disabled
            .into_iter()
            .chain(detached.into_iter().map(Base::Airstrip))
        {
            evacuate_base(r, w, actor, base, None)
        }
    }
    improvements::opening(r, w, actor);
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
            let base = f.base;
            w.move_formation(id, to);
            w.base_aircraft(id, base);
            crate::movement::placement::finish_placement(r, w, id);
        } else {
            w.base_aircraft(id, f.base);
        }
        crate::movement::orders::clear(w, id, true);
    } else if let Some((base, destination)) = destination(r, s, u, position(r, s, u), None) {
        super::apply(
            r,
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
