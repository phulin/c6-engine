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
            || Evaluation::for_city(state, city.id)
                .has_district(c6_core::DistrictKind::CommercialHub))
    {
        return base + i32::from(old) - i32::from(current);
    }
    base
}

pub(super) fn local_amenities(
    state: &GameState,
    city: &crate::state::City,
    local: &LandIncome,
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
    non_luxury += local.amenities + i32::from(local.capped > 0);
    if local.capped > 1
        && state
            .players()
            .get(city.owner)
            .is_some_and(|p| p.has_civic(c6_core::CivicKind::NaturalHistory))
    {
        non_luxury += 1;
    }
    if local.thermal_pools > 0 {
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

// These are properties of the plot even when it is outside the working rings.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct Site {
    amenities: i32,
    capped: bool,
    thermal_pools: bool,
    wonder: Option<WonderKind>,
}

impl Site {
    pub(super) fn at(state: &GameState, plot: PlotId) -> Self {
        let b = state.board();
        let mut site = Self {
            thermal_pools: b.landmark(plot).is_some_and(|s| s.thermal_pools),
            wonder: b.operating_wonder(plot),
            ..Self::default()
        };
        if let Some(k) = b
            .improvement(plot)
            .filter(|_| !b.is_improvement_pillaged(plot))
        {
            let def = state.rules().improvement(k);
            site.amenities = def.amenities;
            site.capped = def.amenity_limit_civic.is_some();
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
                site.amenities += 1;
            }
            // Artemis covers other players' plots as well.
            if matches!(
                k,
                ImprovementKind::Camp | ImprovementKind::Pasture | ImprovementKind::Plantation
            ) && (b.retained_artemis.contains(&plot)
                || state
                    .operating_wonder_city(WonderKind::TempleArtemis)
                    .and_then(|id| state.cities().get(id))
                    .is_some_and(|host| {
                        host.territory.iter().any(|&q| {
                            b.wonder(q) == Some(WonderKind::TempleArtemis)
                                && b.geometry().distance(plot, q) <= 4
                        })
                    }))
            {
                site.amenities += 1;
            }
        }
        site
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub(crate) struct LandIncome {
    pub(crate) wonders: Yields,
    pub(crate) housing: i32,
    amenities: i32,
    pub(crate) capped: i32,
    thermal_pools: i32,
}

impl LandIncome {
    pub(crate) fn change(&mut self, rules: &c6_rules::CompiledRules, site: Site, sign: i32) {
        self.amenities += sign * site.amenities;
        self.thermal_pools += sign * i32::from(site.thermal_pools);
        self.capped += sign * i32::from(site.capped);
        if let Some(kind) = site.wonder {
            let w = rules.wonder(kind);
            self.amenities += sign * w.amenities;
            self.housing += sign * w.housing;
            if sign > 0 {
                self.wonders += w.yields;
            } else {
                self.wonders -= w.yields;
            }
        }
    }
}
