//! One-shot map reveals are gameplay events. Rebuilding sight paths after a
//! load must never copy a partner's subsequently acquired third-party maps.
use super::{Discoveries, add_sources, allied_sight, shares_with, snapshot};
use c6_core::{BitMask64, BitSet, EntityId, PlayerId, PlotId};
use c6_rules::CompiledRules;
use c6_state::WorldMut;

fn survey(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    observer: PlayerId,
    plots: impl Iterator<Item = usize>,
    direct: Option<&BitSet>,
) {
    let mut discoveries = Discoveries::start(w.state(), observer);
    let mut contacts = BitMask64::EMPTY;
    let mut changed = false;
    let mut plots = plots;
    w.update_player_sight(observer, |p, b, districts| {
        for i in plots.by_ref() {
            let visible = direct.is_some_and(|sight| sight.contains(i));
            if p.visible.contains(i) || (!visible && p.discovered.contains(i)) {
                continue;
            }
            let plot = PlotId::from_index(i);
            if let Some(found) = &mut discoveries {
                found.visit(p.discovered, b, i, visible);
            }
            p.discovered.insert(i);
            p.remembered[i] = snapshot(r, b, districts, Some(p.resources), plot);
            if let Some(owner) = b.owner(plot) {
                contacts.insert(owner.index());
            }
            changed = true;
        }
    });
    // A grant can end before the next path publication (for example
    // when the final military alliance payment reaches level two).
    // ViewPlotContents also checks units on newly visible plots, even
    // when the terrain was already known. Fog alone never reveals units.
    if let Some(direct) = direct {
        for (_, u) in w.state().units().iter() {
            if direct.contains(u.plot.index()) {
                contacts.insert(u.owner.index());
            }
        }
    }
    if changed {
        w.mark_map_surveyed(observer);
    }
    for i in contacts.iter_ones() {
        crate::progression::boosts::met(r, w, observer, PlayerId::from_index(i));
    }
    if changed && let Some(found) = discoveries {
        found.finish(r, w, observer);
    }
}

/// AddOutgoingVisibility copies the donor's combined map once. Only the
/// donor's own sources confer vision, including on already explored tiles.
pub(crate) fn grant_map(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    donor: PlayerId,
    observer: PlayerId,
) {
    let s = w.state();
    let Some(source) = s.players().get(donor).filter(|p| p.alive) else {
        return;
    };
    if !s.players().get(observer).is_some_and(|p| p.alive) {
        return;
    }
    let mut direct = BitSet::new(s.board().plot_count());
    add_sources(r, s, source, None, |i, _, _| {
        direct.insert(i);
    });
    let mut known = source.discovered.clone();
    known.union_with(&direct);
    survey(r, w, observer, known.iter_ones(), Some(&direct));
}

/// Multiple concurrent agreements use the same sight link. A renewal
/// extends the existing link and must not issue another map exchange.
pub(crate) fn grant_pair(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    was_shared: bool,
) {
    if !was_shared && allied_sight(r, w.state(), a, b) {
        grant_map(r, w, a, b);
        grant_map(r, w, b, a);
    }
}

/// ChangeVisibilityCount with a zero change applies to direct recipients
/// as well as the original player, without adding a live sight source.
pub(crate) fn reveal_capital(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    center: PlotId,
) {
    let mut targets = shares_with(r, w.state(), actor);
    targets.insert(actor.index());
    let plots = w.state().board().geometry().neighborhood(center, 1);
    let mut ring = [0; 7];
    let mut len = 0;
    for plot in plots {
        ring[len] = plot.index();
        len += 1;
    }
    for i in targets.iter_ones() {
        survey(
            r,
            w,
            PlayerId::from_index(i),
            ring[..len].iter().copied(),
            None,
        );
    }
}
