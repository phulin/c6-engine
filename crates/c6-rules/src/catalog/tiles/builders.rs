//! Stock builder, governor and Legion improvement rows.
use super::*;
use crate::GovernorPromotion;
use crate::resources::YieldRequirement::{Civic, Tech};
use c6_core::{CivicKind, ImprovementKind, TechKind};
pub(in crate::catalog) fn install(r: &mut Ruleset) {
    use Feature::{Floodplains, GeothermalFissure, Rainforest, Reef, VolcanicSoil, Woods};
    use ImprovementNeighbor::{District, Improvement, SeaResource};
    let feature = |f| (f, None);
    let volcanic = feature(VolcanicSoil);
    let food = Yields::whole(1, 0, 0, 0, 0, 0);
    let production = Yields::whole(0, 1, 0, 0, 0, 0);
    let culture = Yields::whole(0, 0, 0, 0, 1, 0);
    let row = |neighbor, required, yields, required_progress, obsolete| ImprovementAdjacency {
        neighbor,
        required,
        yields,
        required_progress,
        obsolete,
    };
    let seastead = c6_core::ImprovementKind::Seastead;
    if let Some(d) = r.districts.iter_mut().find(|d| d.key == "observatory") {
        d.science_improvements = Some((ImprovementKind::Farm, ImprovementKind::Plantation));
    }
    for imp in &mut r.improvements {
        use c6_core::DistrictKind as D;
        let science = Yields::whole(0, 0, 0, 1, 0, 0);
        let gold = Yields::whole(0, 0, 1, 0, 0, 0);
        let parts = Some(Tech(TechKind::ReplaceableParts));
        match imp.key.as_str() {
            "chateau" => {
                imp.excludes_adjacent_copy = true;
                imp.requires_adjacent_bonus_or_luxury = true;
                imp.appeal = 1;
                imp.valid_features.push(feature(Floodplains));
                imp.culture_tourism_tech = Some(TechKind::Flight);
            }
            "mission" => {
                imp.district_yields = vec![(D::Campus, science), (D::HolySite, science)];
                imp.bonus_yields
                    .push((Civic(CivicKind::CulturalHeritage), science + science));
            }
            "stepwell" => {
                imp.clear_site_hills = Some(0);
                imp.excludes_adjacent_copy = true;
                imp.housing_tech = Some(TechKind::Sanitation);
                imp.bonus_yields = vec![
                    (Civic(CivicKind::Feudalism), Yields::whole(0, 0, 0, 0, 0, 1)),
                    (Civic(CivicKind::ProfessionalSports), food),
                ];
            }
            "ziggurat" => {
                imp.clear_site_hills = Some(0);
                imp.valid_features.push(feature(Floodplains));
                imp.bonus_yields
                    .push((Civic(CivicKind::NaturalHistory), culture));
                imp.culture_tourism_tech = Some(TechKind::Flight);
            }
            "pyramid" => {
                imp.valid_features.push(feature(Floodplains));
                imp.district_yields = vec![
                    (D::Campus, science),
                    (D::CityCenter, food),
                    (D::CommercialHub, gold),
                    (D::Harbor, gold),
                    (D::HolySite, Yields::whole(0, 0, 0, 0, 0, 1)),
                    (D::IndustrialZone, production),
                    (D::TheaterSquare, culture),
                ];
            }
            "chemamull" => imp.culture_tourism_tech = Some(TechKind::Flight),
            "golf_course" => {
                imp.housing_civic = Some(CivicKind::Globalization);
                imp.amenities = 2;
                imp.appeal = 1;
                imp.district_yields =
                    vec![(D::CityCenter, culture), (D::EntertainmentComplex, culture)];
                imp.culture_tourism_tech = Some(TechKind::Flight);
            }
            "polder" => {
                imp.bonus_yields.push((
                    Civic(CivicKind::CivilEngineering),
                    Yields::whole(0, 0, 4, 0, 0, 0),
                ));
                imp.adjacency = vec![
                    row(Improvement(imp.kind), 1, food, None, None),
                    row(Improvement(imp.kind), 1, food + production, parts, None),
                ];
            }
            "open_air_museum" => imp.unconditional_culture_tourism = true,
            "terrace_farm" => {
                imp.valid_features.push(volcanic);
                imp.adjacency = vec![
                    row(
                        ImprovementNeighbor::TerrainMask(terrain_mask(&[Terrain::Mountain])),
                        1,
                        food,
                        None,
                        None,
                    ),
                    row(
                        Improvement(imp.kind),
                        2,
                        food,
                        Some(Civic(CivicKind::Feudalism)),
                        parts,
                    ),
                    row(Improvement(imp.kind), 1, food, parts, None),
                    row(
                        District(D::Aqueduct),
                        1,
                        production + production,
                        None,
                        None,
                    ),
                ];
            }
            "maori_pa" => imp.exclusive_builder = Some(c6_core::UnitKind::MaoriToa),
            "hacienda" => {
                let rapid = Some(Civic(CivicKind::RapidDeployment));
                imp.adjacency = vec![
                    row(
                        Improvement(ImprovementKind::Plantation),
                        2,
                        food,
                        None,
                        parts,
                    ),
                    row(
                        Improvement(ImprovementKind::Plantation),
                        1,
                        food,
                        parts,
                        None,
                    ),
                    row(Improvement(imp.kind), 2, production, None, rapid),
                    row(Improvement(imp.kind), 1, production, rapid, None),
                ];
            }
            "farm" => {
                imp.allowed_terrains = terrain_mask(&[Terrain::Grassland, Terrain::Plains]);
                imp.valid_features = vec![volcanic, feature(Floodplains)];
                imp.hills_civic = Some(CivicKind::CivilEngineering);
                let parts = Some(Tech(TechKind::ReplaceableParts));
                imp.adjacency.push(row(
                    Improvement(ImprovementKind::Farm),
                    2,
                    food,
                    Some(Civic(CivicKind::Feudalism)),
                    parts,
                ));
                imp.adjacency.push(row(
                    Improvement(ImprovementKind::Farm),
                    1,
                    food,
                    parts,
                    None,
                ));
            }
            "mine" => imp.valid_features.push(volcanic),
            "lumber_mill" => {
                imp.allowed_terrains = 0;
                imp.valid_features =
                    vec![feature(Woods), (Rainforest, Some(CivicKind::Mercantilism))];
                for key in [TechKind::Steel, TechKind::Cybernetics] {
                    imp.bonus_yields.push((Tech(key), production));
                }
            }
            "fort" | "roman_fort" | "missile_silo" | "airstrip" | "beach_resort" => {
                imp.valid_features.push(volcanic);
                if imp.key == "roman_fort" {
                    imp.exclusive_builder = Some(c6_core::UnitKind::RomanLegion);
                }
                if imp.silo || imp.air_slots > 0 || imp.seaside_resort {
                    imp.clear_site_hills = Some(0);
                }
            }
            "wind_farm" | "offshore_wind_farm" => imp.renewable_power = 2,
            "geothermal_plant" => {
                imp.renewable_power = 4;
                imp.valid_features.push(feature(GeothermalFissure));
                imp.allowed_terrains = 0;
            }
            "solar_farm" => {
                imp.renewable_power = 2;
                imp.clear_site_hills = Some(0);
            }
            "kampung" => {
                imp.civilization = Some(crate::Civilization::Indonesia);
                imp.adjacent_sea_resource = true;
                imp.adjacency.push(row(
                    Improvement(ImprovementKind::FishingBoats),
                    1,
                    food,
                    None,
                    None,
                ));
                imp.production_civic = Some(CivicKind::CivilEngineering);
                imp.housing_tech = Some(TechKind::MassProduction);
                imp.food_tourism_tech = Some(TechKind::Flight);
            }
            "ice_hockey_rink" => {
                imp.civilization = Some(crate::Civilization::Canada);
                imp.prereq_civic = Some(CivicKind::Colonialism);
                imp.culture_tourism_tech = Some(TechKind::Flight);
                imp.appeal = 2;
                imp.amenities = 1;
                imp.bonus_yields.push((
                    Civic(CivicKind::ProfessionalSports),
                    Yields::whole(2, 2, 0, 0, 0, 0),
                ));
                imp.adjacency.push(row(
                    ImprovementNeighbor::TerrainMask(imp.allowed_terrains),
                    1,
                    culture,
                    None,
                    None,
                ));
                let stadium = c6_core::BuildingKind::Stadium;
                imp.adjacency.push(row(
                    ImprovementNeighbor::AdjacentBuilding(stadium),
                    1,
                    Yields::whole(0, 0, 0, 0, 4, 0),
                    None,
                    None,
                ));
            }
            "rock_hewn_church" => {
                imp.civilization = Some(crate::Civilization::Ethiopia);
                imp.prereq_civic = Some(CivicKind::DramaAndPoetry);
                imp.excludes_adjacent_copy = true;
                imp.valid_features.push(volcanic);
                imp.appeal = 1;
                imp.disaster_resistant = true;
                imp.faith_tourism_tech = Some(TechKind::Flight);
                for neighbor in [
                    ImprovementNeighbor::Hills,
                    ImprovementNeighbor::TerrainMask(terrain_mask(&[Terrain::Mountain])),
                ] {
                    imp.adjacency.push(row(neighbor, 1, imp.yields, None, None));
                }
            }
            "kurgan" => {
                imp.civilization = Some(crate::Civilization::Scythia);
                imp.clear_site_hills = Some(0);
                imp.faith_tourism_tech = Some(TechKind::Flight);
                let stirrups = Some(Tech(TechKind::Stirrups));
                for (amount, requires, obsolete) in [(1, None, stirrups), (2, stirrups, None)] {
                    imp.adjacency.push(row(
                        Improvement(ImprovementKind::Pasture),
                        1,
                        Yields::whole(0, 0, 0, 0, 0, amount),
                        requires,
                        obsolete,
                    ));
                }
            }
            "sphinx" => {
                imp.civilization = Some(crate::Civilization::Egypt);
                imp.prereq_civic = Some(CivicKind::Craftsmanship);
                imp.excludes_adjacent_copy = true;
                imp.valid_features.push(feature(Floodplains));
                imp.clear_site_hills = Some(imp.allowed_terrains);
                imp.appeal = 2;
                imp.bonus_yields
                    .push((Civic(CivicKind::NaturalHistory), culture));
                imp.culture_tourism_tech = Some(TechKind::Flight);
                imp.adjacency.push(row(
                    ImprovementNeighbor::OnFeature(Floodplains),
                    1,
                    culture,
                    None,
                    None,
                ));
                imp.adjacency.push(row(
                    ImprovementNeighbor::AdjacentWonder,
                    1,
                    Yields::whole(0, 0, 0, 0, 0, 2),
                    None,
                    None,
                ));
            }
            "mekewap" => {
                use ImprovementNeighbor::{AnyAdjacentResource, Resource};
                use ResourceClass::{Bonus, Luxury};
                imp.civilization = Some(crate::Civilization::Cree);
                imp.requires_adjacent_bonus_or_luxury = true;
                imp.excludes_adjacent_copy = true;
                imp.clear_site_hills = Some(imp.allowed_terrains);
                imp.production_civic = Some(CivicKind::CivilService);
                imp.housing_civic = imp.production_civic;
                let conservation = Some(Civic(CivicKind::Conservation));
                let cartography = Some(Tech(TechKind::Cartography));
                let gold = Yields::whole(0, 0, 1, 0, 0, 0);
                imp.adjacency.extend([
                    row(Resource(Bonus), 2, food, None, conservation),
                    row(Resource(Bonus), 1, food, conservation, None),
                    row(AnyAdjacentResource(Luxury), 1, gold, None, None),
                    row(Resource(Luxury), 1, gold + gold, cartography, None),
                ]);
            }
            "fishery" => {
                imp.governor = Some((GovernorPromotion::Aquaculture, production));
                imp.adjacency.push(row(SeaResource, 1, food, None, None));
            }
            "city_park" => {
                imp.governor = Some((
                    GovernorPromotion::ParksAndRecreation,
                    Yields::whole(0, 0, 0, 0, 3, 0),
                ));
                imp.prereq_civic = Some(CivicKind::GamesAndRecreation);
                imp.excludes_adjacent_copy = true;
                imp.appeal = 2;
                imp.water_amenity = true;
                imp.culture_tourism_tech = Some(TechKind::Flight);
            }
            "seastead" => {
                imp.excludes_adjacent_copy = true;
                imp.unconditional_culture_tourism = true;
                imp.adjacency.push(row(
                    Improvement(ImprovementKind::FishingBoats),
                    1,
                    production,
                    None,
                    None,
                ));
                imp.adjacency.push(row(
                    ImprovementNeighbor::Feature(Reef),
                    1,
                    culture,
                    None,
                    None,
                ));
            }
            "fishing_boats" => {
                imp.adjacency
                    .push(row(Improvement(seastead), 1, production, None, None))
            }
            _ => {}
        }

        if imp.kind == ImprovementKind::Farm || imp.kind == ImprovementKind::Mine {
            for d in &r.districts {
                let y = match (imp.kind == ImprovementKind::Farm, d.key.as_str()) {
                    (true, "observatory") => production,
                    (true, "seowon") => food,
                    (false, "seowon") => Yields::whole(0, 0, 0, 1, 0, 0),
                    _ => continue,
                };
                imp.adjacency.push(row(District(d.kind), 1, y, None, None));
            }
        }
    }
}
