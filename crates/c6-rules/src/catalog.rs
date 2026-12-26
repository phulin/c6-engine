//! Stock Gathering Storm core ruleset builder.
//! Exposes `StockIds` with exact typed indices for fast lookups in tests,
//! map generation, and policies without ever comparing strings.

use crate::defs::*;
use crate::modifier::{Channel, CompiledRules, ModifierDef, ModifierOp, Predicate, TargetKind};
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, GovernmentKind, ImprovementKind, PolicyKind,
    ProjectKind, PromotionKind, ResourceKind, TechKind, UnitKind, WonderKind, Yields,
};
use std::sync::{Arc, LazyLock};

#[derive(Clone, Copy, Debug)]
pub struct StockIds {
    // Units
    pub settler: UnitKind,
    pub builder: UnitKind,
    pub scout: UnitKind,
    pub warrior: UnitKind,
    pub slinger: UnitKind,
    pub archer: UnitKind,
    pub spearman: UnitKind,
    pub heavy_chariot: UnitKind,
    pub horseman: UnitKind,
    pub swordsman: UnitKind,
    pub catapult: UnitKind,
    pub knight: UnitKind,
    pub crossbowman: UnitKind,
    pub musketman: UnitKind,
    pub infantry: UnitKind,
    pub galley: UnitKind,
    pub caravel: UnitKind,
    pub trader: UnitKind,
    pub missionary: UnitKind,
    pub apostle: UnitKind,
    pub great_prophet: UnitKind,
    pub great_general: UnitKind,
    pub battering_ram: UnitKind,
    pub siege_tower: UnitKind,
    pub aircraft_carrier: UnitKind,
    pub bomber: UnitKind,
    pub fighter: UnitKind,
    pub spy: UnitKind,
    pub naturalist: UnitKind,
    pub antiair_gun: UnitKind,
    pub ironclad: UnitKind,
    pub military_engineer: UnitKind,
    pub great_writer: UnitKind,
    pub great_artist: UnitKind,
    pub great_musician: UnitKind,

    // Beliefs
    pub belief_religious_settlements: c6_core::BeliefId,
    pub belief_fertility_rites: c6_core::BeliefId,
    pub belief_god_of_craftsmen: c6_core::BeliefId,
    pub belief_tithe: c6_core::BeliefId,
    pub belief_choral_music: c6_core::BeliefId,
    pub belief_work_ethic: c6_core::BeliefId,
    // Districts
    pub city_center: DistrictKind,
    pub campus: DistrictKind,
    pub holy_site: DistrictKind,
    pub commercial_hub: DistrictKind,
    pub harbor: DistrictKind,
    pub encampment: DistrictKind,
    pub theater_square: DistrictKind,
    pub industrial_zone: DistrictKind,
    pub entertainment_complex: DistrictKind,
    pub spaceport: DistrictKind,
    // Buildings
    pub palace: BuildingKind,
    pub monument: BuildingKind,
    pub granary: BuildingKind,
    pub water_mill: BuildingKind,
    pub ancient_walls: BuildingKind,
    pub medieval_walls: BuildingKind,
    pub library: BuildingKind,
    pub university: BuildingKind,
    pub shrine: BuildingKind,
    pub temple: BuildingKind,
    pub market: BuildingKind,
    pub lighthouse: BuildingKind,
    pub barracks: BuildingKind,
    pub amphitheater: BuildingKind,
    pub workshop: BuildingKind,
    pub factory: BuildingKind,
    pub coal_plant: BuildingKind,
    pub oil_plant: BuildingKind,
    pub nuclear_plant: BuildingKind,
    pub research_lab: BuildingKind,
    pub arena: BuildingKind,
    // Improvements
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
    // Resources
    pub wheat: ResourceKind,
    pub cattle: ResourceKind,
    pub stone: ResourceKind,
    pub iron: ResourceKind,
    pub horses: ResourceKind,
    pub niter: ResourceKind,
    pub coal: ResourceKind,
    pub oil: ResourceKind,
    pub uranium: ResourceKind,
    pub aluminum: ResourceKind,
    pub wine: ResourceKind,
    pub silk: ResourceKind,
    pub diamonds: ResourceKind,
    pub fish: ResourceKind,
    // Techs
    pub pottery: TechKind,
    pub animal_husbandry: TechKind,
    pub mining: TechKind,
    pub sailing: TechKind,
    pub astrology: TechKind,
    pub irrigation: TechKind,
    pub writing: TechKind,
    pub archery: TechKind,
    pub masonry: TechKind,
    pub bronze_working: TechKind,
    pub wheel: TechKind,
    pub shipbuilding: TechKind,
    pub horseback_riding: TechKind,
    pub iron_working: TechKind,
    pub currency: TechKind,
    pub engineering: TechKind,
    pub construction: TechKind,
    pub machinery: TechKind,
    pub stirrups: TechKind,
    pub apprenticeship: TechKind,
    pub cartography: TechKind,
    pub gunpowder: TechKind,
    pub rocketry: TechKind,
    // Civics
    pub c_code_of_laws: CivicKind,
    pub c_craftsmanship: CivicKind,
    pub c_foreign_trade: CivicKind,
    pub c_military_tradition: CivicKind,
    pub c_state_workforce: CivicKind,
    pub c_early_empire: CivicKind,
    pub c_mysticism: CivicKind,
    pub c_games_and_recreation: CivicKind,
    pub c_political_philosophy: CivicKind,
    pub c_drama_and_poetry: CivicKind,
    // Policies
    pub discipline: PolicyKind,
    pub urban_planning: PolicyKind,
    pub god_king: PolicyKind,
    pub agoge: PolicyKind,
    pub colonization: PolicyKind,
    pub conscription: PolicyKind,
    pub oligarchic_legacy: PolicyKind,
    // Governments
    pub chiefdom: GovernmentKind,
    pub autocracy: GovernmentKind,
    pub oligarchy: GovernmentKind,
    pub classical_republic: GovernmentKind,
    // Wonders
    pub stonehenge: WonderKind,
    pub pyramids: WonderKind,
    pub oracle: WonderKind,
    // Promotions
    pub battlecry: PromotionKind,
    pub tortoise: PromotionKind,
    pub volley: PromotionKind,
    pub garrison: PromotionKind,
    // Projects
    pub earth_satellite: ProjectKind,
    pub moon_landing: ProjectKind,
    pub mars_colony: ProjectKind,
    pub exoplanet: ProjectKind,
}

fn terrain_mask(terrains: &[Terrain]) -> u8 {
    terrains.iter().fold(0u8, |m, &t| m | (1u8 << (t as u8)))
}

pub fn build_stock_rules() -> (Arc<CompiledRules>, StockIds) {
    let mut r = Ruleset {
        name: "Gathering Storm Core".into(),
        boost_percent: 40,
        ..Ruleset::default()
    };

    for (age, percent) in [(Age::Dark, -50), (Age::Golden, 50), (Age::Heroic, 50)] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Player, channel: Channel::CitizenPressurePercent,
            predicate: Predicate::Age(age), op: ModifierOp::AddPercent(percent),
        });
    }
    for (dedication, channel) in [(Dedication::FreeInquiry, Channel::EurekaPercent),
        (Dedication::PenBrushAndVoice, Channel::InspirationPercent)] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Player, channel,
            predicate: Predicate::GoldenDedication(dedication), op: ModifierOp::AddPercent(10),
        });
    }
    for (dedication, unit) in [(Dedication::Monumentality, Predicate::Builder),
        (Dedication::ExodusOfTheEvangelists, Predicate::SpreadsReligion)] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Unit, channel: Channel::MovementAllowance,
            predicate: Predicate::All(vec![Predicate::GoldenDedication(dedication), unit]),
            op: ModifierOp::Add(2),
        });
    }
    // GS LoyaltyLevels. The highest band (76..=100) has no penalty.
    for (min, max, yield_pct, growth_pct) in [(0, 25, -100, -100), (26, 50, -50, -75), (51, 75, -25, -25)] {
        for (channel, percent) in [(Channel::YieldPercent, yield_pct), (Channel::GrowthPercent, growth_pct)] {
            r.global_modifiers.push(ModifierDef {
                target: TargetKind::City,
                channel,
                predicate: Predicate::CityLoyalty { min, max },
                op: ModifierOp::AddPercent(percent),
            });
        }
    }

    crate::research::install(&mut r);
    let tech = |key: &str| r.techs.iter().find(|t| t.key == key).expect("stock tech").kind;
    let civic = |key: &str| r.civics.iter().find(|c| c.key == key).expect("stock civic").kind;
    let pottery = tech("pottery");
    let animal_husbandry = tech("animal_husbandry");
    let mining = tech("mining");
    let sailing = tech("sailing");
    let astrology = tech("astrology");
    let irrigation = tech("irrigation");
    let writing = tech("writing");
    let archery = tech("archery");
    let masonry = tech("masonry");
    let bronze_working = tech("bronze_working");
    let wheel = tech("wheel");
    let shipbuilding = tech("shipbuilding");
    let horseback_riding = tech("horseback_riding");
    let iron_working = tech("iron_working");
    let currency = tech("currency");
    let engineering = tech("engineering");
    let construction = tech("construction");
    let machinery = tech("machinery");
    let stirrups = tech("stirrups");
    let apprenticeship = tech("apprenticeship");
    let cartography = tech("cartography");
    let gunpowder = tech("gunpowder");
    let rocketry = tech("rocketry");
    let celestial_navigation = tech("celestial_navigation");
    let c_code_of_laws = civic("code_of_laws");
    let c_craftsmanship = civic("craftsmanship");
    let c_foreign_trade = civic("foreign_trade");
    let c_military_tradition = civic("military_tradition");
    let c_state_workforce = civic("state_workforce");
    let c_early_empire = civic("early_empire");
    let c_mysticism = civic("mysticism");
    let c_games_and_recreation = civic("games_and_recreation");
    let c_political_philosophy = civic("political_philosophy");
    let c_drama_and_poetry = civic("drama_and_poetry");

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
            mine: key == "mine",
            requires_resource: key == "oil_well",
            kind,
            key: key.into(),
            name: name.into(),
            prereq_tech: tech,
            prereq_civic: None,
            yields,
            housing_hundredths,
            defense_bonus: defense,
            plunder,
            requires_hills: hills,
            water_only,
            allowed_terrains: allowed,
            modifiers: Vec::new(),
        });
        kind
    };

    let farm = add_imp("farm", "Farm", None, Yields::whole(1, 0, 0, 0, 0, 0), 50, 0, PlunderKind::Heal, false, false, fertile);
    let mine = add_imp("mine", "Mine", Some(mining), Yields::whole(0, 1, 0, 0, 0, 0), 0, 0, PlunderKind::Gold, true, false, land);
    let quarry = add_imp("quarry", "Quarry", Some(mining), Yields::whole(0, 1, 0, 0, 0, 0), 0, 0, PlunderKind::Faith, false, false, land);
    let pasture = add_imp("pasture", "Pasture", Some(animal_husbandry), Yields::whole(0, 1, 0, 0, 0, 0), 50, 0, PlunderKind::Faith, false, false, land);
    let camp = add_imp("camp", "Camp", Some(animal_husbandry), Yields::whole(0, 0, 1, 0, 0, 0), 50, 0, PlunderKind::Gold, false, false, land);
    let plantation = add_imp("plantation", "Plantation", Some(irrigation), Yields::whole(0, 0, 2, 0, 0, 0), 50, 0, PlunderKind::Faith, false, false, land);
    let fishing_boats = add_imp("fishing_boats", "Fishing Boats", Some(sailing), Yields::whole(1, 0, 0, 0, 0, 0), 50, 0, PlunderKind::Heal, false, true, water);
    let lumber_mill = add_imp("lumber_mill", "Lumber Mill", Some(construction), Yields::whole(0, 2, 0, 0, 0, 0), 0, 0, PlunderKind::Gold, false, false, land);
    let fort = add_imp("fort", "Fort", Some(engineering), Yields::ZERO, 0, 4, PlunderKind::None, false, false, land);

    let oil_well = add_imp("oil_well", "Oil Well", Some(tech("refining")), Yields::whole(0, 2, 0, 0, 0, 0), 0, 0, PlunderKind::Gold, false, false, land);

    let harvest = |tech, food, production, gold| HarvestDef {
        tech, yields: Yields::whole(food, production, gold, 0, 0, 0),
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
            extraction: match key {
                "oil" => 3,
                "uranium" => 1,
                _ if class == ResourceClass::Strategic => 2,
                _ => 0,
            },
            harvest: match key {
                "wheat" | "rice" => Some(harvest(pottery, 20, 0, 0)),
                "cattle" | "sheep" => Some(harvest(animal_husbandry, 20, 0, 0)),
                "deer" => Some(harvest(animal_husbandry, 0, 20, 0)),
                "stone" => Some(harvest(masonry, 0, 20, 0)),
                "fish" => Some(harvest(celestial_navigation, 20, 0, 0)),
                "crabs" => Some(harvest(celestial_navigation, 0, 0, 40)),
                "copper" => Some(harvest(mining, 0, 0, 40)),
                "bananas" => Some(harvest(irrigation, 20, 0, 0)),
                _ => None,
            },
            kind,
            key: key.into(),
            name: name.into(),
            class,
            reveal_tech: reveal,
            improvement: imp,
            yields,
        });
        kind
    };

    let wheat = add_res("wheat", "Wheat", ResourceClass::Bonus, None, farm, Yields::whole(1, 0, 0, 0, 0, 0));
    let cattle = add_res("cattle", "Cattle", ResourceClass::Bonus, None, pasture, Yields::whole(1, 0, 0, 0, 0, 0));
    let stone = add_res("stone", "Stone", ResourceClass::Bonus, None, quarry, Yields::whole(0, 1, 0, 0, 0, 0));
    let iron = add_res("iron", "Iron", ResourceClass::Strategic, Some(bronze_working), mine, Yields::whole(0, 0, 0, 1, 0, 0));
    let horses = add_res("horses", "Horses", ResourceClass::Strategic, Some(animal_husbandry), pasture, Yields::whole(1, 1, 0, 0, 0, 0));
    let niter = add_res("niter", "Niter", ResourceClass::Strategic, Some(tech("military_engineering")), mine, Yields::whole(1, 1, 0, 0, 0, 0));
    let wine = add_res("wine", "Wine", ResourceClass::Luxury, None, plantation, Yields::whole(1, 0, 1, 0, 0, 0));
    let silk = add_res("silk", "Silk", ResourceClass::Luxury, None, plantation, Yields::whole(0, 0, 0, 0, 1, 0));
    let diamonds = add_res("diamonds", "Diamonds", ResourceClass::Luxury, None, mine, Yields::whole(0, 0, 3, 0, 0, 0));
    let fish = add_res("fish", "Fish", ResourceClass::Bonus, None, fishing_boats, Yields::whole(1, 0, 0, 0, 0, 0));

    let coal = add_res("coal", "Coal", ResourceClass::Strategic, Some(tech("industrialization")), mine, Yields::whole(0, 2, 0, 0, 0, 0));
    let oil = add_res("oil", "Oil", ResourceClass::Strategic, Some(tech("refining")), oil_well, Yields::whole(0, 3, 0, 0, 0, 0));
    let uranium = add_res("uranium", "Uranium", ResourceClass::Strategic, Some(tech("combined_arms")), mine, Yields::whole(0, 2, 0, 0, 0, 0));
    let aluminum = add_res("aluminum", "Aluminum", ResourceClass::Strategic, Some(tech("radio")), mine, Yields::whole(0, 0, 0, 1, 0, 0));

    // --- Districts ---
    let mut add_dist = |key: &str,
                        name: &str,
                        specialty: bool,
                        defensible: bool,
                        coastal: bool,
                        cost: i32,
                        maint: i32,
                        tech: Option<TechKind>,
                        civic: Option<CivicKind>,
                        citizen_yields: Yields,
                        trade_dom: Yields,
                        trade_intl: Yields,
                        gp_class: Option<GreatPersonClass>|
     -> DistrictKind {
        let kind = DistrictKind::new(r.districts.len() as u16);
        r.districts.push(DistrictDef {
            plunder: match key {
                "city_center" | "encampment" => PlunderKind::None,
                "campus" | "spaceport" => PlunderKind::Science,
                "holy_site" => PlunderKind::Faith,
                "theater_square" => PlunderKind::Culture,
                _ => PlunderKind::Gold,
            },
            role: match key {
                "city_center" => DistrictRole::Center,
                "campus" => DistrictRole::Campus,
                "holy_site" => DistrictRole::HolySite,
                "commercial_hub" => DistrictRole::CommercialHub,
                "harbor" => DistrictRole::Harbor,
                "industrial_zone" => DistrictRole::IndustrialZone,
                "theater_square" => DistrictRole::TheaterSquare,
                "encampment" => DistrictRole::Encampment,
                _ => DistrictRole::General,
            },
            kind,
            key: key.into(),
            name: name.into(),
            specialty,
            defensible,
            coastal_only: coastal,
            cost,
            maintenance: maint,
            housing: 0,
            citizen_slots: if specialty { 1 } else { 0 },
            citizen_yields,
            trade_domestic_yields: trade_dom,
            trade_intl_yields: trade_intl,
            gp_class,
            prereq_tech: tech,
            prereq_civic: civic,
            modifiers: Vec::new(),
        });
        kind
    };

    let city_center = add_dist("city_center", "City Center", false, true, false, 0, 0, None, None, Yields::ZERO, Yields::whole(1, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), None);
    let campus = add_dist("campus", "Campus", true, false, false, 54, 1, Some(writing), None, Yields::whole(0, 0, 0, 2, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 1, 0, 0), Some(GreatPersonClass::Scientist));
    let holy_site = add_dist("holy_site", "Holy Site", true, false, false, 54, 1, Some(astrology), None, Yields::whole(0, 0, 0, 0, 0, 2), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 0, 0, 1), Some(GreatPersonClass::Prophet));
    let commercial_hub = add_dist("commercial_hub", "Commercial Hub", true, false, false, 54, 0, Some(currency), None, Yields::whole(0, 0, 4, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), Some(GreatPersonClass::Merchant));
    let harbor = add_dist("harbor", "Harbor", true, false, true, 54, 0, Some(sailing), None, Yields::whole(1, 0, 2, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 0, 3, 0, 0, 0), Some(GreatPersonClass::Merchant));
    let encampment = add_dist("encampment", "Encampment", true, true, false, 54, 1, Some(bronze_working), None, Yields::whole(0, 2, 1, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Some(GreatPersonClass::General));
    let theater_square = add_dist("theater_square", "Theater Square", true, false, false, 54, 1, None, Some(c_drama_and_poetry), Yields::whole(0, 0, 0, 0, 2, 0), Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(0, 0, 0, 0, 1, 0), Some(GreatPersonClass::Writer));
    let industrial_zone = add_dist("industrial_zone", "Industrial Zone", true, false, false, 54, 1, Some(apprenticeship), None, Yields::whole(0, 2, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), Yields::whole(0, 1, 0, 0, 0, 0), None);
    let entertainment_complex = add_dist("entertainment_complex", "Entertainment Complex", true, false, false, 54, 1, None, Some(c_games_and_recreation), Yields::ZERO, Yields::whole(1, 0, 0, 0, 0, 0), Yields::whole(1, 0, 0, 0, 0, 0), None);
    let spaceport = add_dist("spaceport", "Spaceport", false, false, false, 1800, 0, Some(rocketry), None, Yields::ZERO, Yields::ZERO, Yields::ZERO, None);

    // --- Buildings ---
    let mut add_bldg = |key: &str,
                        name: &str,
                        district: DistrictKind,
                        prereq: Option<BuildingKind>,
                        tech: Option<TechKind>,
                        cost: i32,
                        maint: i32,
                        yields: Yields,
                        housing: i32,
                        amenities: i32,
                        defense: i32,
                        outer_hp: i32|
     -> BuildingKind {
        let kind = BuildingKind::new(r.buildings.len() as u16);
        r.buildings.push(BuildingDef {
            power_demand: 0,
            plant: None,
            palace: key == "palace",
            grants_trade_route: matches!(key, "market" | "lighthouse"),
            tourism: if key == "amphitheater" { 2 } else { 0 },
            kind,
            key: key.into(),
            name: name.into(),
            district,
            prereq_building: prereq,
            prereq_tech: tech,
            prereq_civic: None,
            cost,
            maintenance: maint,
            yields,
            housing,
            amenities,
            defense,
            outer_defense_hp: outer_hp,
            modifiers: Vec::new(),
        });
        kind
    };

    let palace = add_bldg("palace", "Palace", city_center, None, None, 0, 0, Yields::whole(0, 2, 5, 2, 1, 0), 1, 1, 3, 0);
    let monument = add_bldg("monument", "Monument", city_center, None, None, 60, 0, Yields::whole(0, 0, 0, 0, 1, 0), 0, 0, 0, 0);
    let granary = add_bldg("granary", "Granary", city_center, None, Some(pottery), 65, 0, Yields::whole(1, 0, 0, 0, 0, 0), 2, 0, 0, 0);
    let water_mill = add_bldg("water_mill", "Water Mill", city_center, None, Some(wheel), 80, 0, Yields::whole(1, 1, 0, 0, 0, 0), 0, 0, 0, 0);
    let ancient_walls = add_bldg("ancient_walls", "Ancient Walls", city_center, None, Some(masonry), 80, 0, Yields::ZERO, 0, 0, 3, 100);
    let medieval_walls = add_bldg("medieval_walls", "Medieval Walls", city_center, Some(ancient_walls), Some(engineering), 225, 0, Yields::ZERO, 0, 0, 3, 200);
    let library = add_bldg("library", "Library", campus, None, Some(writing), 90, 1, Yields::whole(0, 0, 0, 2, 0, 0), 0, 0, 0, 0);
    let university = add_bldg("university", "University", campus, Some(library), Some(apprenticeship), 250, 2, Yields::whole(0, 0, 0, 4, 0, 0), 1, 0, 0, 0);
    let shrine = add_bldg("shrine", "Shrine", holy_site, None, Some(astrology), 70, 1, Yields::whole(0, 0, 0, 0, 0, 2), 0, 0, 0, 0);
    let temple = add_bldg("temple", "Temple", holy_site, Some(shrine), Some(construction), 120, 2, Yields::whole(0, 0, 0, 0, 0, 4), 0, 0, 0, 0);
    let market = add_bldg("market", "Market", commercial_hub, None, Some(currency), 120, 0, Yields::whole(0, 0, 3, 0, 0, 0), 0, 0, 0, 0);
    let lighthouse = add_bldg("lighthouse", "Lighthouse", harbor, None, Some(sailing), 120, 0, Yields::whole(1, 0, 1, 0, 0, 0), 1, 0, 0, 0);
    let barracks = add_bldg("barracks", "Barracks", encampment, None, Some(bronze_working), 90, 1, Yields::whole(0, 1, 0, 0, 0, 0), 1, 0, 0, 0);
    let amphitheater = add_bldg("amphitheater", "Amphitheater", theater_square, None, None, 150, 1, Yields::whole(0, 0, 0, 0, 2, 0), 0, 0, 0, 0);
    let workshop = add_bldg("workshop", "Workshop", industrial_zone, None, Some(apprenticeship), 195, 1, Yields::whole(0, 3, 0, 0, 0, 0), 0, 0, 0, 0);
    let arena = add_bldg("arena", "Arena", entertainment_complex, None, None, 150, 1, Yields::whole(0, 0, 0, 0, 1, 0), 0, 2, 0, 0);

    let factory = add_bldg("factory", "Factory", industrial_zone, Some(workshop), Some(tech("industrialization")), 330, 2, Yields::whole(0, 3, 0, 0, 0, 0), 0, 0, 0, 0);
    let coal_plant = add_bldg("coal_power_plant", "Coal Power Plant", industrial_zone, Some(factory), Some(tech("industrialization")), 300, 3, Yields::ZERO, 0, 0, 0, 0);
    let oil_plant = add_bldg("oil_power_plant", "Oil Power Plant", industrial_zone, Some(factory), Some(tech("electricity")), 360, 3, Yields::whole(0, 3, 0, 0, 0, 0), 0, 0, 0, 0);
    let nuclear_plant = add_bldg("nuclear_power_plant", "Nuclear Power Plant", industrial_zone, Some(factory), Some(tech("nuclear_fission")), 480, 3, Yields::whole(0, 4, 0, 3, 0, 0), 0, 0, 0, 0);
    let research_lab = add_bldg("research_lab", "Research Lab", campus, Some(university), Some(tech("chemistry")), 440, 3, Yields::whole(0, 0, 0, 3, 0, 0), 0, 0, 0, 0);
    for (kind, fuel, output_per_fuel) in [(coal_plant, coal, 4), (oil_plant, oil, 4), (nuclear_plant, uranium, 16)] {
        r.buildings[kind.index()].plant = Some(PowerPlant {fuel, output_per_fuel, range: 6});
    }
    for (kind, demand, bonus) in [
        (factory, 2, Yields::whole(0, 3, 0, 0, 0, 0)),
        (research_lab, 3, Yields::whole(0, 0, 0, 5, 0, 0)),
    ] {
        let def = &mut r.buildings[kind.index()];
        def.power_demand = demand;
        def.modifiers.push(ModifierDef {
            target: TargetKind::City, channel: Channel::YieldFlat,
            predicate: Predicate::CityPowered, op: ModifierOp::AddYields(bonus),
        });
    }
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::Combat, channel: Channel::CombatStrength,
        predicate: Predicate::ResourceShortage, op: ModifierOp::Add(-5),
    });
    r.buildings[monument.index()].modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::LoyaltyPerTurn,
        predicate: Predicate::Always,
        op: ModifierOp::Add(1),
    });

    crate::units::install(&mut r);
    let unit = |key: &str| r.units.iter().find(|u| u.key == key).expect("stock unit").kind;
    let settler = unit("settler");
    let builder = unit("builder");
    let scout = unit("scout");
    let warrior = unit("warrior");
    let slinger = unit("slinger");
    let archer = unit("archer");
    let spearman = unit("spearman");
    let heavy_chariot = unit("heavy_chariot");
    let horseman = unit("horseman");
    let swordsman = unit("swordsman");
    let catapult = unit("catapult");
    let knight = unit("knight");
    let crossbowman = unit("crossbowman");
    let musketman = unit("musketman");
    let infantry = unit("infantry");
    let galley = unit("galley");
    let caravel = unit("caravel");
    let trader = unit("trader");
    let missionary = unit("missionary");
    let apostle = unit("apostle");
    let great_prophet = unit("great_prophet");
    let great_general = unit("great_general");
    let battering_ram = unit("battering_ram");
    let siege_tower = unit("siege_tower");
    let aircraft_carrier = unit("aircraft_carrier");
    let bomber = unit("bomber");
    let fighter = unit("fighter");
    let spy = unit("spy");
    let naturalist = unit("naturalist");
    let antiair_gun = unit("antiair_gun");
    let ironclad = unit("ironclad");
    let military_engineer = unit("military_engineer");
    let great_writer = unit("great_writer");
    let great_artist = unit("great_artist");
    let great_musician = unit("great_musician");

    // --- Policies ---
    let mut add_pol = |key: &str,
                       name: &str,
                       slot: PolicySlotKind,
                       civic: Option<CivicKind>,
                       modifiers: Vec<ModifierDef>|
     -> PolicyKind {
        let kind = PolicyKind::new(r.policies.len() as u16);
        r.policies.push(PolicyDef {
            kind,
            key: key.into(),
            name: name.into(),
            slot,
            prereq_civic: civic,
            obsolete_civic: None,
            modifiers,
        });
        kind
    };

    let discipline = add_pol(
        "discipline",
        "Discipline",
        PolicySlotKind::Military,
        Some(c_code_of_laws),
        vec![ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::CombatVsBarbarian,
            op: ModifierOp::Add(5),
        }],
    );
    let urban_planning = add_pol(
        "urban_planning",
        "Urban Planning",
        PolicySlotKind::Economic,
        Some(c_code_of_laws),
        vec![ModifierDef {
            target: TargetKind::City,
            channel: Channel::YieldFlat,
            predicate: Predicate::Always,
            op: ModifierOp::AddYields(Yields::whole(0, 1, 0, 0, 0, 0)),
        }],
    );
    let god_king = add_pol(
        "god_king",
        "God King",
        PolicySlotKind::Economic,
        Some(c_code_of_laws),
        vec![ModifierDef {
            target: TargetKind::City,
            channel: Channel::YieldFlat,
            predicate: Predicate::IsCapital,
            op: ModifierOp::AddYields(Yields::whole(0, 0, 1, 0, 0, 1)),
        }],
    );
    let agoge = add_pol(
        "agoge",
        "Agoge",
        PolicySlotKind::Military,
        Some(c_craftsmanship),
        vec![ModifierDef {
            target: TargetKind::City,
            channel: Channel::UnitProductionPercent,
            predicate: Predicate::All(vec![
                Predicate::UnitEraAtMost(Era::Classical),
                Predicate::Any(vec![
                    Predicate::UnitClass(UnitClass::Melee),
                    Predicate::UnitClass(UnitClass::AntiCavalry),
                    Predicate::UnitClass(UnitClass::Ranged),
                ]),
            ]),
            op: ModifierOp::AddPercent(50),
        }],
    );
    let colonization = add_pol(
        "colonization",
        "Colonization",
        PolicySlotKind::Economic,
        Some(c_early_empire),
        vec![ModifierDef {
            target: TargetKind::City,
            channel: Channel::UnitProductionPercent,
            predicate: Predicate::UnitClass(UnitClass::Civilian),
            op: ModifierOp::AddPercent(50),
        }],
    );
    let conscription = add_pol(
        "conscription",
        "Conscription",
        PolicySlotKind::Military,
        Some(c_state_workforce),
        vec![ModifierDef {
            target: TargetKind::Player,
            channel: Channel::MaintenanceDiscount,
            predicate: Predicate::Always,
            op: ModifierOp::Add(1),
        }],
    );
    let oligarchic_legacy = add_pol(
        "oligarchic_legacy",
        "Oligarchic Legacy",
        PolicySlotKind::Wildcard,
        Some(c_political_philosophy),
        vec![ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::Any(vec![
                Predicate::UnitClass(UnitClass::Melee),
                Predicate::UnitClass(UnitClass::AntiCavalry),
                Predicate::UnitClass(UnitClass::NavalMelee),
            ]),
            op: ModifierOp::Add(4),
        }],
    );

    // --- Governments ---
    let mut add_gov = |key: &str,
                       name: &str,
                       civic: Option<CivicKind>,
                       m: u8,
                       e: u8,
                       d: u8,
                       w: u8,
                       modifiers: Vec<ModifierDef>|
     -> GovernmentKind {
        let kind = GovernmentKind::new(r.governments.len() as u16);
        r.governments.push(GovernmentDef {
            kind,
            key: key.into(),
            name: name.into(),
            prereq_civic: civic,
            military_slots: m,
            economic_slots: e,
            diplomatic_slots: d,
            wildcard_slots: w,
            modifiers,
        });
        kind
    };

    let chiefdom = add_gov("chiefdom", "Chiefdom", None, 1, 1, 0, 0, vec![]);
    let autocracy = add_gov(
        "autocracy",
        "Autocracy",
        Some(c_political_philosophy),
        2,
        1,
        0,
        1,
        vec![ModifierDef {
            target: TargetKind::City,
            channel: Channel::YieldFlat,
            predicate: Predicate::IsCapital,
            op: ModifierOp::AddYields(Yields::whole(1, 1, 1, 1, 1, 1)),
        }],
    );
    let oligarchy = add_gov(
        "oligarchy",
        "Oligarchy",
        Some(c_political_philosophy),
        1,
        1,
        1,
        1,
        vec![ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::Any(vec![
                Predicate::UnitClass(UnitClass::Melee),
                Predicate::UnitClass(UnitClass::AntiCavalry),
                Predicate::UnitClass(UnitClass::NavalMelee),
            ]),
            op: ModifierOp::Add(4),
        }],
    );
    let classical_republic = add_gov(
        "classical_republic",
        "Classical Republic",
        Some(c_political_philosophy),
        0,
        2,
        1,
        1,
        vec![
            ModifierDef {
                target: TargetKind::City,
                channel: Channel::Amenities,
                predicate: Predicate::Always,
                op: ModifierOp::Add(1),
            },
            ModifierDef {
                target: TargetKind::City,
                channel: Channel::Housing,
                predicate: Predicate::Always,
                op: ModifierOp::Add(1),
            },
        ],
    );

    // --- Wonders ---
    let mut add_wonder = |key: &str,
                          name: &str,
                          era: Era,
                          cost: i32,
                          tech: Option<TechKind>,
                          civic: Option<CivicKind>,
                          yields: Yields,
                          modifiers: Vec<ModifierDef>|
     -> WonderKind {
        let kind = WonderKind::new(r.wonders.len() as u16);
        r.wonders.push(WonderDef {
            kind,
            key: key.into(),
            name: name.into(),
            era,
            cost,
            prereq_tech: tech,
            prereq_civic: civic,
            yields,
            amenities: 0,
            housing: 0,
            modifiers,
        });
        kind
    };

    let stonehenge = add_wonder("stonehenge", "Stonehenge", Era::Ancient, 180, Some(astrology), None, Yields::whole(0, 0, 0, 0, 0, 2), vec![]);
    let pyramids = add_wonder(
        "pyramids",
        "Pyramids",
        Era::Ancient,
        220,
        Some(masonry),
        None,
        Yields::whole(0, 0, 0, 0, 2, 0),
        vec![ModifierDef {
            target: TargetKind::Player,
            channel: Channel::BuilderCharges,
            predicate: Predicate::Always,
            op: ModifierOp::Add(1),
        }],
    );
    let oracle = add_wonder("oracle", "Oracle", Era::Ancient, 290, None, Some(c_mysticism), Yields::whole(0, 0, 0, 0, 1, 1), vec![]);

    // --- Promotions (100% declarative modifiers!) ---
    let mut add_promo = |key: &str,
                         name: &str,
                         class: UnitClass,
                         tier: u8,
                         modifiers: Vec<ModifierDef>|
     -> PromotionKind {
        let kind = PromotionKind::new(r.promotions.len() as u16);
        r.promotions.push(PromotionDef {
            kind,
            key: key.into(),
            name: name.into(),
            unit_class: class,
            tier,
            modifiers,
        });
        kind
    };

    let battlecry = add_promo(
        "battlecry",
        "Battlecry",
        UnitClass::Melee,
        1,
        vec![ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::Any(vec![
                Predicate::CombatVsUnitClass(UnitClass::Melee),
                Predicate::CombatVsUnitClass(UnitClass::Ranged),
            ]),
            op: ModifierOp::Add(7),
        }],
    );
    let tortoise = add_promo(
        "tortoise",
        "Tortoise",
        UnitClass::Melee,
        1,
        vec![ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::All(vec![
                Predicate::CombatDefending,
                Predicate::CombatMethod(AttackMode::Ranged),
            ]),
            op: ModifierOp::Add(10),
        }],
    );
    let volley = add_promo(
        "volley",
        "Volley",
        UnitClass::Ranged,
        1,
        vec![ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::All(vec![
                Predicate::CombatAttacking,
                Predicate::CombatMethod(AttackMode::Ranged),
            ]),
            op: ModifierOp::Add(5),
        }],
    );
    let garrison = add_promo(
        "garrison",
        "Garrison",
        UnitClass::Ranged,
        1,
        vec![ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::CombatOnDistrictOrCity,
            op: ModifierOp::Add(10),
        }],
    );

    // --- Projects (Space Race) ---
    let mut add_proj = |key: &str, name: &str, cost: i32, stage: u8| -> ProjectKind {
        let kind = ProjectKind::new(r.projects.len() as u16);
        r.projects.push(ProjectDef {
            kind,
            key: key.into(),
            name: name.into(),
            district: spaceport,
            cost,
            prereq_tech: Some(rocketry),
            is_space_race: true,
            space_stage: stage,
        });
        kind
    };
    let earth_satellite = add_proj("earth_satellite", "Launch Earth Satellite", 900, 1);
    let moon_landing = add_proj("moon_landing", "Launch Moon Landing", 1500, 2);
    let mars_colony = add_proj("mars_colony", "Launch Mars Colony", 1800, 3);
    let exoplanet = add_proj("exoplanet", "Launch Exoplanet Expedition", 2100, 4);

    // --- Beliefs (Pantheons, Founder, Follower) ---
    let mut add_belief = |key: &str, name: &str, kind: BeliefKind, yields: Yields, combat: i32| {
        let id = c6_core::BeliefId::new(r.beliefs.len() as u32);
        r.beliefs.push(BeliefDef {
            id,
            key: key.into(),
            name: name.into(),
            kind,
            yields,
            combat_bonus: combat,
        });
        id
    };
    let belief_religious_settlements = add_belief(
        "religious_settlements",
        "Religious Settlements",
        BeliefKind::Pantheon,
        Yields::whole(0, 0, 0, 0, 1, 0),
        0,
    );
    let belief_fertility_rites = add_belief(
        "fertility_rites",
        "Fertility Rites",
        BeliefKind::Pantheon,
        Yields::whole(1, 0, 0, 0, 0, 0),
        0,
    );
    let belief_god_of_craftsmen = add_belief(
        "god_of_craftsmen",
        "God of Craftsmen",
        BeliefKind::Pantheon,
        Yields::whole(0, 1, 0, 0, 0, 1),
        0,
    );
    let belief_tithe = add_belief(
        "tithe",
        "Tithe",
        BeliefKind::Founder,
        Yields::whole(0, 0, 3, 0, 0, 0),
        0,
    );
    let belief_choral_music = add_belief(
        "choral_music",
        "Choral Music",
        BeliefKind::Follower,
        Yields::whole(0, 0, 0, 0, 2, 0),
        0,
    );
    let belief_work_ethic = add_belief(
        "work_ethic",
        "Work Ethic",
        BeliefKind::Follower,
        Yields::whole(0, 2, 0, 0, 0, 0),
        0,
    );

    let ids = StockIds {
        settler,
        builder,
        scout,
        warrior,
        slinger,
        archer,
        spearman,
        heavy_chariot,
        horseman,
        swordsman,
        catapult,
        knight,
        crossbowman,
        musketman,
        infantry,
        galley,
        caravel,
        trader,
        missionary,
        apostle,
        great_prophet,
        great_general,
        battering_ram,
        siege_tower,
        aircraft_carrier,
        bomber,
        fighter,
        spy,
        naturalist,
        antiair_gun,
        ironclad,
        military_engineer,
        great_writer,
        great_artist,
        great_musician,

        belief_religious_settlements,
        belief_fertility_rites,
        belief_god_of_craftsmen,
        belief_tithe,
        belief_choral_music,
        belief_work_ethic,
        city_center,
        campus,
        holy_site,
        commercial_hub,
        harbor,
        encampment,
        theater_square,
        industrial_zone,
        entertainment_complex,
        spaceport,
        palace,
        monument,
        granary,
        water_mill,
        ancient_walls,
        medieval_walls,
        library,
        university,
        shrine,
        temple,
        market,
        lighthouse,
        barracks,
        amphitheater,
        workshop,
        factory,
        coal_plant,
        oil_plant,
        nuclear_plant,
        research_lab,
        arena,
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
        wheat,
        cattle,
        stone,
        iron,
        horses,
        niter,
        coal,
        oil,
        uranium,
        aluminum,
        wine,
        silk,
        diamonds,
        fish,
        pottery,
        animal_husbandry,
        mining,
        sailing,
        astrology,
        irrigation,
        writing,
        archery,
        masonry,
        bronze_working,
        wheel,
        shipbuilding,
        horseback_riding,
        iron_working,
        currency,
        engineering,
        construction,
        machinery,
        stirrups,
        apprenticeship,
        cartography,
        gunpowder,
        rocketry,
        c_code_of_laws,
        c_craftsmanship,
        c_foreign_trade,
        c_military_tradition,
        c_state_workforce,
        c_early_empire,
        c_mysticism,
        c_games_and_recreation,
        c_political_philosophy,
        c_drama_and_poetry,
        discipline,
        urban_planning,
        god_king,
        agoge,
        colonization,
        conscription,
        oligarchic_legacy,
        chiefdom,
        autocracy,
        oligarchy,
        classical_republic,
        stonehenge,
        pyramids,
        oracle,
        battlecry,
        tortoise,
        volley,
        garrison,
        earth_satellite,
        moon_landing,
        mars_colony,
        exoplanet,
    };

    (Arc::new(CompiledRules::new(r)), ids)
}

static STOCK: LazyLock<(Arc<CompiledRules>, StockIds)> = LazyLock::new(build_stock_rules);

pub fn stock_rules() -> (&'static Arc<CompiledRules>, StockIds) {
    (&STOCK.0, STOCK.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_catalog_compiles_and_indexes_modifiers() {
        let (rules, ids) = stock_rules();
        assert_eq!(rules.unit(ids.warrior).melee, 20);
        assert_eq!(rules.unit(ids.warrior).upgrade_to, Some(ids.swordsman));
        assert!(!rules.modifiers.slice(TargetKind::Combat, Channel::CombatStrength).is_empty());
        assert!(!rules.modifiers.slice(TargetKind::City, Channel::YieldFlat).is_empty());
    }
}
