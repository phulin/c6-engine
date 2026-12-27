//! OperationTeam::UpdateMovePoints. The recruiting city is fixed, but
//! each team advances its own rally along the line to its objective.
use c6_core::{PlotId, UnitId};
use c6_rules::Domain;
use c6_view::PlayerView;

type Hex = (i32, i32);

// Twice the axial inner product. The common factor cancels in the
// projection. Keep the two truncations separate before converting to rows.
fn dot((x, y): Hex, (u, v): Hex) -> i32 {
    x * (2 * u + v) + y * (2 * v + u)
}

pub(super) fn advance(
    v: &PlayerView<'_>,
    rally: PlotId,
    target: PlotId,
    members: &[UnitId],
    domain: Option<Domain>,
) -> PlotId {
    if members.is_empty() || rally == target {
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
    let length = dot(axis, axis);
    let y = start.1 + axis.1 * progress / length;
    let mut x = start.0 - start.1 / 2 + axis.0 * progress / length + y / 2;
    if v.wraps_x() {
        x = x.rem_euclid(width);
    }
    if !(0..width).contains(&x) || !(0..i32::from(v.map_height())).contains(&y) {
        return rally;
    }
    let candidate = PlotId::new((x + width * y) as u32);
    let Some(m) = v.remembered_plot(candidate) else {
        return rally;
    };
    // A land projection redirects a naval team to the first water plot
    // around the target, even if the projected plot itself was occupied.
    if naval
        && !m.terrain.is_water()
        && let Some(water) = (1..=3)
            .flat_map(|r| v.ring(target, r))
            .find(|&p| v.remembered_plot(p).is_some_and(|m| m.terrain.is_water()))
    {
        return water;
    }
    if candidate != target
        && m.owner().is_none_or(|id| id == v.actor())
        && v.known_passable(candidate)
    {
        candidate
    } else {
        rally
    }
}
