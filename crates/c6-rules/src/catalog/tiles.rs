mod production;
pub(super) use production::production_resources;
pub(super) mod builders;
pub(super) mod sites;
use super::*;
pub(super) fn install(r: &mut Ruleset) {
    let tech = |key: &str| {
        r.techs
            .iter()
            .find(|t| t.key == key)
            .expect("stock tech")
            .kind
    };
    let pottery = tech("pottery");
    let animal_husbandry = tech("animal_husbandry");
    let mining = tech("mining");
    let sailing = tech("sailing");
    let irrigation = tech("irrigation");
    let masonry = tech("masonry");
    let bronze_working = tech("bronze_working");
    let siege = tech("siege_tactics");
    let construction = tech("construction");
    let rocketry = tech("rocketry");
    let celestial_navigation = tech("celestial_navigation");
    // --- Improvements ---
    let land = terrain_mask(&[
        Terrain::Grassland,
        Terrain::Plains,
        Terrain::Desert,
        Terrain::Tundra,
        Terrain::Snow,
    ]);
    let fertile = terrain_mask(&[Terrain::Grassland, Terrain::Plains, Terrain::Desert]);
    let water = terrain_mask(&[Terrain::Coast, Terrain::Ocean]);

    let mut add_imp = |key: &str,
                       name: &str,
                       tech: Option<TechKind>,
                       yields: Yields,
                       housing_hundredths: i32,
                       defense: i32,
                       plunder: PlunderKind,
                       hills: bool,
                       water_only: bool,
                       allowed: u8|
     -> ImprovementKind {
        let kind = ImprovementKind::new(r.improvements.len() as u16);
        r.improvements.push(ImprovementDef {
            one_per_city: key == "ice_hockey_rink",
            city_state: None,
            exclusive_builder: None,
            only_open_borders: false,
            adjacent_land: false,
            requires_adjacent_bonus_or_luxury: false,
            removable: true,
            valid_features: Vec::new(),
            hills_civic: None,
            governor: None,
            water_amenity: false,
            unconditional_culture_tourism: false,
            excludes_adjacent_woods_and_rainforest: false,
            unworkable: false,
            religious_healing: 0,
            science_from_appeal_percent: 0,
            faith_tourism_tech: None,
            amenity_limit_civic: None,
            housing_civic: None,
            nazca_unlocks: None,
            renewable_power: 0,
            civilization: None,
            adjacent_sea_resource: false,
            adjacency: Vec::new(),
            clear_site_hills: None,
            production_civic: None,
            housing_tech: None,
            food_tourism_tech: None,
            culture_tourism_tech: None,
            district_yields: Vec::new(),
            build_on_frontier: key == "great_wall",
            build_in_line: key == "great_wall",
            excludes_adjacent_copy: false,
            seaside_resort: key == "beach_resort",
            appeal_tourism: matches!(key, "beach_resort" | "ski_resort"),
            adjacent_build: matches!(key, "mountain_tunnel" | "ski_resort"),
            amenities: i32::from(key == "ski_resort"),
            drought_vulnerable: matches!(
                key,
                "camp"
                    | "farm"
                    | "pasture"
                    | "plantation"
                    | "mound"
                    | "terrace_farm"
                    | "outback_station"
                    | "mekewap"
                    | "hacienda"
            ),
            prevents_drought: key == "stepwell",
            disaster_resistant: matches!(
                key,
                "mountain_tunnel" | "mountain_road" | "ski_resort" | "great_wall"
            ),
            air_slots: if key == "airstrip" { 3 } else { 0 },
            grant_fortification: if matches!(key, "fort" | "roman_fort" | "great_wall") {
                2
            } else {
                0
            },
            neutral_site: matches!(key, "fort" | "roman_fort" | "airstrip" | "mountain_tunnel"),
            engineer_only: matches!(
                key,
                "fort" | "missile_silo" | "mountain_tunnel" | "airstrip"
            ),
            // Stock forts provide defense and fortification but have no movement damage.
            movement_damage: 0,
            adjacent_movement_damage: 0,
            tunnel: key == "mountain_tunnel",
            silo: key == "missile_silo",
            mine: key == "mine",
            quarry: key == "quarry",
            lumber_mill: key == "lumber_mill",
            appeal: if matches!(
                key,
                "mine" | "quarry" | "airstrip" | "oil_well" | "offshore_oil_rig"
            ) {
                -1
            } else {
                0
            },
            bonus_yields: Vec::new(),
            requires_resource: matches!(
                key,
                "oil_well"
                    | "offshore_oil_rig"
                    | "camp"
                    | "plantation"
                    | "pasture"
                    | "quarry"
                    | "fishing_boats"
            ),
            kind,
            key: key.into(),
            name: name.into(),
            prereq_tech: tech,
            prereq_civic: None,
            yields,
            housing_hundredths,
            defense_bonus: defense,
            plunder,
            plunder_amount: plunder.stock_amount(),
            requires_hills: hills,
            water_only,
            allowed_terrains: allowed,
            modifiers: Vec::new(),
        });
        kind
    };

    let steam = Some(tech("steam_power"));
    // key, name, technology, yields, housing, defense, plunder, hills, water, terrain
    #[rustfmt::skip]
    let improvements = [
        ("farm", "Farm", None, Yields::whole(1, 0, 0, 0, 0, 0), 50, 0, PlunderKind::Heal, false, false, fertile),
        ("mine", "Mine", Some(mining), Yields::whole(0, 1, 0, 0, 0, 0), 0, 0, PlunderKind::Gold, true, false, land),
        ("quarry", "Quarry", Some(mining), Yields::whole(0, 1, 0, 0, 0, 0), 0, 0, PlunderKind::Faith, false, false, land),
        ("pasture", "Pasture", Some(animal_husbandry), Yields::whole(0, 1, 0, 0, 0, 0), 50, 0, PlunderKind::Faith, false, false, land),
        ("camp", "Camp", Some(animal_husbandry), Yields::whole(0, 0, 2, 0, 0, 0), 50, 0, PlunderKind::Faith, false, false, land),
        ("plantation", "Plantation", Some(irrigation), Yields::whole(0, 0, 2, 0, 0, 0), 50, 0, PlunderKind::Faith, false, false, land),
        ("fishing_boats", "Fishing Boats", Some(sailing), Yields::whole(1, 0, 0, 0, 0, 0), 50, 0, PlunderKind::Heal, false, true, water),
        ("lumber_mill", "Lumber Mill", Some(construction), Yields::whole(0, 2, 0, 0, 0, 0), 0, 0, PlunderKind::Gold, false, false, land),
        ("fort", "Fort", Some(siege), Yields::ZERO, 0, 4, PlunderKind::None, false, false, land),
        ("oil_well", "Oil Well", Some(tech("refining")), Yields::whole(0, 2, 0, 0, 0, 0), 0, 0, PlunderKind::Gold, false, false, land),
        ("mountain_tunnel", "Mountain Tunnel", Some(tech("chemistry")), Yields::ZERO, 0, 0, PlunderKind::None, false, false, terrain_mask(&[Terrain::Mountain])),
        ("missile_silo", "Missile Silo", Some(rocketry), Yields::ZERO, 0, 0, PlunderKind::None, false, false, land),
        ("beach_resort", "Seaside Resort", Some(tech("radio")), Yields::ZERO, 0, 0, PlunderKind::Gold, false, false, fertile),
        ("airstrip", "Airstrip", Some(tech("flight")), Yields::ZERO, 0, 0, PlunderKind::None, false, false, land),
        ("kampung", "Kampung", Some(tech("shipbuilding")), Yields::whole(0, 1, 0, 0, 0, 0), 100, 0, PlunderKind::Heal, false, true, terrain_mask(&[Terrain::Coast])),
        ("solar_farm", "Solar Farm", Some(tech("satellites")), Yields::whole(0, 1, 1, 0, 0, 0), 0, 0, PlunderKind::Gold, false, false, terrain_mask(&[ Terrain::Grassland, Terrain::Plains, Terrain::Desert, Terrain::Tundra])),
        ("outback_station", "Outback Station", None, Yields::whole(1, 1, 0, 0, 0, 0), 50, 0, PlunderKind::Heal, false, false, fertile),
        ("offshore_oil_rig", "Offshore Oil Rig", Some(tech("plastics")), Yields::whole(0, 2, 0, 0, 0, 0), 0, 0, PlunderKind::Gold, false, true, water),
        ("pairidaeza", "Pairidaeza", None, Yields::whole(0, 0, 2, 0, 1, 0), 0, 0, PlunderKind::Faith, false, false, fertile),
        ("geothermal_plant", "Geothermal Plant", Some(tech("synthetic_materials")), Yields::whole(0, 2, 0, 1, 0, 0), 0, 0, PlunderKind::Gold, false, false, land),
        ("ski_resort", "Ski Resort", None, Yields::ZERO, 0, 0, PlunderKind::None, false, false, terrain_mask(&[Terrain::Mountain])),
    ];
    for (key, name, tech, yields, housing, defense, plunder, hills, water, terrain) in improvements
    {
        add_imp(
            key, name, tech, yields, housing, defense, plunder, hills, water, terrain,
        );
    }
    let sites = sites::rows();
    for row in &sites {
        add_imp(
            row.key,
            row.name,
            None,
            row.yields,
            row.housing,
            row.defense,
            row.plunder,
            false,
            false,
            row.terrain,
        );
    }
    #[rustfmt::skip]
    let later_improvements = [
        ("feitoria", "Feitoria", None, Yields::whole(0, 1, 4, 0, 0, 0), 0, 0, PlunderKind::None, false, true, terrain_mask(&[Terrain::Coast])),
        ("fishery", "Fishery", Some(sailing), Yields::whole(1, 0, 0, 0, 0, 0), 50, 0, PlunderKind::Heal, false, true, terrain_mask(&[Terrain::Coast])),
        ("city_park", "City Park", None, Yields::whole(0, 0, 0, 0, 1, 0), 0, 0, PlunderKind::Heal, false, false, land),
        ("wind_farm", "Wind Farm", Some(tech("composites")), Yields::whole(0, 1, 2, 0, 0, 0), 0, 0, PlunderKind::Gold, true, false, land),
        ("offshore_wind_farm", "Offshore Wind Farm", Some(tech("predictive_systems")), Yields::whole(0, 2, 0, 0, 0, 0), 0, 0, PlunderKind::Gold, false, true, terrain_mask(&[Terrain::Coast])),
        ("seastead", "Seastead", Some(tech("seasteads")), Yields::whole(2, 0, 0, 0, 0, 0), 200, 0, PlunderKind::Heal, false, true, water),
        ("roman_fort", "Roman Fort", None, Yields::ZERO, 0, 4, PlunderKind::None, false, false, land),
        ("great_wall", "Great Wall", Some(masonry), Yields::whole(0, 0, 2, 0, 0, 0), 0, 4, PlunderKind::Gold, false, false, land),
        ("mekewap", "Mekewap", Some(pottery), Yields::whole(0, 1, 0, 0, 0, 0), 100, 0, PlunderKind::Heal, false, false, land),
        ("sphinx", "Sphinx", None, Yields::whole(0, 0, 0, 0, 1, 1), 0, 0, PlunderKind::Faith, false, false, land & !terrain_mask(&[Terrain::Snow])),
        ("ice_hockey_rink", "Ice Hockey Rink", None, Yields::ZERO, 0, 0, PlunderKind::Heal, false, false, terrain_mask(&[Terrain::Tundra, Terrain::Snow])),
        ("rock_hewn_church", "Rock-Hewn Church", None, Yields::whole(0,0,0,0,0,1), 0, 0, PlunderKind::Faith, true, false, land),
        ("kurgan", "Kurgan", Some(animal_husbandry), Yields::whole(0, 0, 3, 0, 0, 1), 0, 0, PlunderKind::Faith, false, false, land),
    ];
    for (key, name, tech, yields, housing, defense, plunder, hills, water, terrain) in
        later_improvements
    {
        if key != "rock_hewn_church" || r.content.ethiopia {
            add_imp(
                key, name, tech, yields, housing, defense, plunder, hills, water, terrain,
            );
        }
    }
    if r.content.monopolies {
        let kind = add_imp(
            "industry",
            "Industry",
            Some(tech("currency")),
            Yields::whole(2, 2, 1, 0, 0, 0),
            0,
            0,
            PlunderKind::Gold,
            false,
            false,
            0,
        );
        let corporation = add_imp(
            "corporation",
            "Corporation",
            Some(tech("economics")),
            Yields::whole(4, 10, 3, 0, 0, 0),
            0,
            0,
            PlunderKind::Gold,
            false,
            false,
            0,
        );
        r.improvements[corporation.index()].requires_resource = true;
        r.improvements[kind.index()].requires_resource = true;
        r.industry = Some(IndustryRules {
            corporation,
            products: Vec::new(),
            unit_effects: Vec::new(),
            kind,
            effects: Vec::new(),
        });
    }
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).unwrap().kind;
    let farm = ids::improvement(r, "farm");
    let mine = ids::improvement(r, "mine");
    let quarry = ids::improvement(r, "quarry");
    let pasture = ids::improvement(r, "pasture");
    let plantation = ids::improvement(r, "plantation");
    let fishing_boats = ids::improvement(r, "fishing_boats");
    let oil_well = ids::improvement(r, "oil_well");
    let outback_station = ids::improvement(r, "outback_station");
    let pairidaeza = ids::improvement(r, "pairidaeza");
    let ski_resort = ids::improvement(r, "ski_resort");
    let feitoria = ids::improvement(r, "feitoria");
    let great_wall = ids::improvement(r, "great_wall");
    let def = &mut r.improvements[feitoria.index()];
    def.civilization = Some(crate::Civilization::Portugal);
    def.adjacent_land = true;
    def.requires_adjacent_bonus_or_luxury = true;
    def.excludes_adjacent_copy = true;
    def.clear_site_hills = Some(0);
    def.only_open_borders = true;
    def.removable = false;
    for (row, def) in sites
        .iter()
        .rev()
        .zip(r.improvements[..feitoria.index()].iter_mut().rev())
    {
        def.city_state = Some(row.city);
        def.excludes_adjacent_copy = row.isolated;
        def.clear_site_hills = Some(if row.flat { 0 } else { row.terrain });
        if let Some(feature) = row.feature {
            def.valid_features.push((feature, None));
        }
    }
    let def = &mut r.improvements[ski_resort.index()];
    def.prereq_civic = Some(civic("professional_sports"));
    def.excludes_adjacent_copy = true;
    def.clear_site_hills = Some(terrain_mask(&[Terrain::Mountain]));
    // Byzantium/Gaul adds Mines for every owner. XP2 reads the yield
    // difference directly, even for the row with ScalingFactor zero.
    for kind in [mine, pasture, plantation] {
        r.improvements[kind.index()].culture_tourism_tech = Some(tech("flight"));
    }
    let def = &mut r.improvements[pairidaeza.index()];
    def.prereq_civic = Some(civic("early_empire"));
    def.civilization = Some(crate::Civilization::Persia);
    def.clear_site_hills = Some(fertile);
    def.excludes_adjacent_copy = true;
    def.appeal = 1;
    let culture = Yields::whole(0, 0, 0, 0, 1, 0);
    def.bonus_yields.push((
        crate::resources::YieldRequirement::Civic(civic("diplomatic_service")),
        culture,
    ));
    def.culture_tourism_tech = Some(tech("flight"));
    let def = &mut r.improvements[outback_station.index()];
    def.prereq_civic = Some(civic("guilds"));
    def.civilization = Some(crate::Civilization::Australia);
    def.clear_site_hills = Some(terrain_mask(&[Terrain::Desert]));
    let food = Yields::whole(1, 0, 0, 0, 0, 0);
    let production = Yields::whole(0, 1, 0, 0, 0, 0);
    let adjacent =
        |neighbor, required, yields, tech: Option<TechKind>, civic: Option<CivicKind>| {
            ImprovementAdjacency {
                neighbor: ImprovementNeighbor::Improvement(neighbor),
                required,
                yields,
                required_progress: tech
                    .map(crate::resources::YieldRequirement::Tech)
                    .or_else(|| civic.map(crate::resources::YieldRequirement::Civic)),
                obsolete: None,
            }
        };
    def.adjacency = vec![
        adjacent(pasture, 1, food, None, None),
        adjacent(outback_station, 2, production, steam, None),
        adjacent(
            outback_station,
            2,
            food,
            None,
            Some(civic("rapid_deployment")),
        ),
    ];
    r.improvements[pasture.index()].adjacency.push(adjacent(
        outback_station,
        1,
        production,
        steam,
        None,
    ));
    let def = &mut r.improvements[great_wall.index()];
    def.civilization = Some(crate::Civilization::China);
    def.clear_site_hills = Some(land);
    def.plunder_amount = 50;
    def.culture_tourism_tech = Some(tech("flight"));
    def.valid_features.push((Feature::VolcanicSoil, None));
    def.adjacency = vec![
        adjacent(
            great_wall,
            1,
            Yields::whole(0, 0, 2, 0, 0, 0),
            Some(masonry),
            None,
        ),
        adjacent(
            great_wall,
            1,
            culture + culture,
            Some(tech("castles")),
            None,
        ),
    ];
    let harvest = |tech, food, production, gold| HarvestDef {
        tech,
        yields: Yields::whole(food, production, gold, 0, 0, 0),
    };
    r.feature_removal = vec![
        (Feature::Woods, harvest(mining, 0, 20, 0)),
        (Feature::Rainforest, harvest(bronze_working, 10, 10, 0)),
        (Feature::Marsh, harvest(irrigation, 20, 0, 0)),
    ];

    // --- Resources ---
    #[rustfmt::skip]
    let resources = [
        ("wheat", "Wheat", ResourceClass::Bonus, None, farm, Yields::whole(1, 0, 0, 0, 0, 0)),
        ("cattle", "Cattle", ResourceClass::Bonus, None, pasture, Yields::whole(1, 0, 0, 0, 0, 0)),
        ("stone", "Stone", ResourceClass::Bonus, None, quarry, Yields::whole(0, 1, 0, 0, 0, 0)),
        ("iron", "Iron", ResourceClass::Strategic, Some(bronze_working), mine, Yields::whole(0, 0, 0, 1, 0, 0)),
        ("horses", "Horses", ResourceClass::Strategic, Some(animal_husbandry), pasture, Yields::whole(1, 1, 0, 0, 0, 0)),
        ("niter", "Niter", ResourceClass::Strategic, Some(tech("military_engineering")), mine, Yields::whole(1, 1, 0, 0, 0, 0)),
        ("wine", "Wine", ResourceClass::Luxury, None, plantation, Yields::whole(1, 0, 1, 0, 0, 0)),
        ("silk", "Silk", ResourceClass::Luxury, None, plantation, Yields::whole(0, 0, 0, 0, 1, 0)),
        ("diamonds", "Diamonds", ResourceClass::Luxury, None, mine, Yields::whole(0, 0, 3, 0, 0, 0)),
        ("fish", "Fish", ResourceClass::Bonus, None, fishing_boats, Yields::whole(1, 0, 0, 0, 0, 0)),
        ("coal", "Coal", ResourceClass::Strategic, Some(tech("industrialization")), mine, Yields::whole(0, 2, 0, 0, 0, 0)),
        ("oil", "Oil", ResourceClass::Strategic, Some(tech("refining")), oil_well, Yields::whole(0, 3, 0, 0, 0, 0)),
        ("uranium", "Uranium", ResourceClass::Strategic, Some(tech("combined_arms")), mine, Yields::whole(0, 2, 0, 0, 0, 0)),
        ("aluminum", "Aluminum", ResourceClass::Strategic, Some(tech("radio")), mine, Yields::whole(0, 0, 0, 1, 0, 0)),
        ("jeans", "Jeans", ResourceClass::Luxury, None, ImprovementKind::NONE, Yields::ZERO),
        ("toys", "Toys", ResourceClass::Luxury, None, ImprovementKind::NONE, Yields::ZERO),
        ("cosmetics", "Cosmetics", ResourceClass::Luxury, None, ImprovementKind::NONE, Yields::ZERO),
        ("perfume", "Perfume", ResourceClass::Luxury, None, ImprovementKind::NONE, Yields::ZERO),
    ];
    for (key, name, class, reveal, imp, yields) in resources {
        let kind = ResourceKind::new(r.resources.len() as u16);
        r.resources.push(ResourceDef {
            water_improvement: None,
            sea_resource: matches!(
                key,
                "crabs" | "fish" | "pearls" | "whales" | "oil" | "amber" | "turtles"
            ),
            co2_per_resource: match key {
                "coal" => 4 * 820,
                "oil" => 4 * 490,
                "uranium" => 16 * 48,
                _ => 0,
            },
            extraction: match key {
                "oil" | "coal" | "uranium" => 3,
                _ if class == ResourceClass::Strategic => 2,
                _ => 0,
            },
            harvest: match key {
                "wheat" => Some(harvest(pottery, 20, 0, 0)),
                "cattle" => Some(harvest(animal_husbandry, 20, 0, 0)),
                "stone" => Some(harvest(masonry, 0, 20, 0)),
                "fish" => Some(harvest(celestial_navigation, 20, 0, 0)),
                _ => None,
            },
            kind,
            key: key.into(),
            name: name.into(),
            class,
            reveal_tech: reveal,
            amenities: if key == "perfume" {
                6
            } else if class == ResourceClass::Luxury {
                4
            } else {
                0
            },
            reveal_civic: None,
            improvement: imp,
            yields,
        });
    }
}
