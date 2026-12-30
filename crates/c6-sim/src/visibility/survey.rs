//! One-shot map reveals are gameplay events. Rebuilding sight paths after a
//! load must never copy a partner's subsequently acquired third-party maps.
use super::{
    Discoveries, add_rings, allied_sight, contacts::Observation, shares_with, snapshot, units,
};
use crate::WorldMut;
use c6_core::{BitSet, EntityId, PlayerId, PlotId};

fn collect(
    w: &mut WorldMut<'_>,
    observer: PlayerId,
    plots: impl Iterator<Item = usize>,
    direct: Option<&BitSet>,
    observations: &mut Vec<(usize, Observation)>,
) {
    let r = w.rules();
    let mut discoveries = Discoveries::start(w.state(), observer);
    // AddOutgoingVisibility visits each newly visible plot in map order,
    // including units on known terrain. A fog-only reveal sees only land.
    let mut known = w.state().diplomacy().met_mask(observer);
    known.insert(observer.index());
    // Grants and fog surveys have no revealing source, even for humans.
    let humans = w
        .state()
        .players()
        .iter()
        .fold(c6_core::BitMask64::EMPTY, |mut mask, (id, p)| {
            if p.human_difficulty.is_some() {
                mask.insert(id.index());
            }
            mask
        });
    let units: Vec<_> = w
        .state()
        .units()
        .iter()
        .filter_map(|(_, u)| {
            direct
                .is_some_and(|mask| mask.contains(u.plot.index()))
                .then_some((u.plot, u.owner))
        })
        .collect();

    for (order, i) in plots.enumerate() {
        let visible = direct.is_some_and(|sight| sight.contains(i));
        let Some(p) = w.players().get(observer) else {
            continue;
        };
        let already_visible = p.visible.contains(i);
        let discovered_before = p.discovered.contains(i);
        let remembered = p.remembered[i];
        let Some(resources) = w.state().resource_visibility(observer) else {
            continue;
        };
        if already_visible || (!visible && discovered_before) {
            continue;
        }
        let plot = PlotId::from_index(i);
        let discovery = discoveries.as_mut().and_then(|found| {
            found.observe(
                |j| {
                    w.players()
                        .get(observer)
                        .is_some_and(|p| p.discovered.contains(j))
                },
                w.board(),
                i,
                visible,
                None,
            )
        });
        let mut meet = |owner: PlayerId| {
            if known.insert(owner.index()) {
                observations.push((
                    order,
                    if humans.contains(owner.index()) {
                        Observation::Meet(owner, observer, plot)
                    } else {
                        Observation::Meet(observer, owner, plot)
                    },
                ));
            }
        };
        let mut memory = snapshot(r, w.board(), w.state().districts(), Some(resources), plot);
        if direct.is_none() || discovered_before {
            memory.resource = remembered.resource;
        }
        if !visible {
            memory.route = remembered.route;
            memory.pillaged_route = remembered.pillaged_route;
        }
        let mut known = p.plot_knowledge(plot);
        known.surveyed_without_resources |= direct.is_none();
        known.discovered = true;
        known.memory = memory;
        w.set_plot_knowledge(observer, plot, known);
        if let Some(owner) = w.board().owner(plot) {
            meet(owner);
        }
        if visible {
            for &(at, owner) in &units {
                if at == plot {
                    meet(owner);
                }
            }
        }
        if let Some(found) = discovery {
            observations.push((order, Observation::Discover(observer, found)));
        }
    }
    w.reconcile_post_reports(observer, false);
}

/// ChangeVisibilityCount handles the source and direct recipients before
/// advancing to the next plot. Batch the fog writes per player, then restore
/// plot order, keeping contacts ahead of discoveries at the same site.
fn survey<I: Iterator<Item = usize>>(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    plots: impl Fn() -> I,
    direct: Option<&BitSet>,
) {
    let r = w.rules();
    let recipients = if direct.is_none() {
        shares_with(r, w.state(), actor)
    } else {
        c6_core::BitMask64::EMPTY
    };
    let mut observations = Vec::new();
    for viewer in std::iter::once(actor).chain(recipients.iter_ones().map(PlayerId::from_index)) {
        collect(w, viewer, plots(), direct, &mut observations);
    }
    if recipients.0 != 0 {
        observations.sort_by_key(|&(order, _)| order);
    }
    for (_, event) in observations {
        event.apply(w);
    }
}

/// RevealAllPlots uses a zero visibility change. Previously explored fog
/// retains its last report, and the survey never detects units.
pub(crate) fn survey_world(w: &mut WorldMut<'_>, actor: PlayerId) {
    let count = w.state().board().plot_count();
    survey(w, actor, || 0..count, None);
}

/// AddOutgoingVisibility copies the donor's combined map once. Only the
/// donor's own sources confer vision, including on already explored tiles.
pub(crate) fn grant_map(w: &mut WorldMut<'_>, donor: PlayerId, observer: PlayerId) {
    let r = w.rules();
    let s = w.state();
    let Some(source) = s.players().get(donor).filter(|p| p.alive) else {
        return;
    };
    if !s.players().get(observer).is_some_and(|p| p.alive)
        || s.diplomacy().get(donor, observer).sight_blockers != 0
    {
        return;
    }
    let mut direct = BitSet::new(s.board().plot_count());
    units::geometry::direct(r, s, donor, |i, _| {
        direct.insert(i);
    });
    add_rings(s, source, |i, _, _, _, _| {
        direct.insert(i);
    });
    let mut known = source.discovered.clone();
    known.union_with(&direct);
    survey(w, observer, || known.iter_ones(), Some(&direct));
}

/// Multiple concurrent agreements use the same sight link. A renewal
/// extends the existing link and must not issue another map exchange.
pub(crate) fn grant_pair(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId, was_shared: bool) {
    let r = w.rules();
    if !was_shared && allied_sight(r, w.state(), a, b) {
        grant_map(w, a, b);
        grant_map(w, b, a);
    }
}

/// ChangeVisibilityCount with a zero change applies to direct recipients
/// as well as the original player, without adding a live sight source.
pub(crate) fn reveal_capital(w: &mut WorldMut<'_>, actor: PlayerId, center: PlotId) {
    let plots = w.state().board().geometry().neighborhood(center, 1);
    let mut ring = [0; 7];
    let mut len = 0;
    for plot in plots {
        ring[len] = plot.index();
        len += 1;
    }
    survey(w, actor, || ring[..len].iter().copied(), None);
}
