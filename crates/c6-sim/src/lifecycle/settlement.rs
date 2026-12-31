//! XP2 city placement. Only the outer ring of the exclusion radius depends
//! on a shared landmass. Peaks connect land even though a settler cannot cross.
use super::*;
use c6_core::BitSet;
use c6_rules::{DistrictRole, Feature};

pub fn observed_found_site(s: &GameState, actor: PlayerId, plot: PlotId) -> bool {
    let minor = s
        .players()
        .get(actor)
        .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState);
    site(s, actor, plot, !minor).is_ok()
}

pub(crate) fn site(
    s: &GameState,
    actor: PlayerId,
    plot: PlotId,
    observed: bool,
) -> Result<(), &'static str> {
    let r = s.rules();
    let b = s.board();
    let p = s.players().get(actor).ok_or("unknown player")?;
    if plot.index() >= b.plot_count() || observed && !p.discovered.contains(plot.index()) {
        return Err("unknown site");
    }
    let (terrain, feature, owner, occupied) = if observed {
        let m = p.remembered[plot.index()];
        (
            m.terrain,
            m.feature,
            m.owner(),
            m.district_kind.is_some() || m.wonder.is_some(),
        )
    } else {
        (
            b.terrain(plot),
            b.feature(plot),
            b.owner(plot),
            b.has_structure(plot),
        )
    };
    if !terrain.is_passable_land()
        || feature.fire_affected()
        || matches!(feature, Feature::Ice | Feature::Oasis)
        || occupied
        || b.natural_wonder(plot).is_some()
        || owner.is_some_and(|id| id != actor)
    {
        return Err("invalid plot for city founding");
    }
    let g = b.geometry();
    let nearby = || {
        g.in_radius(plot, CITY_MIN_RANGE).filter(|(tile, _)| {
            if !observed {
                return s.city_at_plot(*tile).is_some();
            }
            let i = tile.index();
            p.discovered.contains(i)
                && r.districts
                    .get(p.remembered[i].district_kind.index())
                    .is_some_and(|d| d.role == DistrictRole::Center)
        })
    };
    let mut connected = None;
    for (tile, dist) in nearby() {
        if dist < CITY_MIN_RANGE
            || connected
                .get_or_insert_with(|| landmass(b, plot, observed.then_some(p), b.plot_count()))
                .contains(tile.index())
        {
            return Err("too close to an existing city");
        }
    }
    Ok(())
}

/// Include mountains. Stop at the cutoff when only the size class matters.
pub(crate) fn landmass(
    b: &crate::state::Board,
    plot: PlotId,
    observer: Option<&crate::state::Player>,
    limit: usize,
) -> BitSet {
    let g = b.geometry();
    let mut land = BitSet::new(b.plot_count());
    let mut open = vec![plot];
    land.insert(plot.index());
    let mut size = 1;
    while let Some(here) = open.pop() {
        for n in g
            .neighbors_raw(here)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            let i = n.index();
            let is_land = match observer {
                Some(p) => p.discovered.contains(i) && !p.remembered[i].terrain.is_water(),
                None => !b.terrain(n).is_water(),
            };
            if is_land && land.insert(i) {
                size += 1;
                if size >= limit {
                    return land;
                }
                open.push(n);
            }
        }
    }
    land
}
