//! Zero-allocation BitSet sight calculation, fog-of-war updates, and first-contact discovery.

use crate::runtime::SimRuntime;
use c6_core::{BitMask64, BitSet, EntityId, PlayerId, PlotId};
use c6_rules::{CompiledRules, Terrain};
use c6_state::{Board, GameState, RememberedPlot, WorldMut};

/// Computes visible tiles from a single observer plot with `sight` radius,
/// honoring Civ VI hill elevation and Woods/Rainforest/Mountain line-of-sight blocking.
/// Stack-allocated frontier: zero heap allocations.
fn reveal_from_observer(board: &Board, origin: PlotId, sight: u32, out: &mut BitSet) {
    let geom = board.geometry();
    out.insert(origin.index());
    if sight == 0 {
        return;
    }
    let elevated = board.is_hills(origin);
    let ring1 = geom.neighbors_raw(origin);
    for p in ring1 {
        let Some(p) = p.into_option() else { continue };
        out.insert(p.index());
    }
    if sight == 1 {
        return;
    }
    // With range two, every neighbor of a transparent adjacent plot is
    // reachable. Re-inserting the center and ring one is idempotent and
    // avoids a wrapped hex distance computation for each edge.
    if sight == 2 {
        for p in ring1.into_iter().filter_map(PlotId::into_option) {
            if !is_los_blocker(board, p, elevated) {
                for n in geom
                    .neighbors_raw(p)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                {
                    out.insert(n.index());
                }
            }
        }
        return;
    }
    let mut frontier = [(PlotId::NONE, 0u32); 64];
    let mut head = 0usize;
    let mut tail = 0usize;

    for p in ring1 {
        let Some(p) = p.into_option() else { continue };
        if !is_los_blocker(board, p, elevated) {
            frontier[tail] = (p, 1);
            tail += 1;
        }
    }
    while head < tail {
        let (cur, dist) = frontier[head];
        head += 1;
        if dist >= sight {
            continue;
        }
        for n in geom.neighbors_raw(cur) {
            let Some(n) = n.into_option() else { continue };
            if geom.distance(origin, n) <= dist {
                continue;
            }
            out.insert(n.index());
            if dist + 1 < sight && tail < frontier.len() && !is_los_blocker(board, n, elevated) {
                frontier[tail] = (n, dist + 1);
                tail += 1;
            }
        }
    }
}

#[inline]
fn is_los_blocker(board: &Board, plot: PlotId, observer_elevated: bool) -> bool {
    let t = board.terrain(plot);
    if t == Terrain::Mountain {
        return true;
    }
    let hill = board.is_hills(plot);
    let forest = board.feature(plot).blocks_sight();
    if observer_elevated {
        hill && forest
    } else {
        hill || forest
    }
}

/// Snapshot a live plot into a compact 12-byte `RememberedPlot` with strategic
/// resources redacted if `player` hasn't unlocked their reveal tech.
#[inline]
pub fn snapshot_plot_for_player(
    rules: &CompiledRules,
    state: &GameState,
    player_id: PlayerId,
    plot: PlotId,
) -> RememberedPlot {
    let b = state.board();
    let p = state.players().get(player_id);
    let mut resource = b.resource(plot).unwrap_or(c6_core::ResourceKind::NONE);
    if resource.is_some()
        && let Some(reveal) = rules.resource(resource).reveal_tech
        && !p.is_some_and(|pl| pl.has_tech(reveal))
    {
        resource = c6_core::ResourceKind::NONE;
    }
    let district_kind = b
        .district(plot)
        .and_then(|did| state.districts().get(did))
        .map_or(c6_core::DistrictKind::NONE, |d| d.kind);
    let owner_slot = b
        .owner(plot)
        .map_or(RememberedPlot::NONE_OWNER, |o| o.raw() as u8);
    RememberedPlot {
        terrain: b.terrain(plot),
        feature: b.feature(plot),
        hills: b.is_hills(plot),
        improvement_pillaged: b.is_improvement_pillaged(plot),
        route: b.route(plot),
        owner_slot,
        resource,
        improvement: b
            .improvement(plot)
            .unwrap_or(c6_core::ImprovementKind::NONE),
        district_kind,
        wonder: b.wonder(plot).unwrap_or(c6_core::WonderKind::NONE),
    }
}

/// Recompute visibility for all players set in `player_mask`. Zero heap allocations per call.
pub fn refresh_player_mask(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &mut SimRuntime,
    player_mask: BitMask64,
) {
    if player_mask.is_empty() {
        return;
    }
    let plot_count = world.state().board().plot_count();
    if runtime.scratch.sight_buf.len() != plot_count {
        runtime.scratch.sight_buf = BitSet::new(plot_count);
    }
    runtime.scratch.contacts.clear();

    for p_idx in player_mask.iter_ones() {
        let pid = PlayerId::from_index(p_idx);
        let Some(player) = world.state().players().get(pid) else {
            continue;
        };
        if !player.alive {
            continue;
        }
        runtime.scratch.sight_buf.clear();
        let board = world.state().board();

        // 1. Owned units.
        for &uid in &player.units {
            if let Some(u) = world.state().units().get(uid) {
                let sight = rules.unit(u.kind).sight as u32;
                reveal_from_observer(board, u.plot, sight, &mut runtime.scratch.sight_buf);
            }
        }
        // 2. Owned cities (territory + ring-1 around owned plots).
        for &cid in &player.cities {
            if let Some(c) = world.state().cities().get(cid) {
                for &tp in &c.territory {
                    runtime.scratch.sight_buf.insert(tp.index());
                    for n in board.geometry().neighbors_raw(tp) {
                        if let Some(n) = n.into_option() {
                            runtime.scratch.sight_buf.insert(n.index());
                        }
                    }
                }
            }
        }

        // Detect first contacts across currently visible tiles into a single 64-bit mask.
        let met_mask = world.state().diplomacy().met_mask(pid);
        let mut new_contacts = BitMask64::EMPTY;
        let mut known = met_mask;
        known.insert(pid.index());
        if (known.count() as usize) < world.state().players().slot_count() {
            for plot_idx in runtime.scratch.sight_buf.iter_ones() {
                let plot = PlotId::from_index(plot_idx);
                if let Some(owner) = world.state().board().owner(plot)
                    && owner != pid
                    && !met_mask.contains(owner.index())
                {
                    new_contacts.insert(owner.index());
                }
                for uid in runtime.units_at(plot) {
                    if let Some(u) = world.state().units().get(uid)
                        && u.owner != pid
                        && !met_mask.contains(u.owner.index())
                    {
                        new_contacts.insert(u.owner.index());
                    }
                }
            }
        }
        for other_idx in new_contacts.iter_ones() {
            runtime
                .scratch
                .contacts
                .push((pid, PlayerId::from_index(other_idx)));
        }

        // Update player's visible, discovered, and remembered plots in-place (ZERO heap allocations).
        let sight_buf = &runtime.scratch.sight_buf;
        world.update_player_sight(pid, |p, b, districts| {
            p.visible.clear();
            p.visible.union_with(sight_buf);
            p.discovered.union_with(sight_buf);
            for plot_idx in sight_buf.iter_ones() {
                let plot = PlotId::from_index(plot_idx);
                let mut resource = b.resource(plot).unwrap_or(c6_core::ResourceKind::NONE);
                if resource.is_some()
                    && let Some(reveal) = rules.resource(resource).reveal_tech
                    && !p.has_tech(reveal)
                {
                    resource = c6_core::ResourceKind::NONE;
                }
                let district_kind = b
                    .district(plot)
                    .and_then(|did| districts.get(did))
                    .map_or(c6_core::DistrictKind::NONE, |d| d.kind);
                let owner_slot = b
                    .owner(plot)
                    .map_or(RememberedPlot::NONE_OWNER, |o| o.raw() as u8);
                p.remembered[plot_idx] = RememberedPlot {
                    terrain: b.terrain(plot),
                    feature: b.feature(plot),
                    hills: b.is_hills(plot),
                    improvement_pillaged: b.is_improvement_pillaged(plot),
                    route: b.route(plot),
                    owner_slot,
                    resource,
                    improvement: b
                        .improvement(plot)
                        .unwrap_or(c6_core::ImprovementKind::NONE),
                    district_kind,
                    wonder: b.wonder(plot).unwrap_or(c6_core::WonderKind::NONE),
                };
            }
        });
    }

    let n_contacts = runtime.scratch.contacts.len();
    for i in 0..n_contacts {
        let (a, b) = runtime.scratch.contacts[i];
        world.set_met(a, b);
    }
}

pub fn refresh_all(rules: &CompiledRules, world: &mut WorldMut<'_>, runtime: &mut SimRuntime) {
    let mut mask = BitMask64::EMPTY;
    for (id, p) in world.state().players().iter() {
        if p.alive {
            mask.insert(id.index());
        }
    }
    refresh_player_mask(rules, world, runtime, mask);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tile_sight_matches_distance_and_blockers_including_map_edges() {
        let sim = crate::Simulator::new_stock(crate::MatchConfig::default());
        let board = sim.state().board();
        let geometry = board.geometry();
        let mut actual = BitSet::new(board.plot_count());
        let mut expected = actual.clone();
        for i in 0..board.plot_count() {
            let origin = PlotId::from_index(i);
            actual.clear();
            expected.clear();
            reveal_from_observer(board, origin, 2, &mut actual);
            expected.insert(i);
            for p in geometry
                .neighbors_raw(origin)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                expected.insert(p.index());
                if !is_los_blocker(board, p, board.is_hills(origin)) {
                    for n in geometry
                        .neighbors_raw(p)
                        .into_iter()
                        .filter_map(PlotId::into_option)
                    {
                        if geometry.distance(origin, n) == 2 {
                            expected.insert(n.index());
                        }
                    }
                }
            }
            assert_eq!(actual, expected, "sight from {origin:?}");
        }
    }
}
