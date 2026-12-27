//! Directional territory access and XP2 forced relocations.
use super::placement;
use crate::modifiers::{EvalContext, has_flag};
use c6_core::{CityId, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, Domain, RuleFlag, UnitClass, UnitDef};
use c6_state::{GameState, PlayerKind, WorldMut};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Territory {
    Friendly,
    Neutral,
    Enemy,
}

/// Diplomatic territory for XP2 combat recovery.
pub(crate) fn territory(s: &GameState, actor: PlayerId, plot: PlotId) -> Territory {
    match s.board().owner(plot) {
        None => Territory::Neutral,
        Some(owner)
            if owner == actor
                || s.suzerain(owner) == Some(actor)
                || s.diplomacy().get(actor, owner).alliance =>
        {
            Territory::Friendly
        }
        Some(_) => Territory::Enemy,
    }
}

fn enforces(r: &CompiledRules, s: &GameState, host: PlayerId) -> bool {
    r.border_civic
        .is_some_and(|civic| s.players().get(host).is_some_and(|p| p.has_civic(civic)))
}

pub(crate) fn influence_pass(
    r: &CompiledRules,
    s: &GameState,
    guest: PlayerId,
    patron: Option<PlayerId>,
) -> bool {
    patron == Some(guest)
        || has_flag(
            r,
            s,
            RuleFlag::CityStateOpenBorders,
            &EvalContext::for_player(guest),
        )
}

/// Enforcement is independent of diplomatic access. Before Early Empire a
/// visitor does not need an agreement, but gets no treaty benefits either.
#[inline]
pub(super) fn can_enter(
    r: &CompiledRules,
    s: &GameState,
    guest: PlayerId,
    host: Option<PlayerId>,
) -> bool {
    let Some(host) = host else {
        return true;
    };
    guest == host
        || s.is_at_war(guest, host)
        || s.diplomacy().has_open_borders(host, guest)
        || !enforces(r, s, host)
        || (s
            .players()
            .get(host)
            .is_some_and(|p| p.kind == PlayerKind::CityState)
            && influence_pass(r, s, guest, s.suzerain(host)))
}

pub(super) fn exempt(def: &UnitDef, s: &GameState, id: UnitId) -> bool {
    s.unit_grants(id)
        .training
        .has(c6_rules::training::Training::ArchaeologistPassage)
        || def.flags.ignores_closed_borders
        || def.flags.is_trader
        || def.flags.spy
}

#[derive(Clone, Copy)]
enum Exclusion {
    Territory(PlayerId),
    Transferred(CityId),
    Flipped(CityId),
    Tile(PlotId),
}
impl Exclusion {
    fn contains(self, s: &GameState, p: PlotId) -> bool {
        match self {
            Self::Territory(owner) => s.board().owner(p) == Some(owner),
            Self::Flipped(city) | Self::Transferred(city) => s.board().city_owner(p) == Some(city),
            Self::Tile(center) => center == p,
        }
    }
}

/// Diplomacy leaves stranded formations where they are. Transfer of a city
/// uses the placement manager's kill-on-failure rule instead.
fn expel(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, zone: Exclusion) {
    let s = w.state();
    let Some(u) = s.units().get(id) else {
        return;
    };
    let location = crate::combat::air::position(r, s, u);
    if !zone.contains(s, location) {
        return;
    }
    let def = r.unit(u.kind);
    if def.domain == Domain::Air {
        if matches!(zone, Exclusion::Tile(_) | Exclusion::Flipped(_))
            && can_enter(r, s, u.owner, s.board().owner(location))
            && !super::zoc::Site::live(r, s, location).defensible
        {
            return;
        }
        crate::combat::air::expel(
            r,
            w,
            id,
            matches!(zone, Exclusion::Transferred(_) | Exclusion::Flipped(_)),
        );
        return;
    }
    if def.flags.spy || def.flags.is_trader {
        return;
    }
    // Validate in formation order. Expulsion on transfer visits the plot's
    // occupants in arrival order and removes just the current unit on failure.
    // Re-evaluate the survivors, even when their old captain was visited last.
    let group = s.escort_group(id);
    let must_leave = !matches!(zone, Exclusion::Flipped(_) | Exclusion::Tile(_))
        && group
            .members()
            .any(|m| !exempt(r.unit(s.units().get(m).unwrap().kind), s, m));
    if !must_leave
        && group
            .members()
            .all(|m| placement::legal_here(r, s, s.units().get(m).unwrap()))
    {
        return;
    }
    let captain = s.units().get(group.first()).unwrap();
    if let Some(dest) = placement::alternate(r, s, captain, |p| must_leave && zone.contains(s, p)) {
        placement::relocate(r, w, id, dest);
    } else if matches!(zone, Exclusion::Transferred(_) | Exclusion::Flipped(_)) {
        w.remove_unit(id);
    }
}

fn visitor(r: &CompiledRules, w: &mut WorldMut<'_>, guest: PlayerId, zone: Exclusion) {
    let Some(p) = w.state().players().get(guest).filter(|p| p.alive) else {
        return;
    };
    // Territorial expulsion never removes units, so roster indices are stable.
    let count = p.units.len();
    let mut aircraft = Vec::new();
    for i in 0..count {
        let unit = w.state().players().get(guest).unwrap().units[i];
        if w.state().flight(unit).is_some() {
            aircraft.push(unit)
        } else {
            expel(r, w, unit, zone)
        }
    }
    for unit in aircraft {
        expel(r, w, unit, zone)
    }
}

pub(crate) fn war_change(r: &CompiledRules, w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    visitor(r, w, a, Exclusion::Territory(b));
    visitor(r, w, b, Exclusion::Territory(a));
}

pub(crate) fn closed(r: &CompiledRules, w: &mut WorldMut<'_>, host: PlayerId, guest: PlayerId) {
    if !w.state().is_at_war(host, guest) && !w.state().diplomacy().has_open_borders(host, guest) {
        visitor(r, w, guest, Exclusion::Territory(host));
    }
}

pub(crate) fn enforce(r: &CompiledRules, w: &mut WorldMut<'_>, host: PlayerId) {
    if !enforces(r, w.state(), host) {
        return;
    }
    for i in 0..w.state().players().slot_count() {
        let guest = PlayerId::from_index(i);
        if !can_enter(r, w.state(), guest, Some(host)) {
            visitor(r, w, guest, Exclusion::Territory(host));
        }
    }
}

pub(crate) fn liberated(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, actor: PlayerId) {
    let c = w.state().cities().get(city).unwrap();
    if w.state().players().get(c.owner).unwrap().kind == PlayerKind::Major {
        closed(r, w, c.owner, actor);
    } else {
        visitor(r, w, actor, Exclusion::Tile(c.plot));
    }
}

pub(crate) fn transferred(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    culture_flip: bool,
) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let zone = if culture_flip {
        Exclusion::Flipped(city)
    } else {
        Exclusion::Transferred(city)
    };
    let mut units: Vec<_> = s
        .units()
        .iter()
        .filter_map(|(id, u)| {
            let p = crate::combat::air::position(r, s, u);
            (u.owner != c.owner && zone.contains(s, p)).then_some((p, s.arrival_order(id), id))
        })
        .collect();
    units.sort_unstable_by_key(|&(p, order, id)| (p.index(), s.flight(id).is_some(), order));
    for (_, _, id) in units {
        expel(r, w, id, zone);
    }
}

/// Maintain a single grant for a city-state even when suzerainty and
/// Gunboat Diplomacy overlap. Only loss of the last grant closes the border.
pub(crate) fn minor(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    host: PlayerId,
    patron: Option<PlayerId>,
) {
    for i in 0..w.state().players().slot_count() {
        let guest = PlayerId::from_index(i);
        let s = w.state();
        if !s
            .players()
            .get(guest)
            .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            continue;
        }
        let grant = !s.is_at_war(guest, host)
            && s.players().get(guest).unwrap().alive
            && influence_pass(r, s, guest, patron);
        if s.diplomacy().has_open_borders(host, guest) != grant {
            w.set_open_borders(host, guest, grant);
            if !grant {
                closed(r, w, host, guest);
            }
        }
    }
}

pub(crate) fn policies(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    for i in 0..w.state().players().slot_count() {
        let host = PlayerId::from_index(i);
        if w.state()
            .players()
            .get(host)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
        {
            minor(r, w, host, w.state().suzerain(host));
        }
    }
    if has_flag(
        r,
        w.state(),
        RuleFlag::BlockRockBands,
        &EvalContext::for_player(actor),
    ) {
        for i in 0..w.state().units().slot_count() {
            let id = UnitId::from_index(i);
            if w.state().units().get(id).is_some_and(|u| {
                u.owner != actor
                    && r.unit(u.kind).promotion_class == UnitClass::RockBand
                    && w.state().board().owner(u.plot) == Some(actor)
            }) && let Some(to) =
                placement::alternate(r, w.state(), w.state().units().get(id).unwrap(), |_| false)
            {
                placement::relocate(r, w, id, to);
            }
        }
    }
}

/// Primary-layer expulsions run before the annexed improvement activates.
/// Process unpaired surface units in arrival order, then aircraft at their
/// actual locations (a deployed fighter may be away from its home base).
pub(crate) fn annexed(r: &CompiledRules, w: &mut WorldMut<'_>, plot: PlotId) {
    let s = w.state();
    let mut occupants: Vec<_> = s
        .units()
        .iter()
        .filter_map(|(id, u)| {
            let def = r.unit(u.kind);
            (def.on_primary_layer() && crate::combat::air::position(r, s, u) == plot)
                .then(|| (def.domain == Domain::Air, s.arrival_order(id), id))
        })
        .collect();
    occupants.sort_unstable();
    for (air, _, id) in occupants {
        let s = w.state();
        let Some(u) = s.units().get(id) else { continue };
        if crate::combat::air::position(r, s, u) != plot {
            continue;
        }
        if air {
            if !placement::valid_at(r, s, u, plot) {
                crate::combat::air::expel(r, w, id, true);
            }
            continue;
        }
        let group = s.escort_group(id);
        // XP2 returns immediately on the first member needing an alternative.
        // The alternative is ranked for this member alone.
        let Some(first) = group
            .members()
            .filter_map(|m| s.units().get(m))
            .find(|m| !placement::valid_at(r, s, m, plot))
        else {
            continue;
        };
        let mut single = *first;
        single.plot = plot;
        single.escort = None;
        let ocean = super::profile::Member::resolve(r, s, first).is_ok_and(|m| m.ocean);
        let Some(to) = placement::alternate(r, s, &single, |p| {
            !ocean && s.board().terrain(p) == c6_rules::Terrain::Ocean
                || super::zoc::Site::live(r, s, p)
                    .guarded(first.owner, |host| s.is_at_war(first.owner, host))
                    .is_some()
        }) else {
            // Failure to find a revealed alternative only kills aircraft.
            continue;
        };
        // Set validates each unit again at the chosen location without
        // searching a second time. A later rejection cannot undo a placement.
        let accepted = group
            .members()
            .take_while(|&m| placement::valid_at(r, s, s.units().get(m).unwrap(), to))
            .count();
        placement::relocate_prefix(r, w, id, to, Some(accepted));
        w.take_waypoints(id);
        w.edit_unit(id, |u| u.standing_order = c6_state::StandingOrder::None);
    }
}
