//! Apply the difference between published and final unit footprints. Remove
//! dead units using the sight they actually contributed before the action.
use super::*;
pub(crate) mod geometry;
use c6_state::UnitInstance;
pub(super) mod detection;
mod shared;
mod tribes;
use c6_core::{UnitId, UnitKind};
use geometry::Projection;
pub(crate) use geometry::terrain_at;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    owner: PlayerId,
    pub(super) plot: PlotId,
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
        self.visit_at(r, b, districts, &[], add);
    }
    pub(super) fn visit_at(
        self,
        r: &CompiledRules,
        b: &Board,
        districts: &c6_core::EntityStore<c6_core::DistrictId, c6_state::District>,
        future: &[Delta],
        mut add: impl FnMut(usize, bool),
    ) {
        if self.kind.is_none() {
            return visit_sight(b, self.plot, 1, |i, _| add(i, false));
        }
        unit_sight(
            b,
            self.plot,
            self.range,
            elevation(r, b, districts, self.plot, future),
            self.through,
            r.unit(self.kind),
            |p| terrain_at(b, p, future),
            add,
        );
    }
}

fn spy_source(r: &CompiledRules, owner: PlayerId, plot: PlotId) -> Option<Source> {
    let def = r.units.iter().find(|d| d.flags.spy)?;
    Some(Source {
        owner,
        plot,
        kind: def.kind,
        range: def.sight as u32,
        through: false,
    })
}

pub(super) fn stationed_spies(
    r: &CompiledRules,
    s: &GameState,
    player: &Player,
    mut visit: impl FnMut(UnitInstance, Source),
) {
    for (i, spy) in player.espionage.spies.iter().enumerate() {
        if let Some(agent) = spy.filter(|a| a.on_map())
            && let Some(at) = agent.station
            && let Some(plot) = crate::espionage::post_plot(r, s, at)
            && let Some(src) = spy_source(r, player.id, plot)
        {
            visit(UnitInstance::Spy(i as u16), src);
        }
    }
}
#[derive(Clone, Debug)]
pub(crate) struct Change {
    id: UnitId,
    tribe: Option<c6_core::TribeId>,
    scout: bool,
    claim: Option<(PlotId, PlayerId, PlayerId)>,
    projection: Projection,
    before: Option<Source>,
    after: Option<Source>,
    from: BitMask64,
    to: BitMask64,
}

fn placement_tribe(d: Delta) -> Option<c6_core::TribeId> {
    match d {
        Delta::UnitSpawned { tribe, .. }
        | Delta::UnitMoved { tribe, .. }
        | Delta::UnitRemoved { tribe, .. } => tribe,
        _ => None,
    }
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
            | Delta::TribeFounded { .. }
            | Delta::SightImprovementChanged { .. }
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
        if state
            .placed_sight()
            .iter()
            .any(|p| p.member == UnitInstance::Unit(id))
        {
            return false;
        }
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
            tribe: placement_tribe(d),
            scout: matches!(d, Delta::UnitMoved { scout: true, .. }),
            claim: None,
            projection: Projection::Live,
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

/// UnitMoved looks up the first tribe at each neighboring outpost. A
/// camp may exist before it receives a tribe on barbarian activation.
pub(crate) fn camp_at(s: &GameState, plot: PlotId, future: &[Change]) -> Option<c6_core::TribeId> {
    if !geometry::improvement_before(plot, future)
        .map_or_else(|| s.board().has_camp(plot), |site| site.camp)
    {
        return None;
    }
    let id = crate::world::barbarians::interaction::tribe(s, plot)?;
    (!future
        .iter()
        .any(|c| matches!(c.projection, Projection::TribeFounded(new) if new == id)))
    .then_some(id)
}

/// The next ownership transition records the territory seen now, even
/// if the same player already has first-ring sight from an improvement.
pub(super) fn territory(board: &Board, plot: PlotId, future: &[Change]) -> Option<PlayerId> {
    for change in future {
        if let Some((site, before, _)) = change.claim
            && site == plot
        {
            return before.into_option();
        }
    }
    board.owner(plot)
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
        if ch.id.is_some()
            && let Some(src) = ch.before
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
    if let Some(&unit) = s.units().get(id).filter(|u| u.owner == owner) {
        return Source::resolve(r, s, &c6_state::Unit { plot, ..unit });
    }
    // The modifier evaluator resolves promotion sources by live unit ID.
    // After death or transfer that ID is absent or identifies the new
    // owner's roster. Evaluate the departed promotion grants separately.
    use crate::modifiers::{self, EvalContext};
    use c6_rules::{Channel, ModifierOp, RuleFlag, TargetKind};
    let (kind, promotions) = log.departed_sight(id, owner).expect("departed source");
    let mut ctx = EvalContext::for_player(owner);
    ctx.plot = Some(plot);
    ctx.target_unit_kind = Some(kind);
    let mut extra = modifiers::sum_i32(r, s, TargetKind::Unit, Channel::SightRange, &ctx);
    let mut through = modifiers::has_flag(r, s, RuleFlag::SeeThroughFeatures, &ctx);
    for i in promotions.iter_ones() {
        for m in &r.promotions[i].modifiers {
            match (m.channel, &m.op) {
                (Channel::SightRange, ModifierOp::Add(n))
                    if modifiers::predicate_matches(r, s, &ctx, &m.predicate) =>
                {
                    extra += n
                }
                (_, ModifierOp::SetFlag(RuleFlag::SeeThroughFeatures))
                    if modifiers::predicate_matches(r, s, &ctx, &m.predicate) =>
                {
                    through = true
                }
                _ => {}
            }
        }
    }
    Source {
        owner,
        plot,
        kind,
        range: (i32::from(r.unit(kind).sight) + extra).max(0) as u32,
        through,
    }
}

/// Placement validates against discoveries as of this step, including
/// earlier sources that have already left the map. Defer fog, contacts and
/// discovery rewards to normal ordered publication.
pub(crate) fn placement_discoveries<'a>(
    r: &CompiledRules,
    s: &'a GameState,
    log: &c6_state::DeltaLog,
    observer: PlayerId,
) -> std::borrow::Cow<'a, BitSet> {
    let mut seen = std::borrow::Cow::Borrowed(&s.players().get(observer).unwrap().discovered);
    let mut reveal = |i: usize, _: bool| {
        if !seen.contains(i) {
            seen.to_mut().insert(i);
        }
    };
    let entries = log.pending_sight();
    let mut changed = BitMask64::EMPTY;
    let mut sharing = false;
    let mut geometry = false;
    let b = s.board();
    for (index, &d) in entries.iter().enumerate() {
        let receives = |owner: PlayerId| {
            owner == observer
                || shared::viewers(r, s, owner, &entries[index + 1..]).contains(observer.index())
        };
        match d {
            Delta::UnitMoved {
                id,
                owner,
                to: plot,
                ..
            }
            | Delta::UnitSpawned {
                id, owner, plot, ..
            } if receives(owner) => {
                placement_source(r, s, log, id, owner, plot).visit_at(
                    r,
                    b,
                    s.districts(),
                    &entries[index + 1..],
                    &mut reveal,
                );
            }
            Delta::PlotSightChanged {
                plot,
                owner,
                added: true,
                ..
            } if receives(owner) => {
                visit_sight(b, plot, 1, &mut reveal);
            }
            Delta::SpyPlaced {
                owner,
                to: Some(plot),
                ..
            } if receives(owner) => {
                if let Some(src) = spy_source(r, owner, plot) {
                    src.visit_at(r, b, s.districts(), &entries[index + 1..], &mut reveal);
                }
            }
            Delta::SightChanged { owner } => {
                changed.insert(owner.index());
            }
            Delta::SharedSightChanged { .. } | Delta::AllianceSightChanged { .. } => {
                let Some((donor, viewer, true)) = shared::link(r, s, d) else {
                    continue;
                };
                if viewer != observer {
                    continue;
                }
                for &(i, detected) in &shared::footprint(r, s, log, donor, &entries[index + 1..]) {
                    reveal(i, detected);
                }
            }
            Delta::DiplomacyChanged { .. } => sharing = true,
            Delta::FullRebuild => geometry = true,
            _ => {}
        }
    }
    // A new donor can contribute stationary sources with no placement
    // deltas. Only inspect direct donors of the searching player.
    if sharing || geometry || !changed.is_empty() {
        for (owner, player) in s.players().iter() {
            if player.alive
                && (geometry || changed.contains(owner.index()) || sharing && owner != observer)
                && (owner == observer || shares_with(r, s, owner).contains(observer.index()))
            {
                geometry::at_step(r, s, log, owner, &[], &mut reveal);
                add_rings(s, player, |i, d, _, _, _| reveal(i, d));
            }
        }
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
    detached: &[(usize, PlayerId, PlotId)],
) -> bool {
    let entries = log.pending_sight();
    let mut steps = entries.iter().copied().enumerate().filter(|(_, d)| {
        matches!(
            d,
            Delta::UnitMoved { .. }
                | Delta::UnitSpawned { .. }
                | Delta::UnitRemoved { .. }
                | Delta::PlotSightChanged { .. }
                | Delta::PlotOwnerChanged { .. }
                | Delta::AllianceSightChanged { .. }
                | Delta::SharedSightChanged { .. }
                | Delta::TribeFounded { .. }
                | Delta::SightImprovementChanged { .. }
                | Delta::SightGeometryChanged { .. }
                | Delta::SightOriginChanged { .. }
                | Delta::SpyPlaced { .. }
        )
    });
    let Some(first) = steps.next() else {
        return false;
    };
    // A cold single placement normally takes the full refresh shortcut.
    // Tribal reports need the actual unit and its ordered visibility edges.
    let tribal = !incremental
        && matches!(first.1,
        Delta::UnitMoved { owner, .. } | Delta::UnitSpawned { owner, .. }
        if s.players().get(owner).is_some_and(|p| p.kind == c6_state::PlayerKind::Barbarian));
    // Even a single new link differs from an ordinary placement on
    // surveyed ground. Keep its provenance through publication.
    let grant = shared::link(r, s, first.1).is_some_and(|(_, _, added)| added);
    let live = matches!(first.1, Delta::AllianceSightChanged { blocker: true, .. })
        || !incremental
            && s.players()
                .iter()
                .any(|(_, p)| !p.detection_offsets.is_empty());
    if !live && !tribal && !grant && steps.clone().next().is_none() {
        if let Delta::UnitSpawned { owner, plot, .. }
        | Delta::UnitMoved {
            owner, to: plot, ..
        } = first.1
        {
            rt.scratch.introductions.arrival(owner, plot);
        }
        return false;
    }
    let changes = &mut rt.scratch.sight_changes;
    changes.clear();
    let mut viewers = [None; 64];
    for (index, step) in std::iter::once(first).chain(steps) {
        let (id, owner, from, to) = match step {
            Delta::UnitMoved {
                id,
                owner,
                from,
                to,
                ..
            } => (id, owner, Some(from), Some(to)),
            Delta::UnitSpawned {
                id, owner, plot, ..
            } => (id, owner, None, Some(plot)),
            Delta::UnitRemoved {
                id, owner, plot, ..
            } => (id, owner, Some(plot), None),
            Delta::SpyPlaced {
                owner, from, to, ..
            } => (UnitId::NONE, owner, from, to),
            Delta::TribeFounded { .. }
            | Delta::SightImprovementChanged { .. }
            | Delta::SightGeometryChanged { .. }
            | Delta::SightOriginChanged { .. } => {
                let future = &entries[index + 1..];
                let projection = match step {
                    Delta::TribeFounded { tribe } => Projection::TribeFounded(tribe),
                    Delta::SightImprovementChanged {
                        plot,
                        before,
                        after,
                        constructed,
                    } => Projection::Improvement {
                        plot,
                        before,
                        after,
                        constructed,
                    },
                    Delta::SightGeometryChanged { before, plot } => Projection::Terrain {
                        plot,
                        before,
                        after: terrain_at(s.board(), plot, future),
                    },
                    Delta::SightOriginChanged { before, plot } => Projection::District {
                        plot,
                        before,
                        after: geometry::district_at(s.board(), s.districts(), plot, future),
                    },
                    _ => unreachable!(),
                };
                changes.push(Change {
                    id: UnitId::NONE,
                    tribe: None,
                    scout: false,
                    claim: None,
                    projection,
                    before: None,
                    after: None,
                    from: BitMask64::EMPTY,
                    to: BitMask64::EMPTY,
                });
                continue;
            }
            Delta::PlotSightChanged { plot, owner, added } => (
                UnitId::NONE,
                owner,
                (!added).then_some(plot),
                added.then_some(plot),
            ),
            Delta::PlotOwnerChanged {
                plot,
                before,
                after,
            } => {
                changes.push(Change {
                    id: UnitId::NONE,
                    tribe: None,
                    scout: false,
                    claim: Some((plot, before, after)),
                    projection: Projection::Live,
                    before: None,
                    after: None,
                    from: BitMask64::EMPTY,
                    to: BitMask64::EMPTY,
                });
                continue;
            }
            Delta::SharedSightChanged { .. } | Delta::AllianceSightChanged { .. } => {
                let Some((donor, viewer, added)) = shared::link(r, s, step) else {
                    continue;
                };
                if (s.players().get(donor).is_some_and(|p| p.alive)
                    || matches!(step, Delta::AllianceSightChanged { blocker: true, .. }))
                    && s.players().get(viewer).is_some_and(|p| p.alive)
                {
                    changes.push(shared::transition(
                        r, s, log, donor, viewer, added, index, detached,
                    ));
                }
                viewers[donor.index()] = None;
                continue;
            }
            _ => unreachable!(),
        };
        if !s.players().get(owner).is_some_and(|p| p.alive) {
            continue;
        }
        let member = match step {
            Delta::SpyPlaced { index, .. } => Some(UnitInstance::Spy(index)),
            _ => id.is_some().then_some(UnitInstance::Unit(id)),
        };
        let source = |plot| match member {
            Some(UnitInstance::Spy(_)) => spy_source(r, owner, plot).expect("spy definition"),
            Some(UnitInstance::Unit(id)) => placement_source(r, s, log, id, owner, plot),
            None => Source::ring(owner, plot),
        };
        let before = from.map(|p| {
            if incremental && !changes.iter().any(|ch| ch.id == id) {
                rt.unit_sight[id.index()].expect("validated source")
            } else {
                source(p)
            }
        });
        let mask = *viewers[owner.index()]
            .get_or_insert_with(|| shared::viewers(r, s, owner, &entries[index + 1..]));
        let after = to.map(source);
        changes.push(Change {
            id,
            tribe: placement_tribe(step),
            scout: matches!(step, Delta::UnitMoved { scout: true, .. }),
            claim: None,
            projection: if !incremental && let Some(key) = member {
                geometry::placement(r, s, key, before, after, entries, index)
            } else {
                Projection::Live
            },
            before,
            after,
            from: mask,
            to: mask,
        });
    }
    true
}

/// A restored runtime has no path counts. Start from the final roster and
/// undo each placement in reverse. The published masks still reflect the
/// previous positions. Structural edits are reconciled by refresh_changed.
pub(crate) fn rewind(
    r: &CompiledRules,
    s: &GameState,
    rt: &mut SimRuntime,
    targets: BitMask64,
) -> BitMask64 {
    let mut cold = BitMask64::EMPTY;
    rt.sight_paths
        .resize_with(s.players().slot_count(), Vec::new);
    for i in targets.iter_ones() {
        let Some(p) = s.players().get(PlayerId::from_index(i)).filter(|p| p.alive) else {
            continue;
        };
        let paths = &mut rt.sight_paths[i];
        // Building temporary counts must not make a restored observer look
        // warm. Its visible memories still need the initial full refresh.
        if paths.len() != s.board().plot_count() {
            cold.insert(i);
        }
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
            if let Projection::Shared { retained, .. } = &ch.projection {
                for &(plot, count) in retained {
                    let path = &mut paths[plot.index()];
                    if ch.after.is_some() {
                        path.detected -= count;
                    } else {
                        path.detected += count;
                    }
                }
            }
            if let Some(src) = ch.after {
                ch.visit(src, true, r, s.board(), s.districts(), |j, d| {
                    paths[j].visible -= 1;
                    paths[j].detected -= u32::from(d);
                });
            }
            if let Some(src) = ch.before {
                ch.visit(src, false, r, s.board(), s.districts(), |j, d| {
                    paths[j].visible += 1;
                    paths[j].detected += u32::from(d);
                });
            }
        }
        // A full roster loss (defeat) can already have removed donors
        // with no individual placements to rewind. Refresh settles this
        // shortfall against the surviving sources after publication.
        for &(plot, offset) in &p.detection_offsets {
            let count = &mut paths[plot.index()].detected;
            *count = count.saturating_add_signed(offset);
        }
    }
    cold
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
        if let Projection::Improvement { plot, .. }
        | Projection::Terrain { plot, .. }
        | Projection::District { plot, .. } = ch.projection
        {
            // A viewer can explore the site and leave before construction
            // in this same batch. Replay the report at the construction edge.
            let report = matches!(
                ch.projection,
                Projection::Improvement {
                    constructed: true,
                    ..
                }
            );
            for i in targets.iter_ones() {
                let viewer = PlayerId::from_index(i);
                if world.state().players().get(viewer).is_some_and(|p| {
                    p.alive
                        && (p.visible.contains(plot.index())
                            || (report && p.discovered.contains(plot.index())))
                }) {
                    world.update_player_sight(viewer, |p, _, _| {
                        let m = &mut p.remembered[plot.index()];
                        match ch.projection {
                            Projection::Improvement { after, .. } => after.remember(m),
                            Projection::Terrain { after, .. } => geometry::remembered(m, after),
                            Projection::District { after, .. } => {
                                geometry::remember_district(rules, m, after)
                            }
                            _ => unreachable!(),
                        }
                    });
                    rt.terrain.changed(viewer, plot);
                }
            }
            continue;
        }
        if let Some((plot, _, owner)) = ch.claim {
            // A claim updates ongoing observation without a new ViewPlot.
            // A viewer who leaves before the next step keeps this owner.
            let site = plot.index();
            for i in targets.iter_ones() {
                let viewer = PlayerId::from_index(i);
                if world
                    .state()
                    .players()
                    .get(viewer)
                    .is_some_and(|p| p.alive && p.visible.contains(site))
                {
                    world.update_player_sight(viewer, |p, _, _| {
                        p.remembered[site].owner_slot = owner
                            .into_option()
                            .map_or(RememberedPlot::NONE_OWNER, |id| id.raw() as u8);
                    });
                    rt.terrain.changed(viewer, plot);
                }
            }
            continue;
        }
        if ch.id.is_some() {
            rt.unit_sight[ch.id.index()] = ch.after;
            // leave_tribe already cleared any published report. A scout
            // that spotted a site earlier in this batch kept its assignment
            // until this departure, including across intervening moves.
            if ch.after.is_none()
                && let Some(id) = ch.tribe
                && world.state().tribes()[id.index()].report.is_some()
                && changes[..index]
                    .iter()
                    .any(|prior| prior.id == ch.id && prior.scout)
            {
                world.edit_tribe(id, |t| t.report = None);
            }
        }
        let viewers = BitMask64((ch.from.0 | ch.to.0) & targets.0);
        for i in viewers.iter_ones() {
            let paths = &mut rt.sight_paths[i];
            let mut order = [0usize; 64];
            let mut districts_seen = Vec::new();
            let mut discoveries = super::Discoveries::start(world.state(), PlayerId::from_index(i));
            world.update_player_sight(PlayerId::from_index(i), |p, b, districts| {
                let blocked = matches!(ch.projection, Projection::Shared { blocker: true, .. });
                if let Projection::Shared { retained, .. } = &ch.projection {
                    for &(plot, count) in retained {
                        detection::change(
                            paths,
                            p.detection,
                            p.detection_offsets,
                            plot.index(),
                            count,
                            ch.after.is_some(),
                            blocked,
                        );
                    }
                }
                // Add before removing this unit’s old footprint. Other units
                // can subsequently lose and reacquire visibility.
                if ch.to.contains(i)
                    && let Some(src) = ch.after
                {
                    ch.visit(src, true, rules, b, districts, |i, detected| {
                        order[src.owner.index()] += 1;
                        if detected {
                            detection::change(
                                paths,
                                p.detection,
                                p.detection_offsets,
                                i,
                                1,
                                true,
                                blocked,
                            );
                        }
                        paths[i].visible += 1;
                        if !p.visible.contains(i) {
                            let discovery = discoveries.as_mut().and_then(|found| {
                                found.observe(
                                    |j| p.discovered.contains(j),
                                    b,
                                    i,
                                    true,
                                    (ch.id.is_some() && src.owner == p.id).then_some(ch.id),
                                )
                            });
                            rt.scratch.introductions.view(
                                src.owner,
                                if src.kind.is_some() {
                                    src.plot
                                } else {
                                    PlotId::from_index(i)
                                },
                                i,
                                order[src.owner.index()],
                                discovery,
                            );
                            p.discovered.insert(i);
                            let plot = PlotId::from_index(i);
                            // A link copies the donor's current counts but only
                            // updates resources on newly mapped ground. A later
                            // placement crossing zero sight does update them.
                            if !matches!(ch.projection, Projection::Shared { .. }) {
                                p.surveyed_without_resources.remove(i);
                            }
                            let mut memory = report(rules, b, districts, &p, plot);
                            p.visible.insert(i);
                            // The observer can depart before a later claim.
                            // Persist only the territory seen at this step.
                            memory.owner_slot = territory(b, plot, &changes[index + 1..])
                                .map_or(RememberedPlot::NONE_OWNER, |id| id.raw() as u8);
                            if let Some(t) = changes[index + 1..].iter().find_map(|next| match next
                                .projection
                            {
                                Projection::Terrain {
                                    plot: p, before, ..
                                } if p == plot => Some(before),
                                _ => None,
                            }) {
                                geometry::remembered(&mut memory, t);
                            }
                            if let Some(site) =
                                geometry::improvement_before(plot, &changes[index + 1..])
                            {
                                site.remember(&mut memory);
                            }
                            let mut district = b.district(plot);
                            if let Some(before) =
                                changes[index + 1..]
                                    .iter()
                                    .find_map(|next| match next.projection {
                                        Projection::District {
                                            plot: p, before, ..
                                        } if p == plot => Some(before),
                                        _ => None,
                                    })
                            {
                                geometry::remember_district(rules, &mut memory, before);
                                district = before.map(|d| d.id);
                            }
                            if src.kind.is_some()
                                && src.owner == p.id
                                && let Some(d) = district
                            {
                                districts_seen.push(d);
                            }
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
                    ch.visit(src, false, rules, b, districts, |i, detected| {
                        if detected {
                            detection::change(
                                paths,
                                p.detection,
                                p.detection_offsets,
                                i,
                                1,
                                false,
                                blocked,
                            );
                        }
                        paths[i].visible -= 1;
                        if paths[i].visible == 0 {
                            p.visible.remove(i);
                        }
                    });
                }
            });
            if ch.id.is_some()
                && let Some(src) = ch.after
                && src.owner.index() == i
            {
                tribes::observe(
                    rules,
                    world,
                    ch,
                    src,
                    &changes[index + 1..],
                    &rt.scratch.introductions,
                );
            }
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
            if ch.id.is_some() {
                rt.scratch.introductions.arrival(src.owner, src.plot);
            }
            rt.scratch
                .introductions
                .finish_step(rules, world, &changes[index + 1..]);
            #[cfg(feature = "native-replay")]
            if ch.id.is_some() && ch.before.is_none() {
                rt.scratch
                    .spawn_draws
                    .push((ch.id, world.state().rng().gameplay.call_count()));
            }
        }
    }
}
