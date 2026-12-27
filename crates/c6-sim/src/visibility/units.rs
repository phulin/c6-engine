//! Apply the difference between published and final unit footprints. Remove
//! dead units using the sight they actually contributed before the action.
use super::*;
use c6_core::{UnitId, UnitKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    owner: PlayerId,
    plot: PlotId,
    kind: UnitKind,
    range: u32,
    through: bool,
}

impl Source {
    pub(crate) fn resolve(r: &CompiledRules, s: &GameState, u: &c6_state::Unit) -> Self {
        Self {
            owner: u.owner,
            plot: u.plot,
            kind: u.kind,
            range: sight_range(r, s, u),
            through: through_features(r, s, u),
        }
    }
    pub(crate) fn visit(
        self,
        r: &CompiledRules,
        b: &Board,
        districts: &c6_core::EntityStore<c6_core::DistrictId, c6_state::District>,
        add: impl FnMut(usize, bool),
    ) {
        unit_sight(
            b,
            self.plot,
            self.range,
            elevated(r, b, districts, self.plot),
            self.through,
            r.unit(self.kind),
            add,
        );
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Change {
    id: UnitId,
    before: Option<Source>,
    after: Option<Source>,
    from: BitMask64,
    to: BitMask64,
}

pub(crate) fn plan(
    rules: &CompiledRules,
    state: &GameState,
    rt: &mut SimRuntime,
    targets: BitMask64,
    entries: &[Delta],
) -> bool {
    let changes = &mut rt.scratch.sight_changes;
    changes.clear();
    for &d in entries {
        let (id, spawned) = match d {
            Delta::UnitSpawned { id, .. } => (id, true),
            Delta::UnitRemoved { id, .. } | Delta::UnitMoved { id, .. } => (id, false),
            // Changes that affect blockers or eye height also emit a
            // SightGeometryChanged or SightOriginChanged delta.
            Delta::PlotChanged { .. }
            | Delta::DistrictChanged { .. }
            | Delta::UnitChanged { .. }
            | Delta::OrderChanged { .. }
            | Delta::DiplomaticOpinionChanged { .. }
            | Delta::RaidCooldownChanged { .. }
            | Delta::TribeChanged { .. }
            | Delta::QuestsChanged
            | Delta::ArmyReportsChanged { .. }
            | Delta::TreasuryChanged { .. }
            | Delta::GameplayRngAccessed
            | Delta::IntelligenceChanged
            | Delta::PolicyRngAccessed
            | Delta::MapRngAccessed
            | Delta::PlayerChanged { .. }
            | Delta::CityChanged { .. }
            | Delta::TradeRoutesChanged
            | Delta::TurnChanged
            | Delta::PhaseChanged
            | Delta::CampsChanged => continue,
            _ => return false,
        };
        // Preflight needs only the published source and final owner.
        // Stage expands multiple placements after this check.
        if changes.iter().any(|c| c.id == id) {
            continue;
        }
        let before = if spawned {
            None
        } else {
            let Some(&Some(source)) = rt.unit_sight.get(id.index()) else {
                return false;
            };
            Some(source)
        };
        let after = state
            .units()
            .get(id)
            .map(|u| Source::resolve(rules, state, u));
        let observers = |src: Source| recipients(rules, state, BitMask64::bit(src.owner.index()));
        let from = before.map_or(BitMask64::EMPTY, observers);
        let to = if before.map(|s| s.owner) == after.map(|s| s.owner) {
            from
        } else {
            after.map_or(BitMask64::EMPTY, observers)
        };
        changes.push(Change {
            id,
            before,
            after,
            from,
            to,
        });
    }
    if changes.is_empty() {
        return false;
    }
    for i in targets.iter_ones() {
        let id = PlayerId::from_index(i);
        let Some(p) = state.players().get(id) else {
            return false;
        };
        if !p.alive
            || rt
                .sight_paths
                .get(i)
                .is_none_or(|row| row.len() != state.board().plot_count())
        {
            return false;
        }
        for ch in changes.iter() {
            for (mask, src) in [(ch.from, ch.before), (ch.to, ch.after)] {
                if mask.contains(i)
                    && let Some(src) = src
                    && src.owner != id
                    && (p.kind != c6_state::PlayerKind::Major
                        || !state.players().get(src.owner).is_some_and(|p| p.alive))
                {
                    return false;
                }
            }
        }
    }
    true
}

/// For each moving target the next departure tells us where it is now.
/// A later spawn has no earlier occupant. Include targets that will be
/// removed before the batch is published, even if their slot is gone.
pub(super) fn occupants(
    s: &GameState,
    plot: PlotId,
    future: &[Change],
    mut meet: impl FnMut(PlayerId),
) {
    for (id, u) in s.units().iter() {
        if u.plot == plot && !future.iter().any(|c| c.id == id) {
            meet(u.owner);
        }
    }
    for (index, ch) in future.iter().enumerate() {
        if let Some(src) = ch.before
            && src.plot == plot
            && !future[..index].iter().any(|c| c.id == ch.id)
        {
            meet(src.owner);
        }
    }
}

fn placement_source(
    r: &CompiledRules,
    s: &GameState,
    log: &c6_state::DeltaLog,
    id: UnitId,
    owner: PlayerId,
    plot: PlotId,
) -> Source {
    let mut u = if let Some(u) = s.units().get(id).filter(|u| u.owner == owner) {
        *u
    } else {
        let (kind, promotions) = log.departed_sight(id, owner).expect("departed source");
        let mut u = crate::world::fresh_unit(r, s, owner, kind, plot, None);
        u.id = id;
        u.promotions = promotions;
        u
    };
    u.plot = plot;
    Source::resolve(r, s, &u)
}

/// Set updates map sight before the next placement searches. Include those
/// discoveries without publishing contacts or mutating the observer's fog
/// before the usual command boundary. Spawns have separate initialization.
pub(crate) fn placement_discoveries<'a>(
    r: &CompiledRules,
    w: &'a WorldMut<'_>,
    observer: PlayerId,
) -> std::borrow::Cow<'a, BitSet> {
    let s = w.state();
    let log = w.pending_changes();
    let mut seen = std::borrow::Cow::Borrowed(&s.players().get(observer).unwrap().discovered);
    for &d in log.pending_sight() {
        let Delta::UnitMoved { id, owner, to, .. } = d else {
            continue;
        };
        if owner != observer && !shares_with(r, s, owner).contains(observer.index()) {
            continue;
        }
        let source = placement_source(r, s, log, id, owner, to);
        source.visit(r, s.board(), s.districts(), |i, _| {
            if !seen.contains(i) {
                seen.to_mut().insert(i);
            }
        });
    }
    seen
}

/// Preserve every placement, including transient sources. A lone change
/// needs no replay and can use the usual incremental or rebuild path.
pub(crate) fn stage(
    r: &CompiledRules,
    s: &GameState,
    rt: &mut SimRuntime,
    log: &c6_state::DeltaLog,
    incremental: bool,
) -> bool {
    let mut steps = log.pending_sight().iter().filter_map(|&d| match d {
        Delta::UnitMoved {
            id,
            owner,
            from,
            to,
        } => Some((id, owner, Some(from), Some(to))),
        Delta::UnitSpawned { id, owner, plot } => Some((id, owner, None, Some(plot))),
        Delta::UnitRemoved { id, owner, plot } => Some((id, owner, Some(plot), None)),
        _ => None,
    });
    let Some(first) = steps.next() else {
        return false;
    };
    if steps.clone().next().is_none() {
        if let Some(plot) = first.3 {
            rt.scratch.introductions.arrival(first.1, plot);
        }
        return false;
    }
    let changes = &mut rt.scratch.sight_changes;
    changes.clear();
    for (id, owner, from, to) in std::iter::once(first).chain(steps) {
        if !s.players().get(owner).is_some_and(|p| p.alive) {
            continue;
        }
        let source = |plot| placement_source(r, s, log, id, owner, plot);
        let before = from.map(|p| {
            if incremental && !changes.iter().any(|ch| ch.id == id) {
                rt.unit_sight[id.index()].expect("validated source")
            } else {
                source(p)
            }
        });
        let after = to.map(source);
        let viewers = recipients(r, s, BitMask64::bit(owner.index()));
        changes.push(Change {
            id,
            before,
            after,
            from: viewers,
            to: viewers,
        });
    }
    true
}

/// A restored runtime has no path counts. Start from the final roster and
/// undo each placement in reverse. The published masks still reflect the
/// previous positions. Structural edits are reconciled by refresh_changed.
pub(crate) fn rewind(r: &CompiledRules, s: &GameState, rt: &mut SimRuntime, targets: BitMask64) {
    rt.sight_paths
        .resize_with(s.players().slot_count(), Vec::new);
    for i in targets.iter_ones() {
        let Some(p) = s.players().get(PlayerId::from_index(i)).filter(|p| p.alive) else {
            continue;
        };
        let paths = &mut rt.sight_paths[i];
        paths.resize(s.board().plot_count(), SightCount::default());
        rebuild_paths(
            r,
            s,
            p,
            paths,
            &mut rt.scratch.sight_buf,
            &mut rt.scratch.detection_buf,
            None,
            None,
        );
        for ch in rt.scratch.sight_changes.iter().rev() {
            if !ch.to.contains(i) {
                continue;
            }
            if let Some(src) = ch.after {
                src.visit(r, s.board(), s.districts(), |j, d| {
                    paths[j].visible -= 1;
                    paths[j].detected -= u32::from(d);
                });
            }
            if let Some(src) = ch.before {
                src.visit(r, s.board(), s.districts(), |j, d| {
                    paths[j].visible += 1;
                    paths[j].detected += u32::from(d);
                });
            }
        }
    }
}

pub(crate) fn publish(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    rt: &mut SimRuntime,
    targets: BitMask64,
) {
    let changes = &rt.scratch.sight_changes;
    rt.unit_sight
        .resize(world.state().units().slot_count(), None);
    for (index, ch) in changes.iter().enumerate() {
        rt.unit_sight[ch.id.index()] = ch.after;
        let viewers = BitMask64((ch.from.0 | ch.to.0) & targets.0);
        for i in viewers.iter_ones() {
            let paths = &mut rt.sight_paths[i];
            let mut order = [0usize; 64];
            let mut districts_seen = Vec::new();
            let mut discoveries = super::Discoveries::start(world.state(), PlayerId::from_index(i));
            world.update_player_sight(PlayerId::from_index(i), |p, b, districts| {
                // Add before removing this unit’s old footprint. Other units
                // can subsequently lose and reacquire visibility.
                if ch.to.contains(i)
                    && let Some(src) = ch.after
                {
                    src.visit(rules, b, districts, |i, detected| {
                        order[src.owner.index()] += 1;
                        if detected {
                            paths[i].detected += 1;
                            if paths[i].detected == 1 {
                                p.detection.insert(i);
                            }
                        }
                        paths[i].visible += 1;
                        if !p.visible.contains(i) {
                            let discovery = discoveries.as_mut().and_then(|found| {
                                found.observe(
                                    p.discovered,
                                    b,
                                    i,
                                    true,
                                    (src.owner == p.id).then_some(ch.id),
                                )
                            });
                            rt.scratch.introductions.view(
                                src.owner,
                                src.plot,
                                i,
                                order[src.owner.index()],
                                discovery,
                            );
                            p.visible.insert(i);
                            if src.owner == p.id
                                && let Some(d) = b.district(PlotId::from_index(i))
                            {
                                districts_seen.push(d);
                            }
                            p.discovered.insert(i);
                            let plot = PlotId::from_index(i);
                            let memory = snapshot(rules, b, districts, Some(p.resources), plot);
                            if p.remembered[i] != memory {
                                rt.terrain.changed(p.id, plot);
                                p.remembered[i] = memory;
                            }
                        }
                    });
                }
                if ch.from.contains(i)
                    && let Some(src) = ch.before
                {
                    src.visit(rules, b, districts, |i, detected| {
                        if detected {
                            paths[i].detected -= 1;
                            if paths[i].detected == 0 {
                                p.detection.remove(i);
                            }
                        }
                        paths[i].visible -= 1;
                        if paths[i].visible == 0 {
                            p.visible.remove(i);
                        }
                    });
                }
            });
            rt.scratch.introductions.collect(
                world.state(),
                PlayerId::from_index(i),
                &changes[index + 1..],
            );
            for district in districts_seen {
                crate::combat::history::revealed(rules, world, PlayerId::from_index(i), district);
            }
            if let Some(found) = discoveries {
                found.finish(rules, world, PlayerId::from_index(i));
            }
        }
        if let Some(src) = ch.after {
            rt.scratch.introductions.arrival(src.owner, src.plot);
            rt.scratch.introductions.finish(rules, world, viewers);
        }
    }
}
