use super::*;
use c6_core::{ImprovementKind, WonderKind};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Amenities {
    pub non_luxury: i32,
    pub luxury: i32,
}

pub fn city_net_amenities(state: &GameState, city_id: CityId) -> i32 {
    state
        .derived()
        .parts
        .get(city_id.index())
        .and_then(Option::as_deref)
        .map_or(0, |p| p.amenities.non_luxury + p.amenities.luxury)
}

/// During a change of suzerain the resource transfer precedes Muscat's
/// district bonus. Luxury allocation alone still sees the old grant.
pub(in crate::economy) fn allocation_base(
    state: &GameState,
    city: &crate::state::City,
    prior: Option<(c6_rules::CityState, bool)>,
) -> i32 {
    use c6_rules::CityState::Muscat;
    let base = parts(state, city).amenities.non_luxury;
    let Some((Muscat, old)) = prior else {
        return base;
    };
    let current = state.has_city_state_bonus(city.owner, Muscat);
    if old != current
        && (state
            .players()
            .get(city.owner)
            .unwrap()
            .retained_district_bonuses()
            .contains(&(city.id, Muscat))
            || Evaluation::for_city(state, city.id).matches(&c6_rules::Predicate::HasDistrict(
                c6_core::DistrictKind::CommercialHub,
            )))
    {
        return base + i32::from(old) - i32::from(current);
    }
    base
}

pub(super) fn local_amenities(
    state: &GameState,
    city: &crate::state::City,
    local: LocalAmenities,
) -> (Amenities, i32, i32) {
    let rules = state.rules();
    let mut non_luxury = state
        .start_era()
        .opening()
        .settlement(city.first_city_at_founding)
        .amenities
        + i32::from(city.park_amenities)
        - state
            .players()
            .get(city.owner)
            .map_or(0, |p| i32::from(p.bankruptcy_amenities))
        + i32::from(city.engineers.amenities)
        + i32::from(city.wonder_amenities)
        - i32::from(city.weariness_amenities)
        - amenities_needed(city.population);
    let mut luxury = i32::from(city.luxury_amenities);
    if let Some(owner) = state.players().get(city.owner)
        && matches!(
            owner.leader,
            Some(c6_rules::Leader::Gandhi | c6_rules::Leader::Chandragupta)
        )
    {
        non_luxury += city.follower_religions(owner).count() as i32;
    }
    let b = state.board();
    if state
        .players()
        .get(city.owner)
        .and_then(|p| rules.leader(p.leader))
        .is_some_and(|l| l.adjacent_luxury_amenities)
    {
        // Growth::GetAmenitiesFromLuxuries reads raw resources on ring one,
        // including duplicates and plots outside this city's territory.
        luxury += b
            .geometry()
            .neighbors_raw(city.plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter_map(|p| b.resource(p))
            .filter(|&k| rules.resource(k).class == c6_rules::ResourceClass::Luxury)
            .count() as i32;
    }
    non_luxury += local.base;
    if local.second.is_some_and(|civic| {
        state
            .players()
            .get(city.owner)
            .is_some_and(|p| p.has_civic(civic))
    }) {
        non_luxury += 1;
    }
    if local.thermal_pools {
        // The second requirement is a plot test on the city subject.
        let entertainment = b
            .geometry()
            .neighbors_raw(city.plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter_map(|p| state.districts().get(b.district(p)?))
            .any(|d| d.completed && !d.pillaged && rules.district(d.kind).entertainment_complex);
        non_luxury += 1 + i32::from(entertainment);
    }
    let ctx = Evaluation::for_city(state, city.id);
    let garrison = ctx.sum_i32(TargetKind::City, Channel::GarrisonAmenities);
    let grants = ctx.sum_i32(TargetKind::City, Channel::Amenities);
    non_luxury += grants + garrison;
    luxury += ctx.sum_i32(TargetKind::City, Channel::LuxuryAmenities);
    (Amenities { non_luxury, luxury }, grants, garrison)
}

/// Scratch values collected during the existing city yield scans.
#[derive(Default)]
pub(super) struct LocalAmenities {
    pub base: i32,
    pub powered: i32,
    capped: bool,
    second: Option<c6_core::CivicKind>,
    thermal_pools: bool,
    artemis: Option<PlotId>,
}

impl LocalAmenities {
    pub(super) fn new(state: &GameState) -> Self {
        let artemis = state
            .operating_wonder_city(WonderKind::TempleArtemis)
            .and_then(|id| state.cities().get(id))
            .and_then(|c| {
                c.territory
                    .iter()
                    .copied()
                    .find(|&p| state.board().wonder(p) == Some(WonderKind::TempleArtemis))
            });
        Self {
            artemis,
            ..Self::default()
        }
    }

    pub(super) fn add_plot(&mut self, state: &GameState, plot: PlotId) {
        let b = state.board();
        let rules = state.rules();
        self.thermal_pools |= b.landmark(plot).is_some_and(|s| s.thermal_pools);
        if let Some(k) = b.improvement(plot)
            && !b.is_improvement_pillaged(plot)
        {
            // The Temple checks distance from the improvement regardless of ownership.
            if matches!(
                k,
                ImprovementKind::Camp | ImprovementKind::Pasture | ImprovementKind::Plantation
            ) && self
                .artemis
                .is_some_and(|center| b.geometry().distance(plot, center) <= 4)
            {
                self.base += 1;
            }
            let def = rules.improvement(k);
            self.base += def.amenities;
            if def.water_amenity
                && (b.has_any_river(plot)
                    || b.geometry()
                        .neighbors_raw(plot)
                        .into_iter()
                        .filter_map(PlotId::into_option)
                        .any(|q| {
                            b.terrain(q) == c6_rules::Terrain::Coast
                                || b.feature(q) == c6_rules::Feature::Lake
                        }))
            {
                self.base += 1;
            }
            if let Some(civic) = def.amenity_limit_civic {
                if self.capped {
                    self.second = Some(civic);
                } else {
                    self.capped = true;
                    self.base += 1;
                }
            }
        }
    }
}
