//! Standard XP2 archaeology definitions.
use crate::{Era, Feature, ResourceClass, ResourceDef, Ruleset, Terrain};
use c6_core::{BuildingKind, CivicKind, ImprovementKind, ResourceKind, UnitKind, Yields};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archaeology {
    pub archaeologist: UnitKind,
    pub museum: BuildingKind,
    pub history: CivicKind,
    pub heritage: CivicKind,
    pub combustion: c6_core::TechKind,
    pub antiquity: ResourceKind,
    pub shipwreck: ResourceKind,
}

/// GREATWORK_ARTIFACT_1 through _25, in definition order.
pub const ARTIFACTS_PER_ERA: usize = 5;

pub fn artifact_era(kind: u8) -> Option<Era> {
    [
        Era::Ancient,
        Era::Classical,
        Era::Medieval,
        Era::Renaissance,
        Era::Industrial,
    ]
    .get(usize::from(kind) / ARTIFACTS_PER_ERA)
    .copied()
}

pub(crate) fn install(r: &mut Ruleset) {
    let civic = |name: &str| r.civics.iter().find(|d| d.key == name).unwrap().kind;
    let history = civic("natural_history");
    let heritage = civic("cultural_heritage");
    let mut site = |sea_resource: bool, key: &str, name: &str, reveal| {
        let kind = ResourceKind::new(r.resources.len() as u16);
        r.resources.push(ResourceDef {
            kind,
            key: key.into(),
            name: name.into(),
            class: ResourceClass::Artifact,
            sea_resource,
            water_improvement: None,
            reveal_civic: Some(reveal),
            reveal_tech: None,
            amenities: 0,
            co2_per_resource: 0,
            extraction: 0,
            harvest: None,
            improvement: ImprovementKind::NONE,
            yields: Yields::ZERO,
        });
        kind
    };
    r.archaeology = Some(Archaeology {
        combustion: r.techs.iter().find(|d| d.key == "combustion").unwrap().kind,
        archaeologist: r
            .units
            .iter()
            .find(|d| d.key == "archaeologist")
            .unwrap()
            .kind,
        museum: r
            .buildings
            .iter()
            .find(|d| d.key == "museum_artifact")
            .unwrap()
            .kind,
        history,
        heritage,
        antiquity: site(false, "antiquity_site", "Antiquity Site", history),
        shipwreck: site(true, "shipwreck", "Shipwreck", heritage),
    });
}

pub fn priority(terrain: Terrain, feature: Feature) -> u32 {
    let terrain = match terrain {
        Terrain::Grassland | Terrain::Plains | Terrain::Coast => 2,
        Terrain::Desert => 5,
        Terrain::Tundra => 3,
        Terrain::Snow => 1,
        _ => 0,
    };
    terrain
        + match feature {
            Feature::Rainforest => 5,
            Feature::Woods | Feature::Marsh | Feature::Oasis => 2,
            Feature::Floodplains | Feature::GeothermalFissure | Feature::VolcanicSoil => 1,
            f if f.fire_affected() => 1,
            _ => 0,
        }
}
