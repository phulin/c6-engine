//! Eligible stock targets in ballot collection order.
use crate::Ruleset;
use c6_core::{BuildingKind, DistrictKind, GovernmentKind, ProjectKind, ResourceKind};
impl Ruleset {
    pub fn congress_luxuries(&self) -> impl Iterator<Item = ResourceKind> + '_ {
        self.distribution
            .iter()
            .filter(|d| d.frequency > 0 || d.sea_frequency > 0)
            .map(|d| d.kind)
            .filter(|&k| self.resources[k.index()].class == crate::ResourceClass::Luxury)
    }
    pub fn congress_districts(&self) -> impl Iterator<Item = DistrictKind> + '_ {
        [
            "city_center",
            "holy_site",
            "campus",
            "encampment",
            "harbor",
            "aerodrome",
            "commercial_hub",
            "entertainment_complex",
            "theater_square",
            "industrial_zone",
            "government",
            "water_entertainment_complex",
            "preserve",
            "diplomatic_quarter",
        ]
        .into_iter()
        .filter_map(|key| self.districts.iter().find(|d| d.key == key).map(|d| d.kind))
    }
    pub fn congress_projects(&self) -> impl Iterator<Item = ProjectKind> + '_ {
        [
            "earth_satellite",
            "moon_landing",
            "manhattan_project",
            "operation_ivy",
            "build_nuclear_device",
            "build_thermonuclear_device",
            "mars_colony",
            "exoplanet",
            "lagrange_laser",
            "terrestrial_laser",
        ]
        .into_iter()
        .filter_map(|key| self.projects.iter().find(|d| d.key == key).map(|d| d.kind))
    }
    pub fn congress_plants(&self) -> impl Iterator<Item = BuildingKind> + '_ {
        // The original Power Plant became nuclear in XP2 and retains
        // its earlier building index for both the ballot and tied votes.
        let mut plants: Vec<_> = self
            .buildings
            .iter()
            .filter(|b| b.plant.is_some())
            .collect();
        plants.sort_unstable_by_key(|b| b.collection_index);
        plants.into_iter().map(|b| b.kind)
    }
    pub fn congress_governments(&self) -> impl Iterator<Item = GovernmentKind> + '_ {
        [
            "autocracy",
            "oligarchy",
            "classical_republic",
            "monarchy",
            "theocracy",
            "merchant_republic",
            "fascism",
            "communism",
            "democracy",
            "corporate_libertarianism",
            "digital_democracy",
            "synthetic_technocracy",
        ]
        .into_iter()
        .filter_map(|key| {
            self.governments
                .iter()
                .find(|d| d.key == key && d.wildcard_slots > 0)
                .map(|d| d.kind)
        })
    }
}

/// The seven targetless, scored discussions in regular XP2 sessions.
/// The discussion collection determines the order of the uniform draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CompetitionKind {
    NobelLiterature,
    NobelPeace,
    NobelPhysics,
    ClimateAccords,
    WorldGames,
    SpaceStation,
    WorldsFair,
}

impl CompetitionKind {
    pub const ALL: [Self; 7] = [
        Self::NobelLiterature,
        Self::NobelPeace,
        Self::NobelPhysics,
        Self::ClimateAccords,
        Self::WorldGames,
        Self::SpaceStation,
        Self::WorldsFair,
    ];
    /// EmergencyAlliances rows, independent of the ballot collection.
    pub const INCIDENT_ORDER: [Self; 7] = [
        Self::NobelLiterature,
        Self::NobelPeace,
        Self::NobelPhysics,
        Self::WorldsFair,
        Self::SpaceStation,
        Self::ClimateAccords,
        Self::WorldGames,
    ];

    pub fn eligible(self, era: crate::Era, nobel: bool) -> bool {
        use crate::Era::*;
        match self {
            Self::NobelLiterature | Self::NobelPeace | Self::NobelPhysics => {
                nobel && era >= Industrial
            }
            Self::ClimateAccords => era >= Information,
            Self::WorldGames => era >= Atomic,
            Self::SpaceStation => era >= Future,
            Self::WorldsFair => era == Modern,
        }
    }
}

impl crate::LeaderDef {
    pub fn enables_nobel_prizes(&self) -> bool {
        self.civilization == crate::Civilization::Sweden
    }
}

impl crate::BuildingDef {
    pub fn physics_prize_yield(&self, university: u16, lab: u16) -> i32 {
        match self.key.as_str() {
            "university" => i32::from(university),
            "research_lab" => i32::from(lab),
            _ => 0,
        }
    }
}
impl crate::DistrictDef {
    pub fn games_tourism(
        &self,
        campus: u16,
        venue: u16,
        has: impl Fn(crate::RegionalGroup) -> bool,
    ) -> i32 {
        match self.key.as_str() {
            "campus" => i32::from(campus),
            "entertainment_complex" if has(crate::RegionalGroup::Stadium) => i32::from(venue),
            "water_entertainment_complex" if has(crate::RegionalGroup::AquaticsCenter) => {
                i32::from(venue)
            }
            _ => 0,
        }
    }
}
