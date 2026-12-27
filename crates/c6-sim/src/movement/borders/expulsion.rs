//! Territory, tile and city expulsions use different callbacks and failure
//! rules. They agree on how a formation chooses and applies its alternative.
use super::{exempt, placement};
use crate::{combat::air, diplomacy::war, movement::orders};
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, Domain};
use c6_state::{GameState, PlayerKind, Unit, WorldMut};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cause {
    Territory(PlayerId),
    Policy,
    Tile,
    Annex,
    Center,
    Return(CityId),
    Flip,
}

impl Cause {
    fn excludes(self, r: &CompiledRules, s: &GameState, u: &Unit, p: PlotId) -> bool {
        if exempt(r.unit(u.kind), s, u.id) {
            return false;
        }
        match self {
            Self::Territory(host) => s.board().owner(p) == Some(host),
            Self::Return(city) => {
                s.board().city_owner(p) == Some(city)
                    && s.board().owner(p).is_some_and(|host| {
                        host != u.owner && !war::teams_friendly(s, u.owner, host)
                    })
            }
            _ => false,
        }
    }

    fn lethal(self) -> bool {
        matches!(self, Self::Center | Self::Return(_) | Self::Flip)
    }
}

/// The territory and single-tile diplomacy routines use direct placement,
/// even for deployed aircraft. Only the plot manager attempts a rebase.
fn check(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, cause: Cause) {
    let s = w.state();
    let Some(u) = s.units().get(id) else { return };
    let plot = air::position(r, s, u);
    let group = s.escort_group(id);
    let Some(first) = group
        .members()
        .filter_map(|m| s.units().get(m))
        .find(|m| cause.excludes(r, s, m, plot) || !placement::valid_at(r, s, m, plot))
    else {
        return;
    };
    let aircraft = r.unit(u.kind).domain == Domain::Air;
    if aircraft && (cause.lethal() || cause == Cause::Annex) {
        air::expel(r, w, id, true);
        return;
    }
    // Rank for the first invalid member alone. An unplaceable member
    // prevents checking the rest, even if the group has a different captain.
    let seen = crate::visibility::units::placement_discoveries(r, w, first.owner);
    let Some(to) = placement::alternate_for_member(r, s, first, plot, &seen, |p| {
        cause.excludes(r, s, first, p)
    }) else {
        if cause.lethal() {
            crate::lifecycle::destroy_unit(r, w, id);
        }
        return;
    };
    if aircraft && let Some(f) = s.flight(id) {
        // ExpelFromTerritory wakes the aircraft, terminating interception
        // without changing its parent. ExpelFromTile keeps the activity.
        if cause == Cause::Tile && f.patrol.is_some() {
            w.patrol(id, Some(to));
        } else {
            let base = f.base;
            w.move_unit(id, to);
            w.base_aircraft(id, base);
        }
        crate::world::activate_site(r, w, to, Some(id));
        let turns = placement::fortification(r, w.state(), to);
        w.edit_unit(id, |u| u.fortified_turns = turns);
    } else {
        placement::place_valid_prefix(r, w, id, to);
    }
    if cause != Cause::Tile {
        orders::clear(w, id, true);
    }
}

pub(super) fn visit(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    guest: PlayerId,
    host: PlayerId,
    policy: bool,
) {
    if !w.state().players().get(guest).is_some_and(|p| p.alive) {
        return;
    };
    let cause = if policy {
        Cause::Policy
    } else {
        Cause::Territory(host)
    };
    // ExpelFromTerritory walks the player's local slots. A replacement
    // in an old slot can claim the nearest exit before an older recruit.
    let mut cursor = 0;
    while let Some((slot, member)) = w
        .state()
        .players()
        .get(guest)
        .unwrap()
        .next_unit_instance(cursor)
    {
        cursor = slot + 1;
        let c6_state::UnitInstance::Unit(id) = member else {
            continue;
        };
        let s = w.state();
        let u = s.units().get(id).unwrap();
        if s.board().owner(air::position(r, s, u)) == Some(host) {
            check(r, w, id, cause);
        }
    }
}

/// ExpelFromTile is a primary-layer snapshot and does not wake its occupants.
pub(super) fn tile(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId, guest: Option<PlayerId>) {
    let s = w.state();
    let mut units: Vec<_> = s
        .units()
        .iter()
        .filter_map(|(id, u)| {
            if air::position(r, s, u) != p || !r.unit(u.kind).on_primary_layer() {
                return None;
            }
            let eligible = guest.map_or_else(
                || {
                    s.board().owner(p) != Some(u.owner)
                        && s.players()
                            .get(u.owner)
                            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                },
                |g| u.owner == g,
            );
            eligible.then(|| (u.owner, s.arrival_order(id), id))
        })
        .collect();
    units.sort_unstable();
    for (_, _, id) in units {
        check(r, w, id, Cause::Tile);
    }
}

/// The lowland handler validates each layer before replacing land with coast.
/// A valid formation stays in place. Only an alternate placement triggers Set,
/// without waking the unit or destroying a stranded group. Spies use the
/// separate city roster and are handled by the district removal path.
pub(crate) fn submerging(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) {
    let mut units = Vec::new();
    for layer in [
        c6_rules::UnitDef::PRIMARY,
        c6_rules::UnitDef::TRADE,
        c6_rules::UnitDef::RELIGIOUS,
    ] {
        let s = w.state();
        units.clear();
        units.extend(s.units().iter().filter_map(|(id, u)| {
            (r.unit(u.kind).layer_mask() == layer && air::position(r, s, u) == p)
                .then(|| (s.arrival_order(id), id))
        }));
        units.sort_unstable();
        for &(_, id) in &units {
            if layer == c6_rules::UnitDef::TRADE {
                placement::trader(w, id);
            } else {
                check(r, w, id, Cause::Tile);
            }
        }
    }
}

fn plots(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    cause: Cause,
    contains: impl Fn(&GameState, PlotId) -> bool,
) {
    let s = w.state();
    // Purchased plots are enumerated in descending map order. Each layer
    // processes unpaired surface units first, then aircraft, in arrival order.
    let mut units: Vec<_> = s
        .units()
        .iter()
        .filter_map(|(id, u)| {
            let p = air::position(r, s, u);
            if !contains(s, p) {
                return None;
            }
            let def = r.unit(u.kind);
            let layer = if def.on_primary_layer() {
                0
            } else if cause == Cause::Annex {
                return None;
            } else if def.flags.is_trader {
                2
            } else if def.flags.spy {
                3
            } else {
                1
            };
            Some((
                std::cmp::Reverse(p),
                layer,
                def.domain == Domain::Air,
                s.arrival_order(id),
                id,
            ))
        })
        .collect();
    units.sort_unstable();
    for (std::cmp::Reverse(p), _, _, _, id) in units {
        let s = w.state();
        if s.units()
            .get(id)
            .is_some_and(|u| air::position(r, s, u) == p)
        {
            check(r, w, id, cause);
        }
    }
}

pub(crate) fn annexed(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) {
    plots(r, w, Cause::Annex, |_, q| p == q);
}

pub(crate) fn center(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) {
    plots(r, w, Cause::Center, |_, q| p == q);
}

pub(crate) fn transferred(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    culture_flip: bool,
) {
    plots(
        r,
        w,
        if culture_flip {
            Cause::Flip
        } else {
            Cause::Return(city)
        },
        |s, q| s.board().city_owner(q) == Some(city),
    );
}
