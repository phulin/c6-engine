//! Forced alternate placement. Unlike a normal step, this
//! searches revealed locations by distance, without charging movement.
use super::{borders, infrastructure, profile::Member};
use c6_core::EntityId;
use c6_core::{BitSet, PlotId, UnitId};
use c6_rules::{CompiledRules, Domain};
use c6_state::{GameState, StandingOrder, Unit, WorldMut};

pub(crate) fn fortification(r: &CompiledRules, s: &GameState, to: PlotId) -> u8 {
    defenses(r, s, to, None).1
}

/// Placement::Set processes the improvement before reading the tile's
/// fortification grant. A replacement never inherits the previous counter.
pub(crate) fn finish_placement(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId) {
    let Some(u) = w.state().units().get(id) else {
        return;
    };
    let plot = u.plot;
    crate::world::activate_site(r, w, plot, Some(id));
    let turns = fortification(r, w.state(), plot);
    if w.state()
        .units()
        .get(id)
        .is_some_and(|u| u.fortified_turns != turns)
    {
        w.edit_unit(id, |u| u.fortified_turns = turns);
    }
}

/// Terrain combat and placement use the same precedence. A pillaged
/// improvement gives neither bonus and still masks the building lookup.
pub(crate) fn defenses(
    r: &CompiledRules,
    s: &GameState,
    to: PlotId,
    memory: Option<c6_state::RememberedPlot>,
) -> (i32, u8) {
    let b = s.board();
    let improvement = memory.map_or_else(
        || b.improvement(to),
        |m| m.improvement.is_some().then_some(m.improvement),
    );
    if let Some(k) = improvement {
        if memory.map_or_else(|| b.is_improvement_pillaged(to), |m| m.improvement_pillaged) {
            return (0, 0);
        }
        let d = r.improvement(k);
        return (d.defense_bonus, d.grant_fortification);
    }
    let wonder = memory.map_or_else(|| b.wonder(to), |m| m.wonder.is_some().then_some(m.wonder));
    wonder.map_or((0, 0), |k| {
        let d = r.wonder(k);
        (d.defense_bonus, d.grant_fortification)
    })
}

/// Placement clamps each member before MoveTo debits the formation.
/// A larger destination allowance never restores already spent points.
pub(super) fn change_domain(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, embarked: bool) {
    let u = w.state().units().get(id).unwrap();
    if u.embarked != embarked {
        let cap = super::allowance(r, w.state(), u, u.plot, embarked);
        w.edit_unit(id, |u| {
            u.embarked = embarked;
            u.movement = u.movement.min(cap);
        });
    }
}

pub(crate) fn relocate(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, to: PlotId) {
    relocate_prefix(r, w, id, to, None)
}

pub(crate) fn relocate_prefix(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: UnitId,
    to: PlotId,
    prefix: Option<usize>,
) {
    let count = prefix.unwrap_or(usize::MAX);
    let s = w.state();
    let group = s.escort_group(id);
    let water = s.board().terrain(to).is_water() && !infrastructure::bridge(r, s, to);
    let turns = fortification(r, s, to);
    w.place_formation_prefix(id, to, count);
    for member in group.members().take(count) {
        let u = w.state().units().get(member).unwrap();
        let embarked = water && r.unit(u.kind).domain == Domain::Land;
        change_domain(r, w, member, embarked);
        w.edit_unit(member, |u| {
            if prefix.is_none() {
                u.standing_order = StandingOrder::None;
            } else if u.standing_order == StandingOrder::Fortify && u.is_waiting() {
                // Dispersal preserves the completed sentry activity. Check
                // before the new plot resets the defense counter (Standard
                // seed 46, save 62121 and the next order at 63096).
                u.standing_order = StandingOrder::Sentry;
            }
            u.fortified_turns = turns;
        });
    }
}

/// Rank for a single member. The rest of the formation only enters
/// consideration once the destination has been chosen.
pub(crate) fn alternate_for_member(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    plot: PlotId,
    seen: &BitSet,
    exclude: impl Fn(PlotId) -> bool,
) -> Option<PlotId> {
    let mut single = *u;
    single.plot = plot;
    single.escort = None;
    let m = Member::resolve(r, s, &single).ok()?;
    alternate_within(r, s, &single, &m, 10, seen, |p| p == plot || exclude(p))
}

/// Set checks each member without the alternate search callback. A later
/// rejection leaves the accepted prefix at its new location.
pub(crate) fn place_valid_prefix(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, to: PlotId) {
    let s = w.state();
    let accepted = s
        .escort_group(id)
        .members()
        .take_while(|&m| valid_at(r, s, s.units().get(m).unwrap(), to))
        .count();
    let group = s.escort_group(id);
    relocate_prefix(r, w, id, to, Some(accepted));
    if accepted > 0 {
        crate::world::activate_site(r, w, to, Some(group.first()));
    }
}

/// Trade::Manager::OnCityDestroyed, after route cancellation. A Trader
/// passing through on a route between other cities is left in transit.
pub(crate) fn lost_trade_center(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: c6_core::PlayerId,
    plot: PlotId,
) {
    let Some(player) = w.state().players().get(owner) else {
        return;
    };
    if player.cities.is_empty() {
        return;
    }
    let s = w.state();
    let traders: Vec<_> = player
        .units_in_slot_order()
        .filter(|&id| {
            s.units()
                .get(id)
                .is_some_and(|u| u.plot == plot && r.unit(u.kind).flags.is_trader)
                && !crate::economy::trade::is_active_trader(s, id)
        })
        .collect();
    for id in traders {
        trader(w, id);
    }
}

pub(super) fn trader(w: &mut WorldMut<'_>, id: UnitId) {
    if !cancel_active_trade(w, id) {
        w.relocate_trader(id, None);
    }
}

/// MakeTradeRoute::Deactivate also finishes moves if the alternate
/// placement already put the Trader at home and recall does not move it.
pub(super) fn cancel_active_trade(w: &mut WorldMut<'_>, id: UnitId) -> bool {
    let s = w.state();
    let active = s
        .trade_routes()
        .iter()
        .find_map(|(key, route)| (route.trader_unit == id).then_some(key));
    if let Some(key) = active {
        w.cancel_trade_route(key);
        super::finish_preserving_activity(w, id);
        return true;
    }
    false
}

/// District completion searches for the first obstructing unit, including
/// its original plot. Only that unit participates, even in an escort group.
pub(crate) fn founding_origin(r: &CompiledRules, w: &WorldMut<'_>, u: &Unit) -> Option<PlotId> {
    let s = w.state();
    let member = Member::resolve(r, s, u).ok()?;
    let seen = crate::visibility::units::placement_discoveries(r, s, w.pending_changes(), u.owner);
    alternate_within(r, s, u, &member, 1, &seen, |_| false)
}

/// Initial placement may fall back to a revealed tile within the caller's
/// radius. XP2 caps even an unlimited search at ten hexes.
pub(super) fn alternate_for(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    u: &Unit,
    member: &Member,
    range: i32,
) -> Option<PlotId> {
    alternate_within(
        r,
        s,
        u,
        member,
        range,
        &crate::visibility::units::placement_discoveries(r, s, log, u.owner),
        |p| p == u.plot,
    )
}

pub(crate) fn expel_from_camp(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId) {
    let s = w.state();
    let Some(u) = s.units().get(id) else { return };
    let to = Member::resolve(r, s, u)
        .ok()
        .and_then(|m| alternate_for(r, s, w.pending_changes(), u, &m, 2));
    if let Some(to) = to {
        relocate(r, w, id, to);
        super::finish_preserving_activity(w, id);
    } else {
        crate::lifecycle::destroy_unit(r, w, id);
    }
}

pub(crate) fn recruit_location(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    u: &Unit,
) -> Option<PlotId> {
    let member = Member::resolve(r, s, u).ok()?;
    if initial(r, s, u, &member) {
        return Some(u.plot);
    }
    alternate_for(r, s, log, u, &member, 2)
}

fn alternate_within(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    member: &Member,
    range: i32,
    seen: &BitSet,
    reject: impl Fn(PlotId) -> bool,
) -> Option<PlotId> {
    let b = s.board();
    let g = b.geometry();
    let def = r.unit(u.kind);
    let mut seed = u.plot;
    if def.domain == Domain::Sea && !b.terrain(seed).is_water() {
        // Closest ocean wins even if a lake is nearer.
        let range = g.width().max(g.height()).div_ceil(2);
        let mut water = g
            .neighborhood(seed, range)
            .skip(1)
            .filter(|&p| b.terrain(p).is_water());
        if let Some(first) = water.next() {
            seed = if b.feature(first) == c6_rules::Feature::Lake {
                water
                    .find(|&p| b.feature(p) != c6_rules::Feature::Lake)
                    .unwrap_or(first)
            } else {
                first
            };
        }
    }
    // Map::Area::Builder separates mountains and ice from traversable
    // tiles even when their land/water domain agrees.
    let area = super::exploration::area(b, seed);
    search_for(
        r,
        s,
        (u, member),
        range,
        seen,
        |p| area.contains(p.index()),
        reject,
    )
}

/// FindAlternateLocation keeps the first tie in axial x-major order. During
/// setup visibility is local to the units already placed for the current seat.
pub(crate) fn search(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    range: i32,
    seen: &BitSet,
    preferred: impl Fn(PlotId) -> bool,
    reject: impl Fn(PlotId) -> bool,
) -> Option<PlotId> {
    let member = Member::resolve(r, s, u).ok()?;
    search_for(r, s, (u, &member), range, seen, preferred, reject)
}

fn search_for(
    r: &CompiledRules,
    s: &GameState,
    (u, member): (&Unit, &Member),
    range: i32,
    seen: &BitSet,
    preferred: impl Fn(PlotId) -> bool,
    reject: impl Fn(PlotId) -> bool,
) -> Option<PlotId> {
    let b = s.board();
    let g = b.geometry();
    ranked(g, u.plot, range, preferred, |p| {
        !reject(p)
            && seen.contains(p.index())
            && (b.is_passable_land(p) || b.is_navigable_water(p))
            && admissible(r, s, u, member, p)
            // VALIDATE_NO_DEFENSIBLE_DISTRICTS applies to otherwise
            // permitted civilians too. Traders and spies bypass this test.
            && (member.district_access || super::zoc::Site::live(r, s, p)
                .guarded(u.owner, |host| s.is_at_war(u.owner, host)) != Some(true))
    })
}

/// Common axial tie order and out-of-area penalty for alternate placement.
pub(super) fn ranked(
    g: &c6_core::HexGeometry,
    center: PlotId,
    range: i32,
    preferred: impl Fn(PlotId) -> bool,
    accept: impl Fn(PlotId) -> bool,
) -> Option<PlotId> {
    let origin = g.coord(center);
    let mut best = None;
    let mut score = u32::MAX;
    for dx in -range..=range {
        for dy in -range..=range {
            if (dx + dy).abs() > range {
                continue;
            }
            let y = i32::from(origin.y) + dy;
            if !(0..i32::from(g.height())).contains(&y) {
                continue;
            }
            let mut x = i32::from(origin.x) - i32::from(origin.y) / 2 + dx + y / 2;
            if g.wrap_x() {
                x = x.rem_euclid(i32::from(g.width()));
            }
            let Some(p) = g.plot_at(x as u16, y as u16) else {
                continue;
            };
            let rank = g.distance(p, center) * if preferred(p) { 1 } else { 3 };
            if rank >= score || !accept(p) {
                continue;
            }
            score = rank;
            best = Some(p);
        }
    }
    best
}

pub(super) fn permitted(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    member: &Member,
    p: PlotId,
) -> bool {
    let b = s.board();
    let def = r.unit(u.kind);
    if (!member.ocean && b.terrain(p) == c6_rules::Terrain::Ocean)
        || (def.flags.spy && b.district(p).is_none())
    {
        return false;
    }
    if b.owner(p)
        .is_some_and(|id| member.blocked_by.contains(id.index()))
        || (!borders::exempt(def, s, u.id) && !borders::can_enter(r, s, u.owner, b.owner(p)))
    {
        return false;
    }
    if member.blocked_district(
        super::zoc::Site::live(r, s, p).guarded(u.owner, |host| s.is_at_war(u.owner, host)),
    ) {
        return false;
    }
    if def.domain == Domain::Land
        && b.terrain(p).is_water()
        && !member.can_embark
        && !infrastructure::bridge(r, s, p)
    {
        return false;
    }
    if def.domain == Domain::Sea
        && !b.terrain(p).is_water()
        && !infrastructure::dual_domain(r, s, p)
    {
        return false;
    }
    true
}

fn admissible(r: &CompiledRules, s: &GameState, u: &Unit, member: &Member, p: PlotId) -> bool {
    if !permitted(r, s, u, member, p) {
        return false;
    }
    let def = r.unit(u.kind);
    if s.units().iter().any(|(_, other)| {
        if other.id == u.id || crate::combat::air::position(r, s, other) != p {
            return false;
        }
        let occupied = r.unit(other.kind);
        occupied.layer_mask() == def.layer_mask()
            && (other.owner != u.owner || occupied.shares_stack_slot(def))
    }) {
        return false;
    }

    true
}

/// A fresh unit has no map layer yet. IsValidLocation checks its domain,
/// terrain and diplomatic access but cannot see defenders on another layer.
pub(super) fn initial(r: &CompiledRules, s: &GameState, u: &Unit, member: &Member) -> bool {
    let b = s.board();
    (b.is_passable_land(u.plot) || b.is_navigable_water(u.plot))
        && permitted(r, s, u, member, u.plot)
}

/// Direct placement checks the terrain and foreign defenders. Only the
/// alternative search additionally excludes same-class friendly occupants.
pub(crate) fn valid_at(r: &CompiledRules, s: &GameState, u: &Unit, p: PlotId) -> bool {
    let b = s.board();
    if !(b.is_passable_land(p) || b.is_navigable_water(p)) {
        return false;
    }
    let Ok(m) = Member::resolve(r, s, u) else {
        return false;
    };
    permitted(r, s, u, &m, p)
        && !s.units().iter().any(|(_, v)| {
            v.owner != u.owner
                && crate::combat::air::position(r, s, v) == p
                && !r.unit(v.kind).flags.spy
                && r.unit(v.kind).layer_mask() == r.unit(u.kind).layer_mask()
        })
}

/// XP2 UnitTeleport collects at most 37 valid ocean plots by increasing
/// radius from the opposite side of the map. The destination need not be seen.
pub(crate) fn queue_teleport(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, plot: PlotId) {
    let s = w.state();
    let b = s.board();
    let Some(u) = s.units().get(id).filter(|u| u.plot == plot) else {
        return;
    };
    if !b.terrain(plot).is_water() || r.unit(u.kind).domain == Domain::Air {
        return;
    }
    // UnitTeleport selects formation member zero, regardless of which
    // member issued the order or how many combat units are present.
    if s.escort_group(id).first() != id {
        return;
    }
    let Ok(member) = Member::resolve(r, s, u) else {
        return;
    };
    let g = b.geometry();
    let c = g.coord(plot);
    let shift = |x: u16, n: u16| ((u32::from(x) + u32::from(n / 2)) % u32::from(n)) as u16;
    let center = g
        .plot_at(shift(c.x, g.width()), shift(c.y, g.height()))
        .unwrap();
    let range = (g.width().max(g.height()) / 2).min(9999);
    let candidates: Vec<_> = g
        .neighborhood(center, range)
        .filter(|&p| teleport_exit(r, s, u, &member, p))
        .take(37)
        .collect();
    if !candidates.is_empty() {
        let to = candidates[w.gameplay_rng().draw_index(candidates.len())];
        w.append_teleport(id, to);
    }
}

fn teleport_exit(r: &CompiledRules, s: &GameState, u: &Unit, member: &Member, p: PlotId) -> bool {
    let b = s.board();
    p != u.plot
        && b.terrain(u.plot).is_water()
        && b.terrain(p) == c6_rules::Terrain::Ocean
        && b.feature(p) == c6_rules::Feature::None
        && b.natural_wonder(p).is_none()
        && admissible(r, s, u, member, p)
}

pub(crate) fn can_teleport(r: &CompiledRules, s: &GameState, u: &Unit, p: PlotId) -> bool {
    Member::resolve(r, s, u).is_ok_and(|m| teleport_exit(r, s, u, &m, p))
}

/// A forced retreat needs both a legal location for the intact formation
/// and a path. TestMoveTo permits a path that starts next turn.
pub(crate) fn retreat(
    r: &CompiledRules,
    s: &GameState,
    rt: &crate::SimRuntime,
    u: &Unit,
    candidates: [PlotId; 3],
) -> Option<PlotId> {
    use super::{NavView, search};
    let mut nav = Default::default();
    let mut paths = Default::default();
    candidates
        .into_iter()
        .filter_map(PlotId::into_option)
        .find(|&p| {
            s.escort_group(u.id).members().all(|id| {
                let unit = s.units().get(id).unwrap();
                Member::resolve(r, s, unit).is_ok_and(|m| admissible(r, s, unit, &m, p))
            }) && search::run::<false>(
                r,
                s,
                rt,
                &mut nav,
                &mut paths,
                u,
                NavView::Actual,
                search::Target::Plot(p),
                usize::MAX,
            )
        })
}
