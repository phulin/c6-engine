//! One-shot map reveals are gameplay events. Rebuilding sight paths after a
//! load must never copy a partner's subsequently acquired third-party maps.
use super::{
    Discoveries, add_rings, allied_sight, contacts::Observation, shares_with, snapshot, units,
};
use c6_core::{BitSet, EntityId, PlayerId, PlotId};
use c6_rules::CompiledRules;
use c6_state::WorldMut;

fn collect(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    observer: PlayerId,
    mut plots: impl Iterator<Item = usize>,
    direct: Option<&BitSet>,
    observations: &mut Vec<(usize, Observation)>,
) -> Option<Discoveries> {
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
    let mut changed = false;
    w.update_player_sight(observer, |p, b, districts| {
        for (order, i) in plots.by_ref().enumerate() {
            let visible = direct.is_some_and(|sight| sight.contains(i));
            if p.visible.contains(i) || (!visible && p.discovered.contains(i)) {
                continue;
            }
            let plot = PlotId::from_index(i);
            let discovery = discoveries
                .as_mut()
                .and_then(|found| found.observe(|j| p.discovered.contains(j), b, i, visible, None));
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
            let mut report = snapshot(r, b, districts, Some(p.resources), plot);
            // ChangeVisibilityCount(0) maps terrain without calling
            // Resource::Builder::UpdateRevealedAt. AddOutgoingVisibility
            // calls it only when copying a previously unexplored tile.
            if direct.is_none() {
                p.surveyed_without_resources.insert(i);
            }
            if direct.is_none() || p.discovered.contains(i) {
                report.resource = p.remembered[i].resource;
            }
            // Mapping fog does not restore a road. Keep both movement
            // and trade forecasts on the observer's last sight of it.
            // A donor granting live sight supplies the ordinary snapshot.
            if !visible {
                report.route = p.remembered[i].route;
                report.pillaged_route = p.remembered[i].pillaged_route;
            }
            p.discovered.insert(i);
            p.remembered[i] = report;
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
                observations.push((order, Observation::Discover(observer, found)));
            }
            changed = true;
        }
    });
    if changed {
        w.mark_map_surveyed(observer);
    }
    discoveries.filter(|_| changed)
}

/// ChangeVisibilityCount handles the source and direct recipients before
/// advancing to the next plot. Batch the fog writes per player, then restore
/// plot order, keeping contacts ahead of discoveries at the same site.
fn survey<I: Iterator<Item = usize>>(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    plots: impl Fn() -> I,
    direct: Option<&BitSet>,
) {
    let recipients = if direct.is_none() {
        shares_with(r, w.state(), actor)
    } else {
        c6_core::BitMask64::EMPTY
    };
    let mut observations = Vec::new();
    let mut discoveries = Vec::new();
    for viewer in std::iter::once(actor).chain(recipients.iter_ones().map(PlayerId::from_index)) {
        if let Some(found) = collect(r, w, viewer, plots(), direct, &mut observations) {
            discoveries.push((viewer, found));
        }
    }
    if recipients.0 != 0 {
        observations.sort_by_key(|&(order, _)| order);
    }
    for (_, event) in observations {
        event.apply(r, w);
    }
    for (viewer, found) in discoveries {
        found.finish(r, w, viewer);
    }
}

/// RevealAllPlots uses a zero visibility change. Previously explored fog
/// retains its last report, and the survey never detects units.
pub(crate) fn survey_world(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let count = w.state().board().plot_count();
    survey(r, w, actor, || 0..count, None);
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
    if !s.players().get(observer).is_some_and(|p| p.alive)
        || s.diplomacy().get(donor, observer).sight_blockers != 0
    {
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
    survey(r, w, observer, || known.iter_ones(), Some(&direct));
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
    let plots = w.state().board().geometry().neighborhood(center, 1);
    let mut ring = [0; 7];
    let mut len = 0;
    for plot in plots {
        ring[len] = plot.index();
        len += 1;
    }
    survey(r, w, actor, || ring[..len].iter().copied(), None);
}
