//! Forced alternate placement on submergence. Unlike a normal step, this
//! searches revealed locations by distance, without charging movement.
use super::{borders, infrastructure, profile::Member};
use c6_core::EntityId;
use c6_core::{BitSet, MovementPoints, PlotId, UnitId};
use c6_rules::{CompiledRules, Domain};
use c6_state::{GameState, StandingOrder, Unit, WorldMut};

pub(crate) fn evacuate(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) {
    let units: Vec<_> = w
        .state()
        .units()
        .iter()
        .filter_map(|(id, u)| (u.plot == p).then_some(id))
        .collect();
    for id in units {
        let s = w.state();
        let Some(u) = s.units().get(id).filter(|u| u.plot == p) else {
            continue;
        };
        let def = r.unit(u.kind);
        if def.flags.is_trader {
            trader(w, id);
            continue;
        }
        if def.domain == Domain::Air {
            continue;
        }
        if let Some(to) = alternate(r, s, u, |_| false) {
            relocate(r, w, id, to);
        }
    }
}

pub(super) fn relocate(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, to: PlotId) {
    let s = w.state();
    let partner = s.units().get(id).unwrap().escort;
    let water = s.board().terrain(to).is_water() && !infrastructure::bridge(r, s, to);
    w.move_formation(id, to);
    for member in [Some(id), partner].into_iter().flatten() {
        w.edit_unit(member, |u| {
            u.embarked = water && r.unit(u.kind).domain == Domain::Land;
            u.fortified_turns = 0;
            u.standing_order = StandingOrder::None;
        });
    }
}

fn trader(w: &mut WorldMut<'_>, id: UnitId) {
    let s = w.state();
    let active = s
        .trade_routes()
        .iter()
        .find_map(|(key, route)| (route.trader_unit == id).then_some(key));
    if let Some(key) = active {
        w.cancel_trade_route(key);
        return;
    }
    let u = s.units().get(id).unwrap();
    let Some(owner) = s.players().get(u.owner) else {
        return;
    };
    let nearest = owner
        .cities
        .iter()
        .filter_map(|&k| s.cities().get(k))
        .map(|c| c.plot)
        .min_by_key(|&to| s.board().geometry().distance(u.plot, to));
    if let Some(to) = nearest {
        w.move_unit(id, to);
        w.edit_unit(id, |u| {
            u.movement = MovementPoints::ZERO;
            u.embarked = false;
            u.standing_order = StandingOrder::None;
        });
    }
}

/// Return the best revealed alternative. A territory callback can veto
/// a candidate even if the normal border rules would admit the unit.
pub(crate) fn alternate(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    reject: impl Fn(PlotId) -> bool,
) -> Option<PlotId> {
    let b = s.board();
    let g = b.geometry();
    let origin = g.coord(u.plot);
    let owner = s.players().get(u.owner)?;
    let def = r.unit(u.kind);
    let member = Member::resolve(r, s, u).ok()?;
    let escort = u
        .escort
        .and_then(|id| s.units().get(id))
        .and_then(|other| Some((other, Member::resolve(r, s, other).ok()?)));
    let mut area = BitSet::new(b.plot_count());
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
    let mut frontier = vec![seed];
    area.insert(seed.index());
    while let Some(p) = frontier.pop() {
        for next in g
            .neighbors_raw(p)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if b.terrain(next).is_water() == b.terrain(seed).is_water() && area.insert(next.index())
            {
                frontier.push(next);
            }
        }
    }
    let mut best = None;
    let mut score = u32::MAX;
    // The XP2 no-range-limit search is capped at ten hexes. Equal scores
    // keep the first location in axial x-major traversal order.
    for dx in -10_i32..=10 {
        for dy in -10_i32..=10 {
            if (dx + dy).abs() > 10 || dx == 0 && dy == 0 {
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
            let rank = g.distance(p, u.plot) * if area.contains(p.index()) { 1 } else { 3 };
            if rank >= score
                || p == u.plot
                || reject(p)
                || !owner.discovered.contains(p.index())
                || !(b.is_passable_land(p) || b.is_navigable_water(p))
            {
                continue;
            }
            if !admissible(r, s, u, &member, p)
                || escort
                    .as_ref()
                    .is_some_and(|(other, m)| !admissible(r, s, other, m, p))
            {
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
    if b.owner(p)
        .is_some_and(|id| member.blocked_by.contains(id.index()))
        || (!borders::exempt(def) && !borders::can_enter(r, s, u.owner, b.owner(p)))
    {
        return false;
    }
    if member.blocked_district(
        super::zoc::Site::live(r, s, p).guarded(u.owner, |host| s.is_at_war(u.owner, host)),
    ) {
        return false;
    }
    if def.domain == Domain::Land && b.terrain(p).is_water() && !member.can_embark {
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
        if other.plot != p || other.id == u.id {
            return false;
        }
        let occupied = r.unit(other.kind);
        occupied.layer_mask() == def.layer_mask()
            && (other.owner != u.owner
                || occupied.domain == def.domain && occupied.formation == def.formation)
    }) {
        return false;
    }

    true
}

/// Owner changes still require a legal current plot even if no territory
/// callback applies (culture flip, levy or recall).
pub(super) fn legal_here(r: &CompiledRules, s: &GameState, u: &Unit) -> bool {
    Member::resolve(r, s, u).is_ok_and(|m| admissible(r, s, u, &m, u.plot))
}

/// XP2 UnitTeleport collects at most 37 valid ocean plots by increasing
/// radius from the opposite side of the map. The destination need not be seen.
pub(crate) fn teleport(r: &CompiledRules, w: &mut WorldMut<'_>, id: UnitId, plot: PlotId) {
    let s = w.state();
    let b = s.board();
    let Some(u) = s.units().get(id).filter(|u| u.plot == plot) else {
        return;
    };
    if !b.terrain(plot).is_water() || r.unit(u.kind).domain == Domain::Air {
        return;
    }
    // The guard leads an escort regardless of which member issued the order.
    if let Some(other) = u.escort.and_then(|i| s.units().get(i)) {
        use c6_rules::FormationClass::{LandCombat, Naval};
        match (r.unit(u.kind).formation, r.unit(other.kind).formation) {
            (Naval, _)
            | (
                LandCombat,
                c6_rules::FormationClass::Civilian | c6_rules::FormationClass::Support,
            ) => {}
            _ => return,
        }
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
        .filter(|&p| {
            p != plot
                && b.terrain(p) == c6_rules::Terrain::Ocean
                && b.feature(p) == c6_rules::Feature::None
                && b.natural_wonder(p).is_none()
                && admissible(r, s, u, &member, p)
        })
        .take(37)
        .collect();
    if !candidates.is_empty() {
        let to = candidates[w.gameplay_rng().draw_index(candidates.len())];
        relocate(r, w, id, to);
    }
}
