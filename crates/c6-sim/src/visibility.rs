//! Fast BitSet-based sight calculation, fog-of-war updates, and first-contact discovery.

use crate::runtime::SimRuntime;
use c6_core::{BitSet, EntityId, PlayerId, PlotId};
use c6_rules::{CompiledRules, Terrain};
use c6_state::{Board, GameState, RememberedPlot, WorldMut};

/// Computes visible tiles from a single observer plot with `sight` radius,
/// honoring Civ VI hill elevation and Woods/Rainforest/Mountain line-of-sight blocking.
fn reveal_from_observer(board: &Board, origin: PlotId, sight: u32, out: &mut BitSet) {
    let geom = board.geometry();
    out.insert(origin.index());
    if sight == 0 {
        return;
    }
    let elevated = board.is_hills(origin);
    // Ring 1 is always visible around an observer.
    let ring1 = geom.neighbors_raw(origin);
    for p in ring1 {
        let Some(p) = p.into_option() else { continue };
        out.insert(p.index());
    }
    if sight == 1 {
        return;
    }
    // For sight >= 2, expand BFS rings up to `sight`, stopping propagation through blockers.
    // A blocker at ring 1 still reveals itself, but blocks tiles behind it unless observer is elevated
    // and blocker is not a mountain (elevated sees over single hills/woods, blocked by woods-on-hills or mountains).
    let mut frontier: Vec<(PlotId, u32)> = Vec::with_capacity(24);
    for p in ring1 {
        let Some(p) = p.into_option() else { continue };
        let blocked = is_los_blocker(board, p, elevated);
        if !blocked {
            frontier.push((p, 1));
        }
    }
    let mut head = 0;
    while head < frontier.len() {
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
            if dist + 1 < sight && !is_los_blocker(board, n, elevated) {
                frontier.push((n, dist + 1));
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
        improvement: b.improvement(plot).unwrap_or(c6_core::ImprovementKind::NONE),
        district_kind,
        wonder: b.wonder(plot).unwrap_or(c6_core::WonderKind::NONE),
    }
}

/// Recompute visibility for `players`, updating remembered tiles and recording first contacts.
pub fn refresh_players(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &mut SimRuntime,
    players: &[PlayerId],
) {
    let plot_count = world.state().board().plot_count();
    if runtime.scratch.sight_buf.len() != plot_count {
        runtime.scratch.sight_buf = BitSet::new(plot_count);
    }

    let mut contacts: Vec<(PlayerId, PlayerId)> = Vec::new();

    for &pid in players {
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

        // Snapshot visible plots & detect new contacts.
        let mut updates: Vec<(PlotId, RememberedPlot)> = Vec::new();
        for plot_idx in runtime.scratch.sight_buf.iter_ones() {
            let plot = PlotId::from_index(plot_idx);
            updates.push((plot, snapshot_plot_for_player(rules, world.state(), pid, plot)));
            if let Some(owner) = world.state().board().owner(plot)
                && owner != pid
                && !world.state().diplomacy().has_met(pid, owner)
            {
                contacts.push((pid, owner));
            }
            for uid in runtime.units_at(plot) {
                if let Some(u) = world.state().units().get(uid)
                    && u.owner != pid
                    && !world.state().diplomacy().has_met(pid, u.owner)
                {
                    contacts.push((pid, u.owner));
                }
            }
        }

        world.update_player_sight(pid, |p, _board| {
            p.visible.clear();
            p.visible.union_with(&runtime.scratch.sight_buf);
            p.discovered.union_with(&runtime.scratch.sight_buf);
            for &(plot, snap) in &updates {
                p.remembered[plot.index()] = snap;
            }
        });
    }

    for (a, b) in contacts {
        world.set_met(a, b);
    }
}

pub fn refresh_all(rules: &CompiledRules, world: &mut WorldMut<'_>, runtime: &mut SimRuntime) {
    let all: Vec<PlayerId> = world
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.alive)
        .map(|(id, _)| id)
        .collect();
    refresh_players(rules, world, runtime, &all);
}
