//! Recruit Partisans resolves in the Neighborhood before spy escape.
mod equipment;

use super::{CompiledRules, GameState, Mission, PlayerKind, Station, WorldMut, district};
use c6_core::{BitSet, MovementPoints, PlayerId, PlotId};
use c6_rules::{DistrictRole, FormationClass, barbarians::RecruitTag};

/// Map areas connect passable land. A short strait may separate two plots
/// even though both are inside the placement radius.
fn land_area(state: &GameState, center: PlotId) -> BitSet {
    let board = state.board();
    let mut area = BitSet::new(board.plot_count());
    let mut open = vec![center];
    area.insert(center.index());
    while let Some(plot) = open.pop() {
        for p in board.geometry().neighbors_raw(plot) {
            if p.is_some() && board.is_passable_land(p) && area.insert(p.index()) {
                open.push(p);
            }
        }
    }
    area
}

/// All rebellion tags use the primary land combat slot. Pre-sort candidates
/// once in alternate placement order and consume one per successful spawn.
fn sites(rules: &CompiledRules, state: &GameState, barbs: PlayerId, center: PlotId) -> Vec<PlotId> {
    let board = state.board();
    let g = board.geometry();
    let Some(observer) = state.players().get(barbs) else {
        return Vec::new();
    };
    let mut occupied = BitSet::new(board.plot_count());
    for (_, unit) in state.units().iter() {
        let def = rules.unit(unit.kind);
        if def.on_primary_layer()
            && (unit.owner != barbs || def.formation == FormationClass::LandCombat)
        {
            occupied.insert(unit.plot.index());
        }
    }
    let area = land_area(state, center);
    let c = g.coord(center);
    let mut ranked = Vec::new();
    for dx in -4i32..=4 {
        for dy in -4i32..=4 {
            if (dx == 0 && dy == 0) || (dx + dy).abs() > 4 {
                continue;
            }
            let y = i32::from(c.y) + dy;
            if !(0..i32::from(g.height())).contains(&y) {
                continue;
            }
            let x = i32::from(c.x) - i32::from(c.y) / 2 + dx + y / 2;
            let x = if g.wrap_x() {
                x.rem_euclid(i32::from(g.width()))
            } else {
                x
            };
            let Some(plot) = g.plot_at(x as u16, y as u16) else {
                continue;
            };
            if plot == center
                || !observer.discovered.contains(plot.index())
                || occupied.contains(plot.index())
                || !board.is_passable_land(plot)
            {
                continue;
            }
            if board
                .district(plot)
                .and_then(|id| state.districts().get(id))
                .is_some_and(|d| {
                    rules.district(d.kind).role == DistrictRole::Center
                        || (d.max_hp > 0 && d.completed && !d.pillaged)
                })
            {
                continue;
            }
            let score = g.distance(center, plot) * if area.contains(plot.index()) { 1 } else { 3 };
            ranked.push((score, dx, dy, plot));
            occupied.insert(plot.index());
        }
    }
    ranked.sort_unstable();
    ranked.into_iter().map(|(_, _, _, p)| p).collect()
}

pub(super) fn spawn(rules: &CompiledRules, world: &mut WorldMut<'_>, station: Station) {
    let s = world.state();
    let Some((barbs, _)) = s
        .players()
        .iter()
        .find(|(_, p)| p.alive && p.kind == PlayerKind::Barbarian)
    else {
        return;
    };
    let Some(host) = s.players().get(station.owner) else {
        return;
    };
    let Some(city) = s.cities().get(station.city) else {
        return;
    };
    let Some(center) = district(rules, s, city.id, Mission::RecruitPartisans)
        .and_then(|id| s.districts().get(id))
        .map(|d| d.plot)
    else {
        return;
    };
    // Unit_RebellionTags in data order. Loyalty is compared before rounding.
    let extra =
        u8::from(city.owner != city.original_owner) + u8::from(city.loyalty_q8() < 50 * 256);
    let forces = [
        (RecruitTag::AntiCavalry, 2 + extra),
        (RecruitTag::Ranged, extra),
    ]
    .map(|(tag, n)| {
        (
            if n > 0 {
                equipment::choose(rules, s, host, tag)
            } else {
                None
            },
            n,
        )
    });
    let mut plots = sites(rules, s, barbs, center).into_iter();
    for (kind, n) in forces {
        let Some(kind) = kind else {
            continue;
        };
        for _ in 0..n {
            let next = plots.next();
            let unit =
                crate::world::spawn_unit(rules, world, barbs, kind, next.unwrap_or(center), None);
            if next.is_some() {
                world.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
            } else {
                // The engine consumes the unit ID even on failed placement.
                world.remove_unit(unit);
            }
        }
    }
}
