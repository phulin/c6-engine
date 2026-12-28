//! One-shot map reveals are gameplay events. Rebuilding sight paths after a
//! load must never copy a partner's subsequently acquired third-party maps.
use super::{
    Discoveries, add_rings, allied_sight, contacts::Observation, shares_with, snapshot, units,
};
use c6_core::{BitSet, EntityId, PlayerId, PlotId};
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
    // AddOutgoingVisibility visits each newly visible plot in map order,
    // including units on known terrain. A fog-only reveal sees only land.
    let mut known = w.state().diplomacy().met_mask(observer);
    known.insert(observer.index());
    let mut observations = Vec::new();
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
    let mut changed = false;
    let mut plots = plots;
    w.update_player_sight(observer, |p, b, districts| {
        for i in plots.by_ref() {
            let visible = direct.is_some_and(|sight| sight.contains(i));
            if p.visible.contains(i) || (!visible && p.discovered.contains(i)) {
                continue;
            }
            let plot = PlotId::from_index(i);
            let discovery = discoveries
                .as_mut()
                .and_then(|found| found.observe(p.discovered, b, i, visible, None));
            let mut meet = |owner: PlayerId| {
                if known.insert(owner.index()) {
                    observations.push(if humans.contains(owner.index()) {
                        Observation::Meet(owner, observer, plot)
                    } else {
                        Observation::Meet(observer, owner, plot)
                    });
                }
            };
            p.discovered.insert(i);
            p.remembered[i] = snapshot(r, b, districts, Some(p.resources), plot);
            if let Some(owner) = b.owner(plot) {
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
                observations.push(Observation::Discover(observer, found));
            }
            changed = true;
        }
    });
    if changed {
        w.mark_map_surveyed(observer);
    }
    for observation in observations {
        observation.apply(r, w);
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
    let log = w.pending_changes();
    units::geometry::at_step(r, s, log, donor, &[], |i, _| {
        direct.insert(i);
    });
    add_rings(s, source, |i, _, _, _, _| {
        direct.insert(i);
    });
    let mut known = units::placement_discoveries(r, s, log, donor).into_owned();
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
    let targets = shares_with(r, w.state(), actor);
    let plots = w.state().board().geometry().neighborhood(center, 1);
    let mut ring = [0; 7];
    let mut len = 0;
    for plot in plots {
        ring[len] = plot.index();
        len += 1;
    }
    for i in std::iter::once(actor.index()).chain(targets.iter_ones()) {
        survey(
            r,
            w,
            PlayerId::from_index(i),
            ring[..len].iter().copied(),
            None,
        );
    }
}
