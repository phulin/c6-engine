//! Update one sight source at a time, while its surroundings are live.
use super::*;
pub(crate) mod geometry;
use crate::state::UnitInstance;
pub(super) mod detection;
mod masks;
use masks::Mask;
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
    plots: Coverage,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Coverage {
    Local(Mask),
    // A reveal can introduce a player, share sight, or displace this unit
    // before the remainder of the new footprint has been installed.
    Placing {
        from: PlotId,
        before: Mask,
        prefix: Mask,
    },
    List(Vec<(PlotId, bool)>),
}

impl Footprint {
    fn place(w: &WorldMut, source: Source) -> Self {
        let plots = if let Some(mask) = w.runtime().unit_sight.mask(w.rules(), source) {
            Coverage::Local(mask)
        } else {
            let mut plots = Vec::new();
            source.visit(w.rules(), w.board(), w.state().districts(), |i, d| {
                plots.push((PlotId::from_index(i), d))
            });
            Coverage::List(plots)
        };
        Self { source, plots }
    }

    pub(super) fn visit(&self, index: &Footprints, mut f: impl FnMut(PlotId, bool)) {
        let mut local = |p: PlotId, mask: Mask| {
            for i in BitMask64(mask.visible).iter_ones() {
                f(
                    index.origins[p.index()].plots[i],
                    mask.detected & (1 << i) != 0,
                );
            }
        };
        match &self.plots {
            Coverage::Local(mask) => local(self.source.plot, *mask),
            Coverage::Placing {
                from,
                before,
                prefix,
            } => {
                local(*from, *before);
                local(self.source.plot, *prefix);
            }
            Coverage::List(plots) => {
                for &(p, d) in plots {
                    f(p, d);
                }
            }
        }
    }

    pub(super) fn expand(&self, index: &Footprints) -> Vec<(PlotId, bool)> {
        let mut plots = Vec::new();
        self.visit(index, |p, d| plots.push((p, d)));
        plots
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
    stats: bool,
    shared: Option<Shared>,
    before: Option<Footprint>,
    after: Option<Footprint>,
}

fn viewers(w: &WorldMut, owner: PlayerId) -> BitMask64 {
    if !w.players().get(owner).is_some_and(|p| p.alive) {
        return BitMask64::EMPTY;
    }
    let mut targets = w.runtime().unit_sight.viewers[owner.index()];
    targets.insert(owner.index());
    targets
}

pub(crate) fn update_viewers(w: &mut WorldMut, donor: PlayerId) {
    if w.runtime().is_live() {
        let mask = shared_links(w.state(), donor, w.sight_patron(donor));
        let row = &mut w.runtime_mut().unit_sight.viewers;
        if row.len() <= donor.index() {
            row.resize(donor.index() + 1, BitMask64::EMPTY);
        }
        row[donor.index()] = mask;
    }
}

/// Stat changes are not arrivals. Keep the original placement (including
/// terrain at placement time) unless this unit's actual sight changed.
pub(crate) fn stats_changed(w: &mut WorldMut, id: c6_core::UnitId) {
    if w.runtime().is_live() {
        replace_sight(w, *w.unit(id), false);
    }
}

// Losing SeeHidden re-applies sight before the unit leaves the map.
// Clearing jungle since its last move can expose a city even to a
// dying Scout (Windows 67, 649447).
pub(crate) fn replace_sight(w: &mut WorldMut, u: crate::state::Unit, losing_detection: bool) {
    let id = u.id;
    let Some(slot) = w
        .runtime()
        .unit_sight
        .units
        .get(id.index())
        .and_then(Option::as_ref)
    else {
        return;
    };
    if u.plot.is_none() || slot.source.plot != u.plot {
        return;
    }
    let src = Source::resolve(w.state(), &u);
    if !losing_detection && slot.source == src {
        return;
    }
    let mut before = w.runtime_mut().unit_sight.units[id.index()].take().unwrap();
    w.forget_placed_sight(u.owner, UnitInstance::Unit(id));
    let targets = viewers(w, u.owner);
    let mut after = Footprint::place(w, src);
    if losing_detection {
        detection::withdraw(w, &mut before, None, targets);
        match &mut after.plots {
            Coverage::Local(mask) => mask.detected &= masks::DISK[1],
            Coverage::List(plots) => {
                for (plot, detected) in plots {
                    *detected = w.board().geometry().distance(u.plot, *plot) <= 1;
                }
            }
            Coverage::Placing { .. } => unreachable!(),
        }
    }
    let scout = u
        .tribe
        .is_some_and(|t| w.state().tribes()[t.index()].explorers.contains(&id));
    apply(
        w,
        Change {
            member: Some(UnitInstance::Unit(id)),
            before: Some(before),
            after: Some(after),
            tribe: u.tribe,
            scout,
            stats: true,
            shared: None,
        },
        targets,
    );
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
            stats: false,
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
    update_viewers(w, donor);
    let Some(p) = w.players().get(donor).filter(|p| p.alive || blocker) else {
        return;
    };
    let footprint = Footprint {
        source: Source::ring(donor, PlotId::NONE),
        plots: Coverage::List(shared::footprint(w, p)),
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
    if !ch.stats
        && ch.member.is_some()
        && let Some(before) = &mut ch.before
    {
        detection::withdraw(world, before, ch.after.as_ref(), viewers);
    }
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
        .map(|pid| {
            let discoveries = if ch.shared.is_some() {
                Discoveries::start(world.state(), pid)
            } else {
                None
            };
            (pid, discoveries)
        });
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

    let completed = match (&ch.before, &ch.after) {
        (
            Some(Footprint {
                source: old,
                plots: Coverage::Local(before),
            }),
            Some(Footprint {
                source: new,
                plots: Coverage::Local(after),
            }),
        ) if old.plot == new.plot || world.board().geometry().is_adjacent(old.plot, new.plot) => {
            move_local(world, observers, &ch, old.plot, *before, *new, *after)
        }
        (
            None,
            Some(Footprint {
                source,
                plots: Coverage::Local(mask),
            }),
        ) => {
            if ch.member.is_some() {
                move_local(
                    world,
                    observers,
                    &ch,
                    source.plot,
                    Mask::default(),
                    *source,
                    *mask,
                )
            } else {
                // Territory rings have no unit placement to expose to callbacks.
                for i in BitMask64(mask.visible).iter_ones() {
                    let plot = world.runtime().unit_sight.origins[source.plot.index()].plots[i];
                    add_plot(
                        world,
                        observers,
                        &ch,
                        *source,
                        plot,
                        mask.detected & (1 << i) != 0,
                        blocked,
                    );
                }
                true
            }
        }
        (
            Some(Footprint {
                source,
                plots: Coverage::Local(mask),
            }),
            None,
        ) => {
            for i in BitMask64(mask.visible).iter_ones() {
                let plot = world.runtime().unit_sight.origins[source.plot.index()].plots[i];
                remove_plot(
                    world,
                    observers,
                    plot,
                    mask.detected & (1 << i) != 0,
                    blocked,
                );
            }
            true
        }
        _ => place_ordered(world, observers, &ch, blocked),
    };
    if !completed {
        return;
    }
    if let Some(member) = ch.member {
        *slot(world, member, donor) = ch.after.take();
    }
    for &(pid, _) in observers.iter() {
        world.reconcile_post_reports(pid, false);
    }
    if !cold.is_empty() {
        contacts::Batch::default().finish(world, BitMask64(u64::MAX));
    }
    if !ch.stats
        && let Some(source) = arrival
    {
        contacts::arrival(world, source.owner, source.plot);
    }
}

type Observer = (PlayerId, Option<Discoveries>);

fn add_plot(
    world: &mut WorldMut,
    observers: &mut [Observer],
    ch: &Change,
    src: Source,
    plot: PlotId,
    detected: bool,
    blocked: bool,
) {
    let unit = match ch.member {
        Some(UnitInstance::Unit(id)) => Some(id),
        _ => None,
    };
    let i = plot.index();
    let mut revealed = false;
    let mut owner_revealed = false;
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
        if discoveries.is_none() {
            *discoveries = Discoveries::start(world.state(), pid);
        }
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
        revealed = true;
        owner_revealed |= src.owner == pid;
    }
    // ChangeVisibilityCount reports a gain by any recipient. The unit
    // owner still discovers geography when only its ally gained sight
    // (Windows 69, 575392). The owner may already see it via a city-state.
    if revealed
        && !owner_revealed
        && unit.is_some()
        && world
            .players()
            .get(src.owner)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
    {
        crate::world::geography::discover(world, src.owner, plot);
    }
    if revealed && src.kind.is_some() {
        if let Some(id) = unit {
            tribes::observe(world, ch, id, src, plot);
        }
        if let Some(d) = world.board().district(plot) {
            crate::combat::history::revealed(world, src.owner, d);
        }
    }
}

// Teleports, map grants, interrupted placements and exceptional ranges.
fn place_ordered(w: &mut WorldMut, observers: &mut [Observer], ch: &Change, blocked: bool) -> bool {
    let old = ch
        .before
        .as_ref()
        .map(|f| f.expand(&w.runtime().unit_sight))
        .unwrap_or_default();
    let Some(new) = &ch.after else {
        for (plot, detected) in old {
            remove_plot(w, observers, plot, detected, blocked);
        }
        return true;
    };
    let src = new.source;
    let added = new.expand(&w.runtime().unit_sight);
    let old_len = old.len();
    if let Some(member) = ch.member {
        *slot(w, member, src.owner) = Some(Footprint {
            source: src,
            plots: Coverage::List(old),
        });
    }
    // A remembered border can introduce a minor before a visible unit.
    let mut surveyed = 0;
    let mut survey_until = |w: &mut WorldMut, observers: &mut [Observer], end: usize| {
        for i in surveyed..end {
            if w.players().get(src.owner).unwrap().discovered.contains(i) {
                for (pid, discoveries) in observers.iter_mut() {
                    super::survey::learn(w, *pid, i, discoveries, false, true);
                }
            }
        }
        surveyed = end + 1;
    };
    for (step, &(plot, detected)) in added.iter().enumerate() {
        if ch.shared.is_some() {
            survey_until(w, observers, plot.index());
        }
        if let Some(member) = ch.member {
            let Some(Footprint {
                source,
                plots: Coverage::List(plots),
            }) = slot(w, member, src.owner).as_mut()
            else {
                return false;
            };
            if *source != src || plots.len() != old_len + step {
                return false;
            }
            plots.push((plot, detected));
        }
        add_plot(w, observers, ch, src, plot, detected, blocked);
    }
    // Finish this donor's map before the reverse exchange. Even a fogged
    // border beyond the last visible plot can trigger a first-contact quest.
    if ch.shared.is_some() {
        survey_until(w, observers, w.board().plot_count());
    }
    if let Some(member) = ch.member {
        let placed = slot(w, member, src.owner);
        if !matches!(placed, Some(Footprint{source, plots: Coverage::List(plots)}) if *source == src && plots.len()==old_len+added.len())
        {
            return false;
        }
        let Some(Footprint {
            plots: Coverage::List(plots),
            ..
        }) = placed.take()
        else {
            unreachable!()
        };
        for &(p, d) in &plots[..old_len] {
            remove_plot(w, observers, p, d, blocked);
        }
    }
    true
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

// Only zero-to-one transitions can call back into the game. Preserve
// both placements through the last such transition, then cancel overlap
// separately for sight and detection.
fn move_local(
    w: &mut WorldMut,
    observers: &mut [Observer],
    ch: &Change,
    from: PlotId,
    before: Mask,
    src: Source,
    after: Mask,
) -> bool {
    let member = ch.member.unwrap();
    let dir = w.board().geometry().direction_between(from, src.plot);
    let forward = |bits| dir.map_or(bits, |d| masks::translate(bits, d));
    let reverse = |bits| dir.map_or(bits, |d| masks::translate(bits, d.opposite()));
    let covered = forward(before.visible);
    let mut remaining = after;
    loop {
        let rt = w.runtime();
        let origin = &rt.unit_sight.origins[src.plot.index()];
        let mut entering = remaining.visible & !covered;
        let mut through = 0;
        if observers
            .iter()
            .any(|(pid, _)| !w.players().get(*pid).unwrap().detection_offsets.is_empty())
        {
            through = u64::MAX;
        } else {
            while entering != 0 {
                let bit = 63 - entering.leading_zeros();
                let p = origin.plots[bit as usize];
                if observers
                    .iter()
                    .any(|(pid, _)| rt.sight_paths[pid.index()][p.index()].visible == 0)
                {
                    through = (2 << bit) - 1;
                    break;
                }
                entering ^= 1 << bit;
            }
        }
        if through == 0 {
            break;
        }
        for i in BitMask64(remaining.visible & through).iter_ones() {
            let p = w.runtime().unit_sight.origins[src.plot.index()].plots[i];
            // With one observer an already visible plot cannot trigger
            // contact or displacement. The next callback's prefix includes
            // these counts, so the slot need not be written until then.
            if let [(pid, _)] = observers {
                let count = &mut w.runtime_mut().sight_paths[pid.index()][p.index()].visible;
                if *count != 0 {
                    *count += 1;
                    if after.detected & (1 << i) != 0 {
                        w.adjust_detection(*pid, p, 1, true, false);
                    }
                    continue;
                }
            }
            let prefix = (2 << i) - 1;
            *slot(w, member, src.owner) = Some(Footprint {
                source: src,
                plots: Coverage::Placing {
                    from,
                    before,
                    prefix: Mask {
                        visible: after.visible & prefix,
                        detected: after.detected & prefix,
                    },
                },
            });
            add_plot(
                w,
                observers,
                ch,
                src,
                p,
                after.detected & (1 << i) != 0,
                false,
            );
            if !matches!(slot(w,member,src.owner),Some(Footprint{source, plots:Coverage::Placing{..}}) if *source == src)
            {
                return false;
            }
        }
        remaining.visible &= !through;
        remaining.detected &= !through;
        if remaining.visible == 0 {
            break;
        }
        // A contact may have withdrawn another source from the suffix.
    }
    let gains = Mask {
        visible: remaining.visible & !covered,
        detected: remaining.detected & !forward(before.detected),
    };
    let losses = Mask {
        visible: before.visible & !reverse(remaining.visible),
        detected: before.detected & !reverse(remaining.detected),
    };
    for i in BitMask64(gains.visible | gains.detected).iter_ones() {
        let plot = w.runtime().unit_sight.origins[src.plot.index()].plots[i];
        for &(pid, _) in observers.iter() {
            if gains.detected & (1 << i) != 0 {
                w.adjust_detection(pid, plot, 1, true, false);
            }
            if gains.visible & (1 << i) != 0 {
                w.runtime_mut().sight_paths[pid.index()][plot.index()].visible += 1;
            }
        }
    }
    for i in BitMask64(losses.visible | losses.detected).iter_ones() {
        let plot = w.runtime().unit_sight.origins[from.index()].plots[i];
        let detected = losses.detected & (1 << i) != 0;
        if losses.visible & (1 << i) != 0 {
            remove_plot(w, observers, plot, detected, false);
        } else {
            for &(pid, _) in observers.iter() {
                w.adjust_detection(pid, plot, 1, false, false);
            }
        }
    }
    true
}
