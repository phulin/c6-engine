//! Update one sight source at a time, while its surroundings are live.
use super::*;
pub(crate) mod geometry;
use crate::state::UnitInstance;
pub(super) mod detection;
mod shared;
mod tribes;
use c6_core::UnitKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Source {
    owner: PlayerId,
    pub(super) plot: PlotId,
    kind: UnitKind,
    range: u32,
    through: bool,
}

impl Source {
    pub(crate) fn resolve(s: &GameState, u: &crate::state::Unit) -> Self {
        Self {
            owner: u.owner,
            plot: u.plot,
            kind: u.kind,
            range: sight_range(s, u),
            through: through_features(s, u),
        }
    }
    pub(crate) fn visit(
        self,
        r: &CompiledRules,
        b: &Board,
        districts: &c6_core::EntityStore<c6_core::DistrictId, crate::state::District>,
        mut add: impl FnMut(usize, bool),
    ) {
        if self.kind.is_none() {
            return visit_sight(b, self.plot, 1, |i, _| add(i, false));
        }
        unit_sight(
            b,
            self.plot,
            self.range,
            elevation(r, b, districts, self.plot),
            self.through,
            r.unit(self.kind),
            |p| crate::state::reports::SightTerrain::read(b, p),
            add,
        );
    }
}

fn spy_source(s: &GameState, owner: PlayerId, plot: PlotId) -> Source {
    // A stationed spy receives the owner's unit sight modifiers too.
    let spy = crate::world::fresh_unit(s, owner, c6_core::UnitKind::Spy, plot, None);
    Source::resolve(s, &spy)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Footprint {
    pub(super) source: Source,
    pub(super) plots: Vec<(PlotId, bool)>,
}

impl Footprint {
    fn place(w: &mut WorldMut, source: Source) -> Self {
        let mut plots = std::mem::take(&mut w.runtime_mut().scratch.sight_plots);
        plots.clear();
        source.visit(w.rules(), w.board(), w.state().districts(), |i, d| {
            plots.push((PlotId::from_index(i), d))
        });
        Self { source, plots }
    }
}

struct Shared {
    retained: Vec<(PlotId, u32)>,
    blocker: bool,
}

#[derive(Default)]
struct Change {
    member: Option<UnitInstance>,
    tribe: Option<c6_core::TribeId>,
    scout: bool,
    shared: Option<Shared>,
    before: Option<Footprint>,
    after: Option<Footprint>,
}

fn viewers(w: &WorldMut, owner: PlayerId) -> BitMask64 {
    if !w.players().get(owner).is_some_and(|p| p.alive) {
        return BitMask64::EMPTY;
    }
    let mut targets = recipients(w.state(), BitMask64::bit(owner.index()));
    if w.players()
        .get(owner)
        .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
    {
        if let Some(next) = w.state().suzerain(owner) {
            targets.remove(next.index());
        }
        if let Some(current) = w.sight_patron(owner)
            && w.state().diplomacy().get(owner, current).sight_blockers == 0
        {
            targets.insert(current.index());
        }
    }
    targets
}
pub(crate) fn unit(w: &mut WorldMut, u: crate::state::Unit, arrive: bool, scout: bool) {
    let id = u.id;
    let n = w.units().slot_count();
    let index = &mut w.runtime_mut().unit_sight.units;
    index.resize(n, None);
    let before = index[id.index()].take();
    if before.is_some() {
        w.forget_placed_sight(u.owner, UnitInstance::Unit(id));
    }
    let after = arrive.then(|| Footprint::place(w, Source::resolve(w.state(), &u)));
    let targets = viewers(w, u.owner);
    apply(
        w,
        Change {
            member: Some(UnitInstance::Unit(id)),
            tribe: u.tribe,
            scout,
            shared: None,
            before,
            after,
        },
        targets,
    );
}

pub(crate) fn spy(w: &mut WorldMut, owner: PlayerId, index: u16, to: Option<PlotId>) {
    let key = UnitInstance::Spy(index);
    let before = w.runtime_mut().unit_sight.spy_slot(owner, index).take();
    if before.is_some() {
        w.forget_placed_sight(owner, key);
    }
    let after = to
        .map(|p| spy_source(w.state(), owner, p))
        .map(|src| Footprint::place(w, src));
    let targets = viewers(w, owner);
    apply(
        w,
        Change {
            member: Some(key),
            before,
            after,
            ..Default::default()
        },
        targets,
    );
}

impl Change {
    fn toggle(footprint: Footprint, added: bool) -> Self {
        let mut ch = Self::default();
        if added {
            ch.after = Some(footprint);
        } else {
            ch.before = Some(footprint);
        }
        ch
    }
}

pub(crate) fn ring(w: &mut WorldMut, plot: PlotId, owner: PlayerId, added: bool) {
    let ring = Footprint::place(w, Source::ring(owner, plot));
    apply(w, Change::toggle(ring, added), viewers(w, owner));
}

pub(crate) fn share(
    w: &mut WorldMut,
    donor: PlayerId,
    viewer: PlayerId,
    added: bool,
    blocker: bool,
) {
    let Some(p) = w.players().get(donor).filter(|p| p.alive || blocker) else {
        return;
    };
    let footprint = Footprint {
        source: Source::ring(donor, PlotId::NONE),
        plots: shared::footprint(w, p),
    };
    let mut ch = Change::toggle(footprint, added);
    ch.shared = Some(Shared {
        retained: p
            .direct_detection_offsets
            .iter()
            .filter_map(|&(plot, n)| (n > 0).then_some((plot, n as u32)))
            .collect(),
        blocker,
    });
    apply(w, ch, BitMask64::bit(viewer.index()));
}

fn apply(world: &mut WorldMut, mut ch: Change, viewers: BitMask64) {
    if ch.member.is_some()
        && let Some(before) = &mut ch.before
    {
        detection::withdraw(world, before, ch.after.as_ref(), viewers);
    }
    let unit = match ch.member {
        Some(UnitInstance::Unit(id)) => Some(id),
        _ => None,
    };
    let cold = BitMask64(viewers.0 & world.runtime().cold.0);
    let blocked = ch.shared.as_ref().is_some_and(|s| s.blocker);
    let n = world.board().plot_count();
    let seats = world.players().slot_count();
    world.runtime_mut().sight_paths.resize_with(seats, Vec::new);
    let Some(source) = ch.after.as_ref().or(ch.before.as_ref()) else {
        return;
    };
    let arrival = ch.member.and(ch.after.as_ref()).map(|f| f.source);
    let donor = source.source.owner;
    let mut recipients = viewers;
    recipients.remove(donor.index());
    let mut viewers_in_order = std::iter::once(donor)
        .filter(|_| viewers.contains(donor.index()))
        .chain(recipients.iter_ones().map(PlayerId::from_index))
        .filter(|&pid| world.players().get(pid).is_some_and(|p| p.alive))
        .map(|pid| (pid, super::Discoveries::start(world.state(), pid)));
    // Most moves have only the owner. Keep discoveries local to this
    // placement because a contact can move another unit recursively.
    let (mut one, mut shared);
    let observers = if viewers.count() <= 1 {
        one = viewers_in_order.next();
        one.as_mut_slice()
    } else {
        shared = viewers_in_order.collect::<Vec<_>>();
        shared.as_mut_slice()
    };
    for &(pid, _) in observers.iter() {
        let i = pid.index();
        world.runtime_mut().sight_paths[i].resize(n, SightCount::default());
        // Hydration already counted every source in the saved position.
        // Recover a scenario's stale fog from those counts before changing
        // this source. The live roster can be mid-transfer at this point.
        if cold.contains(i) {
            world.runtime_mut().cold.remove(i);
            world.clear_detection(pid);
            for j in 0..n {
                let path = world.runtime().sight_paths[i][j];
                let plot = PlotId::from_index(j);
                if path.detected > 0 {
                    world.set_plot_detected(pid, plot, true);
                }
                if path.visible == 0 {
                    world.set_plot_visible(pid, plot, false);
                    continue;
                }
                let was_visible = world
                    .players()
                    .get(pid)
                    .is_some_and(|p| p.visible.contains(j));
                world.observe_plot(pid, plot, !was_visible);
            }
            world.reconcile_post_reports(pid, false);
        }

        if let Some(Shared { retained, .. }) = &ch.shared {
            for &(plot, count) in retained {
                world.adjust_detection(pid, plot, count, ch.after.is_some(), blocked);
            }
        }
    }

    // Without a first sight there is no contact or discovery callback to
    // observe the intermediate placement. Cancel matching paths in place.
    if let (Some(member), Some(old), Some(new)) = (ch.member, &mut ch.before, &ch.after)
        && observers.iter().all(|(pid, _)| {
            let paths = &world.runtime().sight_paths[pid.index()];
            new.plots.iter().all(|(p, _)| paths[p.index()].visible != 0)
                && world
                    .players()
                    .get(*pid)
                    .unwrap()
                    .detection_offsets
                    .is_empty()
        })
    {
        replace_visible(world, observers, old, new);
        *slot(world, member, donor) = ch.after.take();
    } else if let Some(new) = &ch.after {
        // Reveals can move the same unit recursively. Keep both footprints
        // indexed until the last callback has observed the applied prefix.
        let src = new.source;
        let old_len = if let Some(member) = ch.member {
            let mut plots = ch
                .before
                .as_mut()
                .map(|f| std::mem::take(&mut f.plots))
                .unwrap_or_default();
            let len = plots.len();
            plots.reserve(new.plots.len());
            *slot(world, member, src.owner) = Some(Footprint { source: src, plots });
            len
        } else {
            0
        };
        // AddOutgoingVisibility visits the combined map in plot order.
        // A remembered border can introduce a minor before a visible unit
        // farther down the map, determining which quest each receives.
        let mut surveyed = 0;
        for (step, &(plot, detected)) in new.plots.iter().enumerate() {
            if ch.shared.is_some() {
                for i in surveyed..plot.index() {
                    if world.players().get(donor).unwrap().discovered.contains(i) {
                        for (pid, discoveries) in observers.iter_mut() {
                            super::survey::learn(world, *pid, i, discoveries, false, true);
                        }
                    }
                }
                surveyed = plot.index() + 1;
            }
            if let Some(member) = ch.member {
                // A contact can move this same unit and replace its sight.
                let Some(placed) = slot(world, member, src.owner)
                    .as_mut()
                    .filter(|f| f.source == src && f.plots.len() == old_len + step)
                else {
                    return;
                };
                placed.plots.push((plot, detected));
            }
            let i = plot.index();
            let mut revealed = false;
            for (pid, discoveries) in observers.iter_mut() {
                let pid = *pid;
                if detected {
                    world.adjust_detection(pid, plot, 1, true, blocked);
                }
                let count = &mut world.runtime_mut().sight_paths[pid.index()][i].visible;
                *count += 1;
                if *count != 1 {
                    continue;
                }
                let p = world.players().get(pid).unwrap();
                let discovery = discoveries.as_mut().and_then(|found| {
                    found.observe(
                        |j| p.discovered.contains(j),
                        world.board(),
                        i,
                        true,
                        unit.filter(|_| src.owner == pid),
                    )
                });
                world.observe_plot(pid, plot, ch.shared.is_none());
                let source = if src.kind.is_some() { src.plot } else { plot };
                contacts::view_plot(world, pid, plot, Some(source), true);
                if let Some(found) = discovery {
                    found.apply(world, pid);
                }
                revealed |= src.owner == pid;
            }
            if revealed && src.kind.is_some() {
                if let Some(id) = unit {
                    tribes::observe(world, &ch, id, src, plot);
                }
                if let Some(d) = world.board().district(plot) {
                    crate::combat::history::revealed(world, src.owner, d);
                }
            }
        }
        if let Some(member) = ch.member {
            let Some(mut placed) = slot(world, member, src.owner).take() else {
                return;
            };
            let current = placed.source == src && placed.plots.len() == old_len + new.plots.len();
            if current {
                for (plot, detected) in placed.plots.drain(..old_len) {
                    remove_plot(world, observers, plot, detected, blocked);
                }
            }
            *slot(world, member, src.owner) = Some(placed);
            if !current {
                return;
            }
        }
    } else if let Some(old) = &ch.before {
        for &(plot, detected) in &old.plots {
            remove_plot(world, observers, plot, detected, blocked);
        }
    }
    for &(pid, _) in observers.iter() {
        world.reconcile_post_reports(pid, false);
    }
    if !cold.is_empty() {
        contacts::Batch::default().finish(world, BitMask64(u64::MAX));
    }
    if let Some(source) = arrival {
        contacts::arrival(world, source.owner, source.plot);
    }
    if let Some(spare) = ch.after.or(ch.before) {
        world.runtime_mut().scratch.sight_plots = spare.plots;
    }
}

fn replace_visible(
    w: &mut WorldMut<'_>,
    observers: &[(PlayerId, Option<super::Discoveries>)],
    old: &mut Footprint,
    new: &Footprint,
) {
    let mut positions = std::mem::take(&mut w.runtime_mut().scratch.sight_positions);
    positions.resize(w.board().plot_count(), 0);
    for (index, &(p, _)) in old.plots.iter().enumerate() {
        positions[p.index()] = index;
    }
    for &(p, detected) in &new.plots {
        // Check the entry itself so the scratch index never needs clearing.
        // A change in detection at the same plot still needs both operations.
        if let Some(entry) = old.plots.get_mut(positions[p.index()])
            && *entry == (p, detected)
        {
            entry.0 = PlotId::NONE;
            continue;
        }
        for &(pid, _) in observers {
            if detected {
                w.adjust_detection(pid, p, 1, true, false);
            }
            w.runtime_mut().sight_paths[pid.index()][p.index()].visible += 1;
        }
    }
    w.runtime_mut().scratch.sight_positions = positions;
    for &(p, detected) in &old.plots {
        if p.is_some() {
            remove_plot(w, observers, p, detected, false);
        }
    }
}

fn slot<'a>(
    w: &'a mut WorldMut<'_>,
    member: UnitInstance,
    owner: PlayerId,
) -> &'a mut Option<Footprint> {
    let index = &mut w.runtime_mut().unit_sight;
    match member {
        UnitInstance::Unit(id) => &mut index.units[id.index()],
        UnitInstance::Spy(i) => index.spy_slot(owner, i),
    }
}

fn remove_plot(
    w: &mut WorldMut<'_>,
    observers: &[(PlayerId, Option<super::Discoveries>)],
    plot: PlotId,
    detected: bool,
    blocked: bool,
) {
    for &(pid, _) in observers {
        if detected {
            w.adjust_detection(pid, plot, 1, false, blocked);
        }
        let count = &mut w.runtime_mut().sight_paths[pid.index()][plot.index()].visible;
        *count = count.saturating_sub(1);
        if *count == 0 {
            w.set_plot_visible(pid, plot, false);
        }
    }
}
