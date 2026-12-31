use super::*;
use c6_rules::{ModifierOp, ModifierSource};

/// Live city sources. National parks and luxury grants are the amounts
/// already applied, even when another allocation would produce different totals.
/// Demand, bankruptcy and weariness are positive costs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CityAmenities {
    pub required: i32,
    /// Distributed copies plus adjacent and locally improved luxury bonuses.
    pub luxuries: i32,
    pub parks: i32,
    pub improvements: i32,
    pub districts: i32,
    pub buildings: i32,
    pub regional: i32,
    pub wonders: i32,
    pub natural_wonders: i32,
    pub projects: i32,
    pub civics: i32,
    pub governors: i32,
    pub great_people: i32,
    pub starting_era: i32,
    pub city_states: i32,
    pub other_modifiers: i32,
    pub weariness: i32,
    pub bankruptcy: i32,
}

impl CityAmenities {
    pub fn net(self) -> i32 {
        self.luxuries
            + self.parks
            + self.improvements
            + self.districts
            + self.buildings
            + self.regional
            + self.wonders
            + self.natural_wonders
            + self.projects
            + self.civics
            + self.governors
            + self.great_people
            + self.starting_era
            + self.city_states
            + self.other_modifiers
            - self.weariness
            - self.bankruptcy
            - self.required
    }
}

pub fn city_net_amenities(state: &GameState, city_id: CityId) -> i32 {
    city_amenities(state, city_id).net()
}

pub fn city_amenities(state: &GameState, city_id: CityId) -> CityAmenities {
    amenities_before_token(state, city_id, None)
}

pub(in crate::economy) fn amenities_before_token(
    state: &GameState,
    city_id: CityId,
    prior: Option<(c6_rules::CityState, bool)>,
) -> CityAmenities {
    let rules = state.rules();
    let Some(city) = state.cities().get(city_id) else {
        return CityAmenities::default();
    };
    let mut result = CityAmenities {
        required: amenities_needed(city.population),
        starting_era: state
            .start_era()
            .opening()
            .settlement(city.first_city_at_founding)
            .amenities,
        luxuries: i32::from(city.luxury_amenities),
        great_people: i32::from(city.engineers.amenities),
        weariness: i32::from(city.weariness_amenities),
        ..Default::default()
    };
    if let Some(owner) = state.players().get(city.owner)
        && matches!(
            owner.leader,
            Some(c6_rules::Leader::Gandhi | c6_rules::Leader::Chandragupta)
        )
    {
        result.other_modifiers += city.follower_religions(owner).count() as i32;
    }
    if let Some(activity) = city.district_activity(rules) {
        result.projects += i32::from(activity.amenities);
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
        result.luxuries += b
            .geometry()
            .neighbors_raw(city.plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter_map(|p| b.resource(p))
            .filter(|&k| rules.resource(k).class == c6_rules::ResourceClass::Luxury)
            .count() as i32;
    }
    for d in city
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
    {
        if d.completed
            && !d.pillaged
            && rules.district(d.kind).role == c6_rules::DistrictRole::Aqueduct
            && b.geometry()
                .neighbors_raw(d.plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|q| b.feature(q) == c6_rules::Feature::GeothermalFissure)
        {
            result.districts += 1;
        }
    }
    if city
        .territory
        .iter()
        .any(|&p| b.landmark(p).is_some_and(|s| s.thermal_pools))
    {
        // The second requirement is a plot test on the city subject.
        let entertainment = b
            .geometry()
            .neighbors_raw(city.plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter_map(|p| state.districts().get(b.district(p)?))
            .any(|d| d.completed && !d.pillaged && rules.district(d.kind).entertainment_complex);
        result.natural_wonders += 1 + i32::from(entertainment);
    }
    let mut capped_amenities = 0;
    for &plot in &city.territory {
        if let Some(k) = b.improvement(plot)
            && !b.is_improvement_pillaged(plot)
        {
            let def = rules.improvement(k);
            result.improvements += def.amenities;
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
                result.improvements += 1;
            }
            if let Some(civic) = def.amenity_limit_civic {
                let limit = 1 + i32::from(
                    state
                        .players()
                        .get(city.owner)
                        .is_some_and(|p| p.has_civic(civic)),
                );
                capped_amenities = (capped_amenities + 1).min(limit);
            }
        }
        if let Some(kind) = state.board().operating_wonder(plot) {
            result.wonders += rules.wonder(kind).amenities;
        }
    }
    result.improvements += capped_amenities;
    result.wonders += i32::from(city.wonder_amenities);
    for bi in city.buildings.iter_ones() {
        if !city.pillaged_buildings.contains(bi) {
            let def = &rules.buildings[bi];
            if def.regional.is_none() {
                result.buildings += def.amenities;
                if def.powered_amenities != 0 && crate::economy::power::fully_powered(state, city) {
                    result.buildings += def.powered_amenities;
                }
            }
        }
    }
    result.regional = crate::economy::regional::amenities(state, city);
    let mut ctx = Evaluation::for_city(state, city.owner, city_id);
    ctx.prior_city_state_bonus = prior;
    ctx.scalar_contributions(TargetKind::City, Channel::Amenities, |m, amount| {
        match (&m.def.op, m.source) {
            (ModifierOp::ResourceDiversity(c6_rules::ResourceClass::Luxury, _), _) => {
                result.luxuries += amount
            }
            (ModifierOp::ImprovementAmenities(..), _) => result.improvements += amount,
            (_, ModifierSource::EmpireBuilding(_))
                if matches!(m.def.predicate, c6_rules::Predicate::EstablishedTitles(_)) =>
            {
                result.governors += amount
            }
            (ModifierOp::ParkAmenities, _) => result.parks += amount,
            (ModifierOp::BankruptcyAmenities, _) => result.bankruptcy -= amount,
            (_, ModifierSource::Government(_) | ModifierSource::Policy(_)) => {
                result.civics += amount
            }
            (_, ModifierSource::District(_)) => result.districts += amount,
            (_, ModifierSource::Wonder(_)) => result.wonders += amount,
            (_, ModifierSource::Building(_) | ModifierSource::EmpireBuilding(_)) => {
                result.buildings += amount
            }
            _ if crate::modifiers::district_bonus(m).is_some() => result.city_states += amount,
            _ => result.other_modifiers += amount,
        }
    });
    result
}
