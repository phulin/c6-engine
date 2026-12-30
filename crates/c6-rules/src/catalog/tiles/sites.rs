//! Gathering Storm improvements made available through city-states.
use super::*;
use crate::{CityState, CityState::*, resources::YieldRequirement::*};

pub(super) struct Site {
    pub city: CityState,
    pub key: &'static str,
    pub name: &'static str,
    pub yields: Yields,
    pub housing: i32,
    pub defense: i32,
    pub plunder: PlunderKind,
    pub terrain: u8,
    pub flat: bool,
    pub isolated: bool,
    pub feature: Option<Feature>,
}

pub(super) fn rows() -> [Site; 9] {
    use Terrain::*;
    let land = terrain_mask(&[Grassland, Plains, Desert, Tundra, Snow]);
    let no_snow = terrain_mask(&[Grassland, Plains, Desert, Tundra]);
    let site = |city, key, name, yields| Site {
        city,
        key,
        name,
        yields,
        housing: 0,
        defense: 0,
        plunder: PlunderKind::Faith,
        terrain: land,
        flat: false,
        isolated: true,
        feature: None,
    };
    [
        Site {
            housing: 100,
            ..site(
                Armagh,
                "monastery",
                "Monastery",
                Yields::whole(0, 0, 0, 0, 0, 2),
            )
        },
        Site {
            defense: 4,
            ..site(
                Granada,
                "alcazar",
                "Alcázar",
                Yields::whole(0, 0, 0, 0, 2, 0),
            )
        },
        Site {
            isolated: false,
            terrain: no_snow,
            feature: Some(Feature::VolcanicSoil),
            ..site(
                LaVenta,
                "colossal_head",
                "Colossal Head",
                Yields::whole(0, 0, 0, 0, 0, 2),
            )
        },
        Site {
            terrain: no_snow,
            flat: true,
            feature: Some(Feature::Floodplains),
            housing: 100,
            plunder: PlunderKind::Heal,
            ..site(
                Cahokia,
                "mound",
                "Cahokia Mounds",
                Yields::whole(0, 0, 3, 0, 0, 0),
            )
        },
        Site {
            terrain: terrain_mask(&[Desert]),
            flat: true,
            isolated: false,
            ..site(Nazca, "nazca_line", "Nazca Line", Yields::ZERO)
        },
        Site {
            terrain: terrain_mask(&[Grassland, Plains]),
            isolated: false,
            feature: Some(Feature::VolcanicSoil),
            ..site(RapaNui, "moai", "Moai", Yields::whole(0, 0, 0, 0, 1, 0))
        },
        Site {
            flat: true,
            ..site(Caguana, "batey", "Batey", Yields::whole(0, 0, 0, 0, 1, 0))
        },
        Site {
            flat: true,
            housing: 100,
            ..site(
                Nalanda,
                "mahavihara",
                "Mahavihara",
                Yields::whole(0, 0, 0, 2, 0, 0),
            )
        },
        Site {
            plunder: PlunderKind::Gold,
            ..site(
                Samarkand,
                "trading_dome",
                "Trading Dome",
                Yields::whole(0, 0, 2, 0, 0, 0),
            )
        },
    ]
}

pub(in crate::catalog) fn install(r: &mut Ruleset) {
    use ImprovementNeighbor::{
        Coastal, District, Improvement, OwnedDistrict, Resource, VolcanicSoilNearby,
    };
    let tech = |key: &str| r.techs.iter().find(|t| t.key == key).unwrap().kind;
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).unwrap().kind;
    let flight = Some(tech("flight"));
    let culture = Yields::whole(0, 0, 0, 0, 1, 0);
    let faith = Yields::whole(0, 0, 0, 0, 0, 1);
    let food = Yields::whole(1, 0, 0, 0, 0, 0);
    let science = Yields::whole(0, 0, 0, 1, 0, 0);
    for d in &mut r.improvements {
        let row = |neighbor, required, yields, required_progress, obsolete| ImprovementAdjacency {
            neighbor,
            required,
            yields,
            required_progress,
            obsolete,
        };
        match d.city_state {
            Some(Armagh) => {
                d.housing_civic = Some(civic("colonialism"));
                d.religious_healing = 15;
                d.adjacency.push(row(OwnedDistrict, 2, faith, None, None));
            }
            Some(Granada) => {
                d.grant_fortification = 2;
                d.science_from_appeal_percent = 50;
                d.culture_tourism_tech = flight;
            }
            Some(LaVenta) => {
                d.faith_tourism_tech = flight;
                let humanism = Some(Civic(civic("humanism")));
                for f in [Feature::Woods, Feature::Rainforest] {
                    let source = ImprovementNeighbor::Feature(f);
                    d.adjacency.push(row(source, 2, faith, None, humanism));
                    d.adjacency.push(row(source, 1, faith, humanism, None));
                }
            }
            Some(Cahokia) => {
                d.amenity_limit_civic = Some(civic("natural_history"));
                d.housing_civic = Some(civic("cultural_heritage"));
                let parts = Some(Tech(tech("replaceable_parts")));
                d.adjacency.push(row(
                    OwnedDistrict,
                    2,
                    food,
                    Some(Civic(civic("feudalism"))),
                    parts,
                ));
                d.adjacency.push(row(OwnedDistrict, 1, food, parts, None));
            }
            Some(Nazca) => {
                d.appeal = 1;
                d.unworkable = true;
                d.nazca_unlocks = Some((civic("civil_service"), tech("mass_production")));
            }
            Some(RapaNui) => {
                d.culture_tourism_tech = flight;
                d.excludes_adjacent_woods_and_rainforest = true;
                let fairs = Some(Civic(c6_core::CivicKind::MedievalFaires));
                d.adjacency
                    .push(row(Improvement(d.kind), 2, culture, None, fairs));
                d.adjacency
                    .push(row(Improvement(d.kind), 1, culture, fairs, None));
                d.adjacency.push(row(Coastal, 1, culture, None, None));
                d.adjacency
                    .push(row(VolcanicSoilNearby, 1, culture + culture, None, None));
            }
            Some(Caguana) => {
                d.culture_tourism_tech = flight;
                let exploration = Some(Civic(civic("exploration")));
                for source in [
                    Resource(ResourceClass::Bonus),
                    District(c6_core::DistrictKind::EntertainmentComplex),
                ] {
                    d.adjacency.push(row(source, 1, culture, None, exploration));
                    d.adjacency
                        .push(row(source, 1, culture + culture, exploration, None));
                }
            }
            Some(Nalanda) => {
                let theory = Some(Tech(tech("scientific_theory")));
                for district in &r.districts {
                    let source = District(district.kind);
                    match district.key.as_str() {
                        "holy_site" | "lavra" => {
                            d.adjacency.push(row(source, 1, faith, None, None))
                        }
                        "campus" | "observatory" => {
                            d.adjacency.push(row(source, 1, science, None, theory));
                            d.adjacency
                                .push(row(source, 1, science + science, theory, None));
                        }
                        _ => {}
                    }
                }
            }
            Some(Samarkand) => d.adjacency.push(row(
                Resource(ResourceClass::Luxury),
                1,
                Yields::whole(0, 0, 1, 0, 0, 0),
                None,
                None,
            )),
            _ => {}
        }
    }
}
