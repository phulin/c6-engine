//! OperationTeam::UpdateMovePoints. The recruiting city is fixed, but
//! each team advances its own rally along the line to its objective.
use c6_core::{PlotId, UnitId};
use c6_rules::Domain;
use c6_view::PlayerView;

pub(super) type Hex = (i32, i32);

// Twice the axial inner product. The common factor cancels in the
// projection. Keep the two truncations separate before converting to rows.
pub(super) fn dot((x, y): Hex, (u, v): Hex) -> i32 {
    x.wrapping_mul(u.wrapping_mul(2).wrapping_add(v))
        .wrapping_add(y.wrapping_mul(v.wrapping_mul(2).wrapping_add(u)))
}

pub(super) fn advance(
    v: &PlayerView<'_>,
    rally: PlotId,
    target: PlotId,
    members: &[UnitId],
    domain: Option<Domain>,
) -> PlotId {
    if members.is_empty() {
        return rally;
    }
    let width = i32::from(v.map_width());
    let wrap = |x: i32| {
        if !v.wraps_x() {
            x
        } else if x > width / 2 {
            x - width
        } else if x < -width / 2 {
            x + width
        } else {
            x
        }
    };
    let coords = |p: PlotId| {
        let index = p.index() as i32;
        (index % width, index / width)
    };
    let delta = |(x, y): Hex, (u, w): Hex| (wrap(-wrap(u - x) - y / 2 + w / 2), y - w);
    let start = coords(rally);
    let end = coords(target);
    let axis = delta(end, start);
    let mut progress = 0;
    let mut naval = false;
    for &id in members {
        let Some(u) = v.own_unit(id) else { continue };
        let kind = v.rules().unit(u.kind).domain;
        if domain.is_some_and(|d| d != kind) {
            continue;
        }
        naval |= kind == Domain::Sea;
        let p = coords(u.plot);
        let along = dot(delta(p, start), axis);
        if along > progress && dot(delta(end, p), axis) >= 0 {
            progress = along;
        }
    }
    if progress == 0 && !naval {
        return rally;
    }
    let length = dot(axis, axis).max(1);
    let y = start.1 + axis.1 * progress / length;
    let mut x = start.0 - start.1 / 2 + axis.0 * progress / length + y / 2;
    if v.wraps_x() {
        x = x.rem_euclid(width);
    }
    if !(0..width).contains(&x) || !(0..i32::from(v.map_height())).contains(&y) {
        return rally;
    }
    let candidate = PlotId::new((x + width * y) as u32);
    v.npc_rally(candidate, target, naval).unwrap_or(rally)
}

// OperationMoveNode verifies the leading team first (ships for a fleet).
// Recruits are counted separately until they join the connected group.
pub(super) fn position(
    v: &PlayerView<'_>,
    members: &[UnitId],
    detached: &mut Vec<UnitId>,
    previous: usize,
    defer: bool,
    radius: u32,
    teams: impl IntoIterator<Item = (Domain, Option<PlotId>)>,
    target: Option<(&super::Activation, PlotId)>,
) -> bool {
    use c6_sim::state::Unit;
    let old = std::mem::take(detached);
    let mut good = false;
    let march = target.map(|(a, _)| a);
    for (index, (domain, rally)) in teams.into_iter().enumerate() {
        let Some(rally) = rally else { continue };
        let first = index == 0;
        let goal = target.map_or(rally, |(_, p)| p);
        let distance = |u: &&Unit| v.distance(u.plot, goal);
        let close = |u: &&Unit| distance(u) <= radius;
        let mut verifying = Vec::new();
        let mut waiting = Vec::new();
        for (i, &id) in members.iter().enumerate() {
            let Some(u) = v.own_unit(id) else { continue };
            let d = v.rules().unit(u.kind);
            if d.domain != domain {
                continue;
            }
            if (march.is_some() || defer) && (i >= previous || old.contains(&id)) {
                waiting.push(u);
            } else if !d.flags.paradrop {
                verifying.push(u);
            }
        }
        verifying.sort_by_key(distance);
        if first && !verifying.is_empty() {
            good = close(&verifying[0]);
            if !good {
                if march.is_some_and(|a| a.approach(v, verifying[0], goal, radius).is_some()) {
                    return true;
                }
                verifying.extend(waiting.iter().copied().filter(close));
                waiting.retain(|u| !close(u));
                good = verifying.iter().any(close);
            }
        } else if let Some((i, _)) = waiting.iter().enumerate().min_by_key(|(_, u)| distance(u)) {
            // Append the nearest recruit after sorting the veterans.
            verifying.push(waiting.remove(i));
            good = close(&verifying[0]);
        }
        if march.is_some() && good {
            return true;
        }
        let mut linked: Vec<_> = verifying.iter().copied().filter(close).collect();
        let mut i = 0;
        while i < linked.len() {
            let from = linked[i].plot;
            for &u in &verifying {
                if v.distance(u.plot, from) <= radius && !linked.iter().any(|a| a.id == u.id) {
                    linked.push(u);
                }
            }
            i += 1;
        }
        if first {
            good &= 2 * linked.len() > verifying.len();
        }
        // The success override examines the tail after std::remove_if.
        let mut kept = 0;
        for i in 0..waiting.len() {
            if !linked
                .iter()
                .any(|a| v.distance(a.plot, waiting[i].plot) <= radius)
            {
                waiting[kept] = waiting[i];
                kept += 1;
            }
        }
        good |= waiting[kept..].iter().any(close);
        detached.extend(waiting[..kept].iter().map(|u| u.id));
    }
    good
}
