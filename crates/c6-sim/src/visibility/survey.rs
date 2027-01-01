//! One-shot map reveals are gameplay events. Rebuilding sight paths after a
//! load must never copy a partner's subsequently acquired third-party maps.
use super::{Discoveries, add_sources, allied_sight, contacts, shares_with, snapshot};
use crate::WorldMut;
use c6_core::{BitSet, EntityId, PlayerId, PlotId};

/// Resolve contact and discovery before revealing the next plot. A first
/// meeting can itself reveal a capital and affect the next quest draw.
fn survey(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    plots: impl Iterator<Item = usize>,
    direct: Option<&BitSet>,
) {
    let recipients = if direct.is_none() {
        shares_with(w.state(), actor)
    } else {
        c6_core::BitMask64::EMPTY
    };
    let mut viewers: Vec<_> = std::iter::once(actor)
        .chain(recipients.iter_ones().map(PlayerId::from_index))
        .map(|id| (id, Discoveries::start(w.state(), id)))
        .collect();
    for i in plots {
        for &mut (observer, ref mut discoveries) in &mut viewers {
            let visible = direct.is_some_and(|sight| sight.contains(i));
            learn(w, observer, i, discoveries, visible, direct.is_some());
        }
    }
    for (observer, _) in viewers {
        w.reconcile_post_reports(observer, false);
    }
}

pub(super) fn learn(
    w: &mut WorldMut<'_>,
    observer: PlayerId,
    i: usize,
    discoveries: &mut Option<Discoveries>,
    visible: bool,
    shared: bool,
) {
    let Some(p) = w.players().get(observer) else {
        return;
    };
    if p.visible.contains(i) || (!visible && p.discovered.contains(i)) {
        return;
    }
    let plot = PlotId::from_index(i);
    let old = p.plot_knowledge(plot);
    let discovery = discoveries
        .as_mut()
        .and_then(|found| found.observe(|j| p.discovered.contains(j), w.board(), i, visible, None));
    let mut memory = snapshot(w.state(), Some(p), plot);
    if !shared || old.discovered {
        memory.resource = old.memory.resource;
    }
    if !visible {
        memory.route = old.memory.route;
        memory.pillaged_route = old.memory.pillaged_route;
    }
    let mut known = old;
    known.surveyed_without_resources |= !shared;
    known.discovered = true;
    known.memory = memory;
    w.set_plot_knowledge(observer, plot, old, known);
    contacts::view_plot(w, observer, plot, None, visible);
    if let Some(found) = discovery {
        found.apply(w, observer);
    }
}

/// RevealAllPlots uses a zero visibility change. Previously explored fog
/// retains its last report, and the survey never detects units.
pub(crate) fn survey_world(w: &mut WorldMut<'_>, actor: PlayerId) {
    let count = w.state().board().plot_count();
    survey(w, actor, 0..count, None);
}

/// AddOutgoingVisibility copies the donor's combined map once. Only the
/// donor's own sources confer vision, including on already explored tiles.
pub(crate) fn grant_map(w: &mut WorldMut<'_>, donor: PlayerId, observer: PlayerId) {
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
    let mut detached;
    let sources = if w.runtime().is_live() {
        &w.runtime().unit_sight
    } else {
        detached = super::Footprints::default();
        detached.rebuild(s, c6_core::BitMask64::bit(donor.index()));
        &detached
    };
    add_sources(s, source, sources, |i, _, _, _, _, _| {
        direct.insert(i);
    });
    let mut known = source.discovered.clone();
    known.union_with(&direct);
    survey(w, observer, known.iter_ones(), Some(&direct));
}

/// Multiple concurrent agreements use the same sight link. A renewal
/// extends the existing link and must not issue another map exchange.
pub(crate) fn grant_pair(w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId, was_shared: bool) {
    if !was_shared && allied_sight(w.state(), a, b) {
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
    survey(w, actor, ring[..len].iter().copied(), None);
}
