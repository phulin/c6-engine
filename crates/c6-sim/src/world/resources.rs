//! XP2 ResourceBuilder placement. A feature whitelist supersedes bare
//! terrain eligibility. Lakes use shallow water and a separate eligibility flag.
use c6_core::{EntityId, PlotId};
use c6_rules::{Feature, resources::Distribution};
use c6_state::GameState;

pub fn can_place_resource(s: &GameState, p: PlotId, res: Distribution) -> bool {
    let b = s.board();
    if b.resource(p).is_some()
        || b.natural_wonder(p).is_some()
        || s.city_at_plot(p).is_some()
        || s.players()
            .iter()
            .any(|(_, player)| player.start_plot == Some(p))
        || b.feature(p) == Feature::Lake && !res.lake_eligible
        || !res.allows(b.terrain(p), b.is_hills(p), b.feature(p))
    {
        return false;
    }
    let mut touches_land = false;
    for n in b
        .geometry()
        .neighbors_raw(p)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        if b.landmark(n).is_some_and(|w| w.no_resource) {
            return false;
        }
        touches_land |= !b.terrain(n).is_water();
    }
    !res.adjacent_to_land || touches_land
}
