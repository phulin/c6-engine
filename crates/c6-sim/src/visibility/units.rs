//! Update one sight source at a time, while its surroundings are live.
use super::*;
pub(crate) mod geometry;
use crate::state::UnitInstance;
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
#[derive(Clone, Debug)]
pub(crate) struct Change {
    id: UnitId,
    tribe: Option<c6_core::TribeId>,
    scout: bool,

    projection: Projection,
    before: Option<Source>,
    after: Option<Source>,
}

fn viewers(r: &CompiledRules, w: &WorldMut, owner: PlayerId) -> BitMask64 {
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
pub(crate) fn unit(
    r: &CompiledRules,
    w: &mut WorldMut,
    u: crate::state::Unit,
    depart: bool,
    arrive: bool,
    scout: bool,
) {
    let id = u.id;
    let before = depart.then(|| {
        w.runtime()
            .unit_sight
            .get(id.index())
            .copied()
            .flatten()
            .unwrap_or_else(|| Source::resolve(r, w.state(), &u))
    });
    let after = arrive.then(|| Source::resolve(r, w.state(), &u));
    let projection = geometry::take(w, UnitInstance::Unit(id), before);
    let n = w.units().slot_count();
    w.runtime_mut().unit_sight.resize(n, None);
    w.runtime_mut().unit_sight[id.index()] = after;
    if let Some(src) = before
        && !arrive
        && r.unit(src.kind).flags.detects_concealed
    {
        let mut retained = Vec::new();
        let mut keep = |i, d| {
            let plot = PlotId::from_index(i);
            if d && w.board().geometry().distance(src.plot, plot) > 1 {
                retained.push((src.owner, plot));
            }
        };
        if let Some(plots) = projection.recorded(false) {
            for &(i, d) in plots {
                keep(i, d);
            }
        } else {
            src.visit(r, w.board(), w.state().districts(), keep);
        }
        w.retain_detection(&retained);
    }
    let targets = viewers(r, w, u.owner);
    apply(
        r,
        w,
        &Change {
            id,
            tribe: u.tribe,
            scout,
            projection,
            before,
            after,
        },
        targets,
    );
}
pub(crate) fn spy(
    r: &CompiledRules,
    w: &mut WorldMut,
    owner: PlayerId,
    index: u16,
    from: Option<PlotId>,
    to: Option<PlotId>,
) {
    let before = from.and_then(|p| spy_source(r, owner, p));
    let after = to.and_then(|p| spy_source(r, owner, p));
    let projection = geometry::take(w, UnitInstance::Spy(index), before);
    let targets = viewers(r, w, owner);
    apply(
        r,
        w,
        &Change {
            id: UnitId::NONE,
            tribe: None,
            scout: false,
            projection,
            before,
            after,
        },
        targets,
    );
}
pub(crate) fn ring(
    r: &CompiledRules,
    w: &mut WorldMut,
    plot: PlotId,
    owner: PlayerId,
    added: bool,
) {
    let source = Source::ring(owner, plot);
    let targets = viewers(r, w, owner);
    apply(
        r,
        w,
        &Change {
            id: UnitId::NONE,
            tribe: None,
            scout: false,
            projection: Projection::Live,
            before: (!added).then_some(source),
            after: added.then_some(source),
        },
        targets,
    );
}
pub(crate) fn share(
    r: &CompiledRules,
    w: &mut WorldMut,
    donor: PlayerId,
    viewer: PlayerId,
    added: bool,
    blocker: bool,
) {
    let s = w.state();
    let Some(p) = s.players().get(donor).filter(|p| p.alive || blocker) else {
        return;
    };
    let projection = Projection::Shared {
        plots: shared::footprint(r, s, donor),
        retained: p.retained_detection.clone(),
        blocker,
    };
    let source = Source::ring(donor, PlotId::NONE);
    apply(
        r,
        w,
        &Change {
            id: UnitId::NONE,
            tribe: None,
            scout: false,
            projection,
            before: (!added).then_some(source),
            after: added.then_some(source),
        },
        BitMask64::bit(viewer.index()),
    );
}

fn apply(rules: &CompiledRules, world: &mut WorldMut, ch: &Change, viewers: BitMask64) {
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
            world.update_player_sight(pid, |p, b, districts| {
                p.detection.clear();
                for (j, path) in paths.iter().enumerate() {
                    if path.detected > 0 {
                        p.detection.insert(j);
                    }
                    if path.visible == 0 {
                        p.visible.remove(j);
                        continue;
                    }
                    if !p.visible.contains(j) {
                        p.surveyed_without_resources.remove(j);
                    }
                    p.discovered.insert(j);
                    p.remembered[j] = report(rules, b, districts, &p, PlotId::from_index(j));
                    p.visible.insert(j);
                }
            });
        }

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
            if let Some(src) = ch.after {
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
                        introductions.view(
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
                        let memory = report(rules, b, districts, &p, plot);
                        p.visible.insert(i);
                        let district = b.district(plot);
                        if src.kind.is_some()
                            && src.owner == p.id
                            && let Some(d) = district
                        {
                            districts_seen.push(d);
                        }
                        p.remembered[i] = memory;
                    }
                });
            }
            if let Some(src) = ch.before {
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
                    paths[i].visible = paths[i].visible.saturating_sub(1);
                    if paths[i].visible == 0 {
                        p.visible.remove(i);
                    }
                });
            }
        });
        world.runtime_mut().sight_paths[i] = row;
        if ch.id.is_some()
            && let Some(src) = ch.after
            && src.owner.index() == i
        {
            tribes::observe(rules, world, ch, src, &introductions);
        }
        introductions.collect(world.state(), PlayerId::from_index(i));
        for district in districts_seen {
            crate::combat::history::revealed(rules, world, PlayerId::from_index(i), district);
        }
    }
    if !cold.is_empty() {
        introductions.reconcile(world.state(), BitMask64(u64::MAX));
    }
    if let Some(src) = ch.after {
        if ch.id.is_some() {
            introductions.arrival(src.owner, src.plot);
        }
        introductions.finish_step(rules, world);
        #[cfg(feature = "native-replay")]
        if ch.id.is_some() && ch.before.is_none() {
            let count = world.state().rng().gameplay.call_count();
            world.runtime_mut().scratch.spawn_draws.push((ch.id, count));
        }
    }
    if ch.after.is_none() && !cold.is_empty() {
        introductions.finish_step(rules, world);
    }
    world.runtime_mut().scratch.introductions = introductions;
}
