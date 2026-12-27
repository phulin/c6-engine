//! Territory, tile and city expulsions use different callbacks and failure
//! rules. They agree on how a formation chooses and applies its alternative.
use super::{exempt, placement};
use crate::{
    combat::air,
    diplomacy::war,
    movement::{orders, profile::Member, zoc::Site},
};
use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, Domain, Terrain};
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
    let mut single = *first;
    single.plot = plot;
    single.escort = None;
    let ocean = Member::resolve(r, s, first).is_ok_and(|m| m.ocean);
    let Some(to) = placement::alternate(r, s, &single, |p| {
        p == plot
            || cause.excludes(r, s, first, p)
            || !ocean && s.board().terrain(p) == Terrain::Ocean
            || Site::live(r, s, p)
                .guarded(first.owner, |host| s.is_at_war(first.owner, host))
                .is_some()
    }) else {
        if cause.lethal() {
            w.remove_unit(id);
        }
        return;
    };
    if aircraft && s.flight(id).is_some() {
        let patrol = (u.plot != to).then_some(to);
        w.patrol(id, patrol);
    } else {
        // Set revalidates each member without the expulsion callback.
        // A later rejection leaves the accepted prefix at its new location.
        let accepted = group
            .members()
            .take_while(|&m| placement::valid_at(r, s, s.units().get(m).unwrap(), to))
            .count();
        placement::relocate_prefix(r, w, id, to, Some(accepted));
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
    let Some(p) = w.state().players().get(guest).filter(|p| p.alive) else {
        return;
    };
    let cause = if policy {
        Cause::Policy
    } else {
        Cause::Territory(host)
    };
    // The roster is stable because diplomacy keeps stranded units.
    for i in 0..p.units.len() {
        let s = w.state();
        let id = s.players().get(guest).unwrap().units[i];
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
