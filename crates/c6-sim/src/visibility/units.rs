//! Update one sight source at a time, while its surroundings are live.
use super::*;
pub(crate) mod geometry;
use crate::state::UnitInstance;
pub(super) mod detection;
mod shared;
mod tribes;
use c6_core::{UnitId, UnitKind};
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
    pub(crate) fn resolve(r: &CompiledRules, s: &GameState, u: &crate::state::Unit) -> Self {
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
        districts: &c6_core::EntityStore<c6_core::DistrictId, crate::state::District>,
        add: impl FnMut(usize, bool),
    ) {
        self.visit_at(r, b, districts, None, add);
    }
    pub(super) fn visit_at(
        self,
        r: &CompiledRules,
        b: &Board,
        districts: &c6_core::EntityStore<c6_core::DistrictId, crate::state::District>,
        previous: Option<geometry::Previous>,
        mut add: impl FnMut(usize, bool),
    ) {
        if self.kind.is_none() {
            return visit_sight(b, self.plot, 1, |i, _| add(i, false));
        }
        unit_sight(
            b,
            self.plot,
            self.range,
            elevation(r, b, districts, self.plot, previous),
            self.through,
            r.unit(self.kind),
            |p| terrain_at(b, p, previous),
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
    id: UnitId,
    tribe: Option<c6_core::TribeId>,
    scout: bool,
    shared: Option<Shared>,
    before: Option<Footprint>,
    after: Option<Footprint>,
}

fn viewers(w: &WorldMut, owner: PlayerId) -> BitMask64 {
    let r = w.rules();
    if !w.players().get(owner).is_some_and(|p| p.alive) {
        return BitMask64::EMPTY;
    }
    let mut targets = recipients(r, w.state(), BitMask64::bit(owner.index()));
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
    let index = &mut w.runtime_mut().unit_sight;
    index.resize(n, None);
    let mut before = index[id.index()].take();
    if let Some(old) = &mut before {
        w.forget_placed_sight(old.source.owner, UnitInstance::Unit(id));
        if !arrive && w.rules().unit(old.source.kind).flags.detects_concealed {
            // Destruction withdraws detection from the inner ring only.
            for (plot, detected) in &mut old.plots {
                if *detected && w.board().geometry().distance(old.source.plot, *plot) > 1 {
                    w.retain_detection(old.source.owner, *plot);
                    *detected = false;
                }
            }
        }
    }
    let after = arrive.then(|| Footprint::place(w, Source::resolve(w.rules(), w.state(), &u)));
    let targets = viewers(w, u.owner);
    apply(
        w,
        Change {
            id,
            tribe: u.tribe,
            scout,
            shared: None,
            before,
            after,
        },
        targets,
    );
}

pub(crate) fn spy(
    w: &mut WorldMut,
    owner: PlayerId,
    index: u16,
    from: Option<PlotId>,
    to: Option<PlotId>,
) {
    let key = UnitInstance::Spy(index);
    let before = from
        .and_then(|p| spy_source(w.rules(), owner, p))
        .map(|src| {
            let old = geometry::restore(w.rules(), w.state(), key, src, Vec::new());
            w.forget_placed_sight(owner, key);
            old
        });
    let after = to
        .and_then(|p| spy_source(w.rules(), owner, p))
        .map(|src| Footprint::place(w, src));
    let targets = viewers(w, owner);
    apply(
        w,
        Change {
            id: UnitId::NONE,
            before,
            after,
            ..Default::default()
        },
        targets,
    );
}

impl Change {
    fn toggle(footprint: Footprint, added: bool) -> Self {
        let mut ch = Self {
            id: UnitId::NONE,
            ..Self::default()
        };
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
        retained: p.retained_detection.clone(),
        blocker,
    });
    apply(w, ch, BitMask64::bit(viewer.index()));
}

fn apply(world: &mut WorldMut, mut ch: Change, viewers: BitMask64) {
    let cold = BitMask64(viewers.0 & world.runtime().cold.0);
    let mut introductions = std::mem::take(&mut world.runtime_mut().scratch.introductions);
    for i in viewers.iter_ones() {
        let pid = PlayerId::from_index(i);
        if !world.players().get(pid).is_some_and(|p| p.alive) {
            continue;
        }
        let n = world.board().plot_count();
        let seats = world.players().slot_count();
        let rt = world.runtime_mut();
        rt.sight_paths.resize_with(seats, Vec::new);
        let mut row = std::mem::take(&mut rt.sight_paths[i]);
        row.resize(n, SightCount::default());
        let paths = &mut row;
        // Hydration already counted every source in the saved position.
        // Recover a scenario's stale fog from those counts before changing
        // this source. The live roster can be mid-transfer at this point.
        if cold.contains(i) {
            world.runtime_mut().cold.remove(i);
            world.clear_detection(pid);
            for (j, path) in paths.iter().enumerate() {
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

        let mut districts_seen = Vec::new();
        let mut discoveries = super::Discoveries::start(world.state(), pid);
        let blocked = ch.shared.as_ref().is_some_and(|s| s.blocker);
        if let Some(Shared { retained, .. }) = &ch.shared {
            for &(plot, count) in retained {
                world.adjust_detection(pid, paths, plot, count, ch.after.is_some(), blocked);
            }
        }
        // Add before removing this unit's old footprint. Other units can
        // subsequently lose and reacquire visibility.
        if let Some(footprint) = &ch.after {
            let src = footprint.source;
            for (order, &(plot, detected)) in footprint.plots.iter().enumerate() {
                let i = plot.index();
                if detected {
                    world.adjust_detection(pid, paths, plot, 1, true, blocked);
                }
                paths[i].visible += 1;
                if !world
                    .players()
                    .get(pid)
                    .is_some_and(|p| p.visible.contains(i))
                {
                    let discovery = discoveries.as_mut().and_then(|found| {
                        found.observe(
                            |j| {
                                world
                                    .players()
                                    .get(pid)
                                    .is_some_and(|p| p.discovered.contains(j))
                            },
                            world.board(),
                            i,
                            true,
                            (ch.id.is_some() && src.owner == pid).then_some(ch.id),
                        )
                    });
                    introductions.view(
                        src.owner,
                        if src.kind.is_some() { src.plot } else { plot },
                        i,
                        order + 1,
                        discovery,
                    );
                    world.observe_plot(pid, plot, ch.shared.is_none());
                    if src.kind.is_some()
                        && src.owner == pid
                        && let Some(d) = world.board().district(plot)
                    {
                        districts_seen.push(d);
                    }
                }
            }
        }
        if let Some(old) = &ch.before {
            for &(plot, detected) in &old.plots {
                let i = plot.index();
                if detected {
                    world.adjust_detection(pid, paths, plot, 1, false, blocked);
                }
                paths[i].visible = paths[i].visible.saturating_sub(1);
                if paths[i].visible == 0 {
                    world.set_plot_visible(pid, plot, false);
                }
            }
        }
        world.reconcile_post_reports(pid, false);
        world.runtime_mut().sight_paths[i] = row;
        if ch.id.is_some()
            && let Some(new) = &ch.after
            && new.source.owner == pid
        {
            tribes::observe(world, &ch, new.source, &introductions);
        }
        introductions.collect(world.state(), pid);
        for district in districts_seen {
            crate::combat::history::revealed(world, pid, district);
        }
    }
    if !cold.is_empty() {
        introductions.reconcile(world.state(), BitMask64(u64::MAX));
    }
    // A discovery or introduction can itself move a unit. Install the new
    // footprint before running those callbacks and recycle the previous buffer.
    let arrived = ch.after.is_some();
    if ch.id.is_some()
        && let Some(new) = ch.after.take()
    {
        introductions.arrival(new.source.owner, new.source.plot);
        world.runtime_mut().unit_sight[ch.id.index()] = Some(new);
    }
    if let Some(spare) = ch.before.or(ch.after) {
        world.runtime_mut().scratch.sight_plots = spare.plots;
    }
    if arrived || !cold.is_empty() {
        introductions.finish_step(world);
    }
    world.runtime_mut().scratch.introductions = introductions;
}
