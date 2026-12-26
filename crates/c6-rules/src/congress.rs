//! Eligible stock targets in ballot collection order.
use crate::Ruleset;
use c6_core::{BuildingKind, DistrictKind, GovernmentKind, ProjectKind, ResourceKind};
impl Ruleset {
    pub fn congress_luxuries(&self) -> impl Iterator<Item = ResourceKind> + '_ {
        ["diamonds", "silk", "wine"]
            .into_iter()
            .filter_map(|key| self.resources.iter().find(|d| d.key == key).map(|d| d.kind))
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
        ["coal_power_plant", "oil_power_plant", "nuclear_power_plant"]
            .into_iter()
            .filter_map(|key| self.buildings.iter().find(|d| d.key == key).map(|d| d.kind))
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
