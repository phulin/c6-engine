use c6_rules::{Channel, CompiledModifier, ModifierSource, Predicate};

// These channels need individual sources for attribution, per-effect
// rounding, or predicates about the item being priced.
pub(super) fn itemized(channel: Channel) -> bool {
    use Channel::*;
    matches!(
        channel,
        TourismFlat
            | GrowthPercent
            | GreatPersonFlat
            | CityPower
            | UnitProductionPercent
            | CityUnitProductionPercent
            | BuildingProductionPercent
            | NonWonderProductionPercent
            | RiverCrossingBuildingProductionPercent
            | RiverCrossingDistrictProductionPercent
            | DistrictProductionPercent
            | WonderProductionPercent
            | ProjectProductionPercent
            | SpaceProductionPercent
    )
}

/// The stock Muscat and Mitla grants each attach one CityHasDistrict
/// requirement to the cities of every recipient.
pub(crate) fn district_bonus(
    m: &CompiledModifier,
) -> Option<(c6_core::DistrictKind, c6_rules::CityState)> {
    if m.source != ModifierSource::Global {
        return None;
    }
    let Predicate::All(parts) = &m.def.predicate else {
        return None;
    };
    match parts.as_slice() {
        [
            Predicate::HasDistrict(k),
            Predicate::ReceivesCityStateBonus(minor),
        ] => Some((*k, *minor)),
        _ => None,
    }
}

// These city effects need individual rows for source attribution and Q8
// rounding, but none of their requirements depend on the current query.
pub(super) fn fixed_sources(channel: Channel) -> bool {
    matches!(
        channel,
        Channel::GreatPersonFlat | Channel::SpaceProductionPercent
    )
}
