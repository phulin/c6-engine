//! Districts and their buildings, regional effects and power plants.
use super::{GreatPersonClass, PlunderKind};
use crate::modifier::ModifierDef;
use c6_core::{BuildingKind, CivicKind, DistrictKind, ResourceKind, TechKind, UnitKind, Yields};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DistrictRole {
    General,
    Center,
    Campus,
    HolySite,
    CommercialHub,
    Harbor,
    IndustrialZone,
    TheaterSquare,
    Encampment,
    Aerodrome,
    Canal,
    Dam,
    Aqueduct,
    Government,
    Spaceport,
    Neighborhood,
    DiplomaticQuarter,
    Preserve,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictCost {
    #[default]
    Fixed,
    Progress,
    /// Discount percentage applied to base cost before game progress.
    UnderAverage(u8),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdjacentAppealYield {
    pub building: BuildingKind,
    pub minimum: i32,
    pub maximum: i32,
    pub yields: Yields,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DistrictDef {
    /// Intrinsic aircraft capacity before district modifiers.
    pub air_slots: u8,
    /// Culture per adjacent operating district and the technology that
    /// also makes that culture adjacency contribute tourism.
    pub adjacent_district_culture: Option<(i32, TechKind)>,
    pub training: Option<crate::training::Training>,
    /// Appeal contributed to each neighboring plot by a completed district.
    #[serde(default)]
    pub appeal: i8,
    /// Descending minimum appeal and adjustment to the district's housing.
    #[serde(default)]
    pub appeal_housing: Vec<(i32, i32)>,
    /// Plot bonuses from buildings on this district, for unimproved neighbors.
    #[serde(default)]
    pub adjacent_appeal_yields: Vec<AdjacentAppealYield>,
    #[serde(default)]
    pub engineer_charge_percent: u8,
    /// XP2 definition order for target selection.
    pub collection_index: u8,
    /// Base amenities read directly by City::Growth for completed districts.
    pub entertainment: i32,
    pub entertainment_complex: bool,
    pub spy_travel_turns: Option<u8>,
    pub venue: Option<crate::Venue>,
    #[serde(default)]
    pub hills: Option<bool>,
    #[serde(default)]
    pub requires_forest: bool,
    #[serde(default)]
    pub exclusive_with: Option<DistrictKind>,
    #[serde(default)]
    pub replaces: Option<DistrictKind>,
    #[serde(default)]
    pub removed_on_capture: bool,
    #[serde(default)]
    pub repeatable: bool,
    #[serde(default)]
    pub pricing: DistrictCost,
    pub unique: bool,
    pub role: DistrictRole,
    pub plunder: PlunderKind,
    pub plunder_amount: u16,
    pub kind: DistrictKind,
    pub key: String,
    pub name: String,
    pub specialty: bool,
    pub defensible: bool,
    /// Replaces standard Campus terrain rows with +1 per pair of the
    /// first improvement and +2 per adjacent copy of the second.
    pub science_improvements: Option<(c6_core::ImprovementKind, c6_core::ImprovementKind)>,
    /// Production per adjacent quarry and revealed strategic, replacing
    /// the standard Industrial Zone adjacency rows.
    pub quarry_strategic_production: Option<u8>,
    pub completion_tech: Option<TechKind>,
    #[serde(default)]
    pub city_strength: i16,
    #[serde(default)]
    pub free_embark: bool,
    pub coastal_only: bool,
    pub cost: i32,
    pub maintenance: i32,
    pub housing: i32,
    pub citizen_slots: u8,
    pub citizen_yields: Yields,
    /// Yields granted to an incoming domestic Trade Route.
    pub trade_domestic_yields: Yields,
    /// Yields granted to an incoming international Trade Route.
    pub trade_intl_yields: Yields,
    /// Great Person class points generated per turn (`None` for non-GP districts).
    pub person_points: Vec<(GreatPersonClass, u8)>,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub modifiers: Vec<ModifierDef>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictCopy {
    ScienceToFaith,
    GoldToProduction,
    ProductionToProduction,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionalBuilding {
    pub group: RegionalGroup,
    pub range: u8,
    pub powered_yields: c6_core::Yields,
}
/// Mutually exclusive power plants compete per yield. Other regional
/// buildings compete only against copies of the same type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegionalGroup {
    Factory,
    ElectronicsFactory,
    PowerPlant,
    Zoo,
    ThermalBath,
    Stadium,
    Aquarium,
    AquaticsCenter,
}
impl RegionalGroup {
    pub const COUNT: usize = Self::AquaticsCenter as usize + 1;
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PowerPlant {
    #[serde(default)]
    pub reactor: bool,
    pub fuel: ResourceKind,
    pub output_per_fuel: u16,
    pub range: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EncampmentBuilding {
    Barracks,
    Stable,
    Armory,
    MilitaryAcademy,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildingDef {
    pub engineer_charge_percent: u8,
    /// Effects with empire-wide recipients even when the target is a city or unit.
    #[serde(default)]
    pub empire_modifiers: Vec<ModifierDef>,
    pub faith_per_era: i32,
    /// XP2 building collection index, the tiebreaker for equal base costs.
    #[serde(default)]
    pub collection_index: u16,
    #[serde(default)]
    pub requires_adjacent_river: bool,
    #[serde(default)]
    pub completes_district: bool,
    #[serde(default)]
    pub training: Option<crate::training::Training>,
    pub encampment_building: Option<EncampmentBuilding>,
    pub regional: Option<RegionalBuilding>,
    pub powered_amenities: i32,
    #[serde(default)]
    pub blocks_coastal_flooding: bool,
    #[serde(default)]
    pub prevents_ram: bool,
    #[serde(default)]
    pub prevents_tower: bool,
    pub pillageable: bool,
    pub free_unit: Option<UnitKind>,
    pub concert_tourism: i32,
    #[serde(default)]
    pub replaces: Option<BuildingKind>,
    pub work_slots: u8,
    pub collection: crate::works::Collection,
    pub person_points: Vec<(GreatPersonClass, u8)>,
    pub air_slots: u8,
    pub government_tier: u8,
    pub gold_purchase: bool,
    pub unique: bool,
    pub worship: bool,
    #[serde(default)]
    pub envoy: Option<crate::EnvoyBuilding>,
    pub alternative_prereqs: Vec<BuildingKind>,
    pub excludes: Vec<BuildingKind>,
    pub power_demand: u16,
    /// Order of consumers in Buildings_XP2, separate from Buildings.
    pub power_order: u8,
    pub plant: Option<PowerPlant>,
    pub grants_trade_route: bool,
    #[serde(default)]
    pub trade_route_blocker: Option<BuildingKind>,
    #[serde(default)]
    pub district_copy: Option<DistrictCopy>,
    pub tourism: i32,
    /// Increased foreign visitor output when the destination reaches this era.
    pub enhanced_tourism: Option<(super::Era, i32)>,
    pub palace: bool,
    pub kind: BuildingKind,
    pub key: String,
    pub name: String,
    pub district: DistrictKind,
    pub prereq_building: Option<BuildingKind>,
    pub prereq_tech: Option<TechKind>,
    pub prereq_civic: Option<CivicKind>,
    pub cost: i32,
    pub maintenance: i32,
    pub yields: Yields,
    pub citizen_slots: u8,
    /// Added to the district's output for each specialist.
    pub citizen_yields: Yields,
    pub housing: i32,
    pub amenities: i32,
    pub defense: i32,
    pub outer_defense_hp: i32,
    pub modifiers: Vec<ModifierDef>,
}
