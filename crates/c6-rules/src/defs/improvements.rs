//! Improvement sites and adjacency yield rows.
use super::{Feature, PlunderKind, ResourceClass};
use crate::{ModifierDef, resources::YieldRequirement};
use c6_core::{CivicKind, DistrictKind, ImprovementKind, TechKind, Yields};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImprovementNeighbor {
    Improvement(ImprovementKind),
    Feature(Feature),
    Resource(ResourceClass),
    SeaResource,
    District(DistrictKind),
    OwnedDistrict,
    Coastal,
    VolcanicSoilNearby,
    /// A single plot modifier, independent of revealed-resource adjacency rows.
    AnyAdjacentResource(ResourceClass),
    OnFeature(Feature),
    AdjacentWonder,
    TerrainMask(u8),
    AdjacentBuilding(c6_core::BuildingKind),
    Hills,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImprovementAdjacency {
    pub neighbor: ImprovementNeighbor,
    pub required: u8,
    pub yields: Yields,
    pub required_progress: Option<YieldRequirement>,
    pub obsolete: Option<YieldRequirement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImprovementDef {
    pub one_per_city: bool,
    pub only_open_borders: bool,
    pub adjacent_land: bool,
    pub requires_adjacent_bonus_or_luxury: bool,
    pub removable: bool,
    /// Suzerain status enables construction. Existing sites retain their own effects.
    pub city_state: Option<crate::CityState>,
    /// A visible resource is resolved before feature and terrain gates.
    pub valid_features: Vec<(Feature, Option<CivicKind>)>,
    pub hills_civic: Option<CivicKind>,
    pub exclusive_builder: Option<c6_core::UnitKind>,
    pub governor: Option<(crate::GovernorPromotion, Yields)>,
    pub water_amenity: bool,
    pub unconditional_culture_tourism: bool,
    pub excludes_adjacent_woods_and_rainforest: bool,
    pub unworkable: bool,
    pub religious_healing: i16,
    pub science_from_appeal_percent: i32,
    pub faith_tourism_tech: Option<TechKind>,
    pub amenity_limit_civic: Option<CivicKind>,
    pub housing_civic: Option<CivicKind>,
    /// Civil Service and Mass Production unlock additional adjacency on Nazca Lines.
    pub nazca_unlocks: Option<(CivicKind, TechKind)>,
    #[serde(default)]
    pub renewable_power: u16,

    pub civilization: Option<crate::Civilization>,
    pub adjacent_sea_resource: bool,
    pub adjacency: Vec<ImprovementAdjacency>,
    /// Terrain-only rows impose separate hills restrictions and admit
    /// neither features nor visible resources.
    pub clear_site_hills: Option<u8>,
    pub production_civic: Option<CivicKind>,
    pub housing_tech: Option<TechKind>,
    pub food_tourism_tech: Option<TechKind>,
    pub culture_tourism_tech: Option<TechKind>,
    pub district_yields: Vec<(DistrictKind, Yields)>,
    pub build_on_frontier: bool,
    pub build_in_line: bool,
    pub excludes_adjacent_copy: bool,
    pub disaster_resistant: bool,
    pub drought_vulnerable: bool,
    pub prevents_drought: bool,
    pub seaside_resort: bool,
    pub appeal_tourism: bool,
    pub adjacent_build: bool,
    pub amenities: i32,
    #[serde(default)]
    pub air_slots: u8,
    pub engineer_only: bool,
    pub grant_fortification: u8,
    pub neutral_site: bool,
    pub silo: bool,
    pub movement_damage: i16,
    pub adjacent_movement_damage: i16,
    pub tunnel: bool,
    pub requires_resource: bool,
    #[serde(default)]
    pub appeal: i8,
    #[serde(default)]
    pub bonus_yields: Vec<(crate::resources::YieldRequirement, Yields)>,
    pub mine: bool,
    #[serde(default)]
    pub quarry: bool,
    #[serde(default)]
    pub lumber_mill: bool,
    pub kind: ImprovementKind,
    pub key: String,
    pub name: String,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub yields: Yields,
    /// Housing in hundredths (`50` == +0.5 housing).
    pub housing_hundredths: i32,
    pub defense_bonus: i32,
    pub plunder: PlunderKind,
    pub plunder_amount: u16,
    pub requires_hills: bool,
    pub water_only: bool,
    pub allowed_terrains: u8, // bitmask of Terrain
    pub modifiers: Vec<ModifierDef>,
}
