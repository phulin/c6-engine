//! Hypothetical sight on the observer's map. No tile state from the
//! unexplored part of the board participates in the ray comparisons.
use super::*;

/// Visit each hex in the unit’s projected sight
/// footprint once. Unknown tiles contribute no known elevation. Callers
/// must not use this forecast as a visibility or attack permission.
pub fn projected_sight(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: c6_core::UnitId,
    origin: PlotId,
    mut visit: impl FnMut(PlotId),
) {
    let Some(p) = s.players().get(actor) else {
        return;
    };
    let Some(u) = s.units().get(id).filter(|u| u.owner == actor) else {
        return;
    };
    let b = s.board();
    if origin.index() >= b.plot_count() || !p.discovered.contains(origin.index()) {
        return;
    }
    let range = sight_range(r, s, u);
    if range == 0 {
        return;
    }
    if r.unit(u.kind).flags.unobstructed_view {
        for (tile, _) in b.geometry().in_radius(origin, range) {
            visit(tile);
        }
        return;
    }
    visit(origin);
    for n in b
        .geometry()
        .neighbors_raw(origin)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        visit(n);
    }
    if range == 1 {
        return;
    }
    let high = remembered_elevation(r, &p.remembered[origin.index()]);
    let through = through_features(r, s, u);
    rays::scan::<true>(
        b,
        origin,
        range,
        high,
        |tile| {
            if !p.discovered.contains(tile.index()) {
                return 0;
            }
            let m = p.remembered[tile.index()];
            rays::height(m.terrain, m.hills, m.feature, b.landmark(tile), through)
        },
        &mut |i| visit(PlotId::from_index(i)),
    );
}

// Homeland asks for ordinary terrain sight even on units with special
// vision. Only the aggregate is used for scouting, never the footprint.
pub(crate) fn scout_counts(
    r: &CompiledRules,
    s: &GameState,
    player: &Player,
    origin: PlotId,
    range: u32,
) -> (u32, u32, bool) {
    let b = s.board();
    let mut fresh = 0;
    let mut unseen = 0;
    let mut road = false;
    let mut count = |i: usize| {
        unseen += u32::from(!player.visible.contains(i));
        if player.discovered.contains(i) {
            road |= player.remembered[i].route != c6_core::RouteTier::None;
        } else {
            fresh += 1;
        }
    };
    if range > 0 {
        count(origin.index());
        for p in b.geometry().neighbors_raw(origin) {
            if p.is_some() {
                count(p.index());
            }
        }
    }
    if range > 1 {
        rays::scan::<true>(
            b,
            origin,
            range,
            elevation(r, b, s.districts(), origin, &[]),
            |p| rays::level(b, p),
            &mut count,
        );
    }
    (fresh, unseen, road)
}
