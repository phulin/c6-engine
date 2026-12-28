pub(super) mod builders;
pub(super) mod sites;
use super::*;
pub(super) struct TileIds {
    pub farm: ImprovementKind,
    pub mine: ImprovementKind,
    pub quarry: ImprovementKind,
    pub pasture: ImprovementKind,
    pub camp: ImprovementKind,
    pub plantation: ImprovementKind,
    pub fishing_boats: ImprovementKind,
    pub lumber_mill: ImprovementKind,
    pub fort: ImprovementKind,
    pub oil_well: ImprovementKind,
    pub mountain_tunnel: ImprovementKind,
    pub ski_resort: ImprovementKind,
    pub feitoria: ImprovementKind,
    pub missile_silo: ImprovementKind,
    pub airstrip: ImprovementKind,
    pub kampung: ImprovementKind,
    pub outback_station: ImprovementKind,
    pub pairidaeza: ImprovementKind,
    pub wheat: ResourceKind,
    pub cattle: ResourceKind,
    pub stone: ResourceKind,
    pub iron: ResourceKind,
    pub horses: ResourceKind,
    pub niter: ResourceKind,
    pub wine: ResourceKind,
    pub silk: ResourceKind,
    pub diamonds: ResourceKind,
    pub fish: ResourceKind,
    pub coal: ResourceKind,
    pub oil: ResourceKind,
    pub uranium: ResourceKind,
    pub aluminum: ResourceKind,
    pub jeans: ResourceKind,
    pub toys: ResourceKind,
    pub cosmetics: ResourceKind,
    pub perfume: ResourceKind,
}
pub(super) fn install(r: &mut Ruleset) -> TileIds {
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
            renewable_power: match key {
                "solar_farm" | "wind_farm" | "offshore_wind_farm" => 2,
                "geothermal_plant" => 4,
                _ => 0,
            },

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

    let farm = add_imp(
        "farm",
        "Farm",
        None,
        Yields::whole(1, 0, 0, 0, 0, 0),
        50,
        0,
        PlunderKind::Heal,
        false,
        false,
        fertile,
    );
    let mine = add_imp(
        "mine",
        "Mine",
        Some(mining),
        Yields::whole(0, 1, 0, 0, 0, 0),
        0,
        0,
        PlunderKind::Gold,
        true,
        false,
        land,
    );
    let quarry = add_imp(
        "quarry",
        "Quarry",
        Some(mining),
        Yields::whole(0, 1, 0, 0, 0, 0),
        0,
        0,
        PlunderKind::Faith,
        false,
        false,
        land,
    );
    let pasture = add_imp(
        "pasture",
        "Pasture",
        Some(animal_husbandry),
        Yields::whole(0, 1, 0, 0, 0, 0),
        50,
        0,
        PlunderKind::Faith,
        false,
        false,
        land,
    );
    let camp = add_imp(
        "camp",
        "Camp",
        Some(animal_husbandry),
        Yields::whole(0, 0, 2, 0, 0, 0),
        50,
        0,
        PlunderKind::Faith,
        false,
        false,
        land,
    );
    let plantation = add_imp(
        "plantation",
        "Plantation",
        Some(irrigation),
        Yields::whole(0, 0, 2, 0, 0, 0),
        50,
        0,
        PlunderKind::Faith,
        false,
        false,
        land,
    );
    let fishing_boats = add_imp(
        "fishing_boats",
        "Fishing Boats",
        Some(sailing),
        Yields::whole(1, 0, 0, 0, 0, 0),
        50,
        0,
        PlunderKind::Heal,
        false,
        true,
        water,
    );
    let lumber_mill = add_imp(
        "lumber_mill",
        "Lumber Mill",
        Some(construction),
        Yields::whole(0, 2, 0, 0, 0, 0),
        0,
        0,
        PlunderKind::Gold,
        false,
        false,
        land,
    );
    let fort = add_imp(
        "fort",
        "Fort",
        Some(siege),
        Yields::ZERO,
        0,
        4,
        PlunderKind::None,
        false,
        false,
        land,
    );

    let oil_well = add_imp(
        "oil_well",
        "Oil Well",
        Some(tech("refining")),
        Yields::whole(0, 2, 0, 0, 0, 0),
        0,
        0,
        PlunderKind::Gold,
        false,
        false,
        land,
    );
    let mountain_tunnel = add_imp(
        "mountain_tunnel",
        "Mountain Tunnel",
        Some(tech("chemistry")),
        Yields::ZERO,
        0,
        0,
        PlunderKind::None,
        false,
        false,
        terrain_mask(&[Terrain::Mountain]),
    );
    let missile_silo = add_imp(
        "missile_silo",
        "Missile Silo",
        Some(rocketry),
        Yields::ZERO,
        0,
        0,
        PlunderKind::None,
        false,
        false,
        land,
    );

    add_imp(
        "beach_resort",
        "Seaside Resort",
        Some(tech("radio")),
        Yields::ZERO,
        0,
        0,
        PlunderKind::Gold,
        false,
        false,
        fertile,
    );
    let airstrip = add_imp(
        "airstrip",
        "Airstrip",
        Some(tech("flight")),
        Yields::ZERO,
        0,
        0,
        PlunderKind::None,
        false,
        false,
        land,
    );
    let kampung = add_imp(
        "kampung",
        "Kampung",
        Some(tech("shipbuilding")),
        Yields::whole(0, 1, 0, 0, 0, 0),
        100,
        0,
        PlunderKind::Heal,
        false,
        true,
        terrain_mask(&[Terrain::Coast]),
    );
    add_imp(
        "solar_farm",
        "Solar Farm",
        Some(tech("satellites")),
        Yields::whole(0, 1, 1, 0, 0, 0),
        0,
        0,
        PlunderKind::Gold,
        false,
        false,
        terrain_mask(&[
            Terrain::Grassland,
            Terrain::Plains,
            Terrain::Desert,
            Terrain::Tundra,
        ]),
    );
    let outback_station = add_imp(
        "outback_station",
        "Outback Station",
        None,
        Yields::whole(1, 1, 0, 0, 0, 0),
        50,
        0,
        PlunderKind::Heal,
        false,
        false,
        fertile,
    );
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).unwrap().kind;
    let steam = Some(tech("steam_power"));
    add_imp(
        "offshore_oil_rig",
        "Offshore Oil Rig",
        Some(tech("plastics")),
        Yields::whole(0, 2, 0, 0, 0, 0),
        0,
        0,
        PlunderKind::Gold,
        false,
        true,
        water,
    );
    let pairidaeza = add_imp(
        "pairidaeza",
        "Pairidaeza",
        None,
        Yields::whole(0, 0, 2, 0, 1, 0),
        0,
        0,
        PlunderKind::Faith,
        false,
        false,
        fertile,
    );
    add_imp(
        "geothermal_plant",
        "Geothermal Plant",
        Some(tech("synthetic_materials")),
        Yields::whole(0, 2, 0, 1, 0, 0),
        0,
        0,
        PlunderKind::Gold,
        false,
        false,
        land,
    );
    let ski_resort = add_imp(
        "ski_resort",
        "Ski Resort",
        None,
        Yields::ZERO,
        0,
        0,
        PlunderKind::None,
        false,
        false,
        terrain_mask(&[Terrain::Mountain]),
    );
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
    let feitoria = add_imp(
        "feitoria",
        "Feitoria",
        None,
        Yields::whole(0, 1, 4, 0, 0, 0),
        0,
        0,
        PlunderKind::None,
        false,
        true,
        terrain_mask(&[Terrain::Coast]),
    );
    add_imp(
        "fishery",
        "Fishery",
        Some(sailing),
        Yields::whole(1, 0, 0, 0, 0, 0),
        50,
        0,
        PlunderKind::Heal,
        false,
        true,
        terrain_mask(&[Terrain::Coast]),
    );
    add_imp(
        "city_park",
        "City Park",
        None,
        Yields::whole(0, 0, 0, 0, 1, 0),
        0,
        0,
        PlunderKind::Heal,
        false,
        false,
        land,
    );
    add_imp(
        "wind_farm",
        "Wind Farm",
        Some(tech("composites")),
        Yields::whole(0, 1, 2, 0, 0, 0),
        0,
        0,
        PlunderKind::Gold,
        true,
        false,
        land,
    );
    add_imp(
        "offshore_wind_farm",
        "Offshore Wind Farm",
        Some(tech("predictive_systems")),
        Yields::whole(0, 2, 0, 0, 0, 0),
        0,
        0,
        PlunderKind::Gold,
        false,
        true,
        terrain_mask(&[Terrain::Coast]),
    );
    add_imp(
        "seastead",
        "Seastead",
        Some(tech("seasteads")),
        Yields::whole(2, 0, 0, 0, 0, 0),
        200,
        0,
        PlunderKind::Heal,
        false,
        true,
        water,
    );
    add_imp(
        "roman_fort",
        "Roman Fort",
        None,
        Yields::ZERO,
        0,
        4,
        PlunderKind::None,
        false,
        false,
        land,
    );
    let great_wall = add_imp(
        "great_wall",
        "Great Wall",
        Some(masonry),
        Yields::whole(0, 0, 2, 0, 0, 0),
        0,
        4,
        PlunderKind::Gold,
        false,
        false,
        land,
    );
    add_imp(
        "mekewap",
        "Mekewap",
        Some(pottery),
        Yields::whole(0, 1, 0, 0, 0, 0),
        100,
        0,
        PlunderKind::Heal,
        false,
        false,
        land,
    );
    let industry = if r.content.monopolies {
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
        Some(kind)
    } else {
        None
    };
    add_imp(
        "sphinx",
        "Sphinx",
        None,
        Yields::whole(0, 0, 0, 0, 1, 1),
        0,
        0,
        PlunderKind::Faith,
        false,
        false,
        land & !terrain_mask(&[Terrain::Snow]),
    );
    if let Some(kind) = industry {
        r.improvements[kind.index()].requires_resource = true;
        r.industry = Some(IndustryRules {
            kind,
            effects: Vec::new(),
        });
    }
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
    let mut add_res = |key: &str,
                       name: &str,
                       class: ResourceClass,
                       reveal: Option<TechKind>,
                       imp: ImprovementKind,
                       yields: Yields|
     -> ResourceKind {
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
        kind
    };

    let wheat = add_res(
        "wheat",
        "Wheat",
        ResourceClass::Bonus,
        None,
        farm,
        Yields::whole(1, 0, 0, 0, 0, 0),
    );
    let cattle = add_res(
        "cattle",
        "Cattle",
        ResourceClass::Bonus,
        None,
        pasture,
        Yields::whole(1, 0, 0, 0, 0, 0),
    );
    let stone = add_res(
        "stone",
        "Stone",
        ResourceClass::Bonus,
        None,
        quarry,
        Yields::whole(0, 1, 0, 0, 0, 0),
    );
    let iron = add_res(
        "iron",
        "Iron",
        ResourceClass::Strategic,
        Some(bronze_working),
        mine,
        Yields::whole(0, 0, 0, 1, 0, 0),
    );
    let horses = add_res(
        "horses",
        "Horses",
        ResourceClass::Strategic,
        Some(animal_husbandry),
        pasture,
        Yields::whole(1, 1, 0, 0, 0, 0),
    );
    let niter = add_res(
        "niter",
        "Niter",
        ResourceClass::Strategic,
        Some(tech("military_engineering")),
        mine,
        Yields::whole(1, 1, 0, 0, 0, 0),
    );
    let wine = add_res(
        "wine",
        "Wine",
        ResourceClass::Luxury,
        None,
        plantation,
        Yields::whole(1, 0, 1, 0, 0, 0),
    );
    let silk = add_res(
        "silk",
        "Silk",
        ResourceClass::Luxury,
        None,
        plantation,
        Yields::whole(0, 0, 0, 0, 1, 0),
    );
    let diamonds = add_res(
        "diamonds",
        "Diamonds",
        ResourceClass::Luxury,
        None,
        mine,
        Yields::whole(0, 0, 3, 0, 0, 0),
    );
    let fish = add_res(
        "fish",
        "Fish",
        ResourceClass::Bonus,
        None,
        fishing_boats,
        Yields::whole(1, 0, 0, 0, 0, 0),
    );

    let coal = add_res(
        "coal",
        "Coal",
        ResourceClass::Strategic,
        Some(tech("industrialization")),
        mine,
        Yields::whole(0, 2, 0, 0, 0, 0),
    );
    let oil = add_res(
        "oil",
        "Oil",
        ResourceClass::Strategic,
        Some(tech("refining")),
        oil_well,
        Yields::whole(0, 3, 0, 0, 0, 0),
    );
    let uranium = add_res(
        "uranium",
        "Uranium",
        ResourceClass::Strategic,
        Some(tech("combined_arms")),
        mine,
        Yields::whole(0, 2, 0, 0, 0, 0),
    );
    let aluminum = add_res(
        "aluminum",
        "Aluminum",
        ResourceClass::Strategic,
        Some(tech("radio")),
        mine,
        Yields::whole(0, 0, 0, 1, 0, 0),
    );

    let jeans = add_res(
        "jeans",
        "Jeans",
        ResourceClass::Luxury,
        None,
        ImprovementKind::NONE,
        Yields::ZERO,
    );
    let toys = add_res(
        "toys",
        "Toys",
        ResourceClass::Luxury,
        None,
        ImprovementKind::NONE,
        Yields::ZERO,
    );
    let cosmetics = add_res(
        "cosmetics",
        "Cosmetics",
        ResourceClass::Luxury,
        None,
        ImprovementKind::NONE,
        Yields::ZERO,
    );
    let perfume = add_res(
        "perfume",
        "Perfume",
        ResourceClass::Luxury,
        None,
        ImprovementKind::NONE,
        Yields::ZERO,
    );
    TileIds {
        farm,
        mine,
        quarry,
        pasture,
        camp,
        plantation,
        fishing_boats,
        lumber_mill,
        fort,
        oil_well,
        mountain_tunnel,
        ski_resort,
        feitoria,
        missile_silo,
        airstrip,
        kampung,
        outback_station,
        pairidaeza,
        wheat,
        cattle,
        stone,
        iron,
        horses,
        niter,
        wine,
        silk,
        diamonds,
        fish,
        coal,
        oil,
        uranium,
        aluminum,
        jeans,
        toys,
        cosmetics,
        perfume,
    }
}

/// The production bonus pool also includes Stone, already in the base catalog.
pub(super) fn production_resources(
    r: &mut Ruleset,
    mine: ImprovementKind,
    camp: ImprovementKind,
    mining: TechKind,
    animal_husbandry: TechKind,
) -> [ResourceKind; 2] {
    [
        (
            "copper",
            "Copper",
            mine,
            Yields::whole(0, 0, 2, 0, 0, 0),
            mining,
            Yields::whole(0, 0, 40, 0, 0, 0),
        ),
        (
            "deer",
            "Deer",
            camp,
            Yields::whole(0, 1, 0, 0, 0, 0),
            animal_husbandry,
            Yields::whole(0, 20, 0, 0, 0, 0),
        ),
    ]
    .map(|(key, name, improvement, yields, tech, harvest)| {
        let kind = ResourceKind::new(r.resources.len() as u16);
        r.resources.push(ResourceDef {
            kind,
            key: key.into(),
            name: name.into(),
            class: ResourceClass::Bonus,
            water_improvement: None,
            sea_resource: false,
            co2_per_resource: 0,
            extraction: 0,
            amenities: 0,
            reveal_tech: None,
            reveal_civic: None,
            improvement,
            yields,
            harvest: Some(HarvestDef {
                tech,
                yields: harvest,
            }),
        });
        kind
    })
}
