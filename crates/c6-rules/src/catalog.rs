//! Stock Gathering Storm core ruleset builder.
//! Exposes `StockIds` with exact typed indices for fast lookups in tests,
//! map generation, and policies without ever comparing strings.

use crate::defs::*;
use crate::modifier::{Channel, CompiledRules, ModifierDef, ModifierOp, Predicate, TargetKind};
use c6_core::{
    BitMask128, BuildingKind, CivicKind, DistrictKind, GovernmentKind, ImprovementKind, PolicyKind,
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
    // Resources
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

fn mask_of<I: Copy>(items: &[I], idx: impl Fn(I) -> usize) -> BitMask128 {
    let mut m = BitMask128::EMPTY;
    for &item in items {
        m.insert(idx(item));
    }
    m
}

pub fn build_stock_rules() -> (Arc<CompiledRules>, StockIds) {
    let mut r = Ruleset {
        name: "Gathering Storm Core".into(),
        boost_percent: 40,
        ..Ruleset::default()
    };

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

    // --- Techs ---
    let mut add_tech = |key: &str,
                        name: &str,
                        era: Era,
                        cost: i32,
                        prereqs: &[TechKind],
                        embark: bool,
                        ocean: bool|
     -> TechKind {
        let kind = TechKind::new(r.techs.len() as u16);
        r.techs.push(TechDef {
            kind,
            key: key.into(),
            name: name.into(),
            era,
            cost,
            prereqs: mask_of(prereqs, TechKind::index),
            allows_embark: embark,
            allows_ocean: ocean,
        });
        kind
    };

    let pottery = add_tech("pottery", "Pottery", Era::Ancient, 25, &[], false, false);
    let animal_husbandry = add_tech(
        "animal_husbandry",
        "Animal Husbandry",
        Era::Ancient,
        25,
        &[],
        false,
        false,
    );
    let mining = add_tech("mining", "Mining", Era::Ancient, 25, &[], false, false);
    let sailing = add_tech("sailing", "Sailing", Era::Ancient, 50, &[], false, false);
    let astrology = add_tech("astrology", "Astrology", Era::Ancient, 50, &[], false, false);
    let irrigation = add_tech(
        "irrigation",
        "Irrigation",
        Era::Ancient,
        50,
        &[pottery],
        false,
        false,
    );
    let writing = add_tech(
        "writing",
        "Writing",
        Era::Ancient,
        50,
        &[pottery],
        false,
        false,
    );
    let archery = add_tech(
        "archery",
        "Archery",
        Era::Ancient,
        50,
        &[animal_husbandry],
        false,
        false,
    );
    let masonry = add_tech("masonry", "Masonry", Era::Ancient, 80, &[mining], false, false);
    let bronze_working = add_tech(
        "bronze_working",
        "Bronze Working",
        Era::Ancient,
        80,
        &[mining],
        false,
        false,
    );
    let wheel = add_tech("wheel", "The Wheel", Era::Ancient, 80, &[mining], false, false);
    let shipbuilding = add_tech(
        "shipbuilding",
        "Shipbuilding",
        Era::Classical,
        200,
        &[sailing],
        true,
        false,
    );
    let horseback_riding = add_tech(
        "horseback_riding",
        "Horseback Riding",
        Era::Classical,
        120,
        &[archery],
        false,
        false,
    );
    let iron_working = add_tech(
        "iron_working",
        "Iron Working",
        Era::Classical,
        120,
        &[bronze_working],
        false,
        false,
    );
    let currency = add_tech(
        "currency",
        "Currency",
        Era::Classical,
        120,
        &[writing],
        false,
        false,
    );
    let engineering = add_tech(
        "engineering",
        "Engineering",
        Era::Classical,
        200,
        &[wheel],
        false,
        false,
    );
    let construction = add_tech(
        "construction",
        "Construction",
        Era::Classical,
        200,
        &[masonry, horseback_riding],
        false,
        false,
    );
    let machinery = add_tech(
        "machinery",
        "Machinery",
        Era::Medieval,
        300,
        &[iron_working, engineering],
        false,
        false,
    );
    let stirrups = add_tech(
        "stirrups",
        "Stirrups",
        Era::Medieval,
        390,
        &[horseback_riding],
        false,
        false,
    );
    let apprenticeship = add_tech(
        "apprenticeship",
        "Apprenticeship",
        Era::Medieval,
        300,
        &[currency, horseback_riding],
        false,
        false,
    );
    let cartography = add_tech(
        "cartography",
        "Cartography",
        Era::Renaissance,
        540,
        &[shipbuilding],
        false,
        true,
    );
    let gunpowder = add_tech(
        "gunpowder",
        "Gunpowder",
        Era::Renaissance,
        660,
        &[apprenticeship, stirrups],
        false,
        false,
    );
    let rocketry = add_tech(
        "rocketry",
        "Rocketry",
        Era::Atomic,
        1480,
        &[gunpowder, machinery],
        false,
        false,
    );

    let celestial_navigation = add_tech("celestial_navigation", "Celestial Navigation",
        Era::Classical, 120, &[sailing, astrology], false, false);

    // --- Civics ---
    let mut add_civic = |key: &str,
                         name: &str,
                         era: Era,
                         cost: i32,
                         prereqs: &[CivicKind],
                         flanking: bool,
                         envoys: u8|
     -> CivicKind {
        let kind = CivicKind::new(r.civics.len() as u16);
        r.civics.push(CivicDef {
            kind,
            key: key.into(),
            name: name.into(),
            era,
            cost,
            prereqs: mask_of(prereqs, CivicKind::index),
            unlocks_flanking: flanking,
            envoy_grant: envoys,
            trade_routes: u8::from(key == "foreign_trade"),
            governor_titles: u8::from(matches!(key, "state_workforce" | "early_empire")),
        });
        kind
    };

    let c_code_of_laws = add_civic("code_of_laws", "Code of Laws", Era::Ancient, 20, &[], false, 0);
    let c_craftsmanship = add_civic(
        "craftsmanship",
        "Craftsmanship",
        Era::Ancient,
        40,
        &[c_code_of_laws],
        false,
        0,
    );
    let c_foreign_trade = add_civic(
        "foreign_trade",
        "Foreign Trade",
        Era::Ancient,
        40,
        &[c_code_of_laws],
        false,
        0,
    );
    let c_military_tradition = add_civic(
        "military_tradition",
        "Military Tradition",
        Era::Ancient,
        50,
        &[c_craftsmanship],
        true,
        1,
    );
    let c_state_workforce = add_civic(
        "state_workforce",
        "State Workforce",
        Era::Ancient,
        70,
        &[c_craftsmanship],
        false,
        0,
    );
    let c_early_empire = add_civic(
        "early_empire",
        "Early Empire",
        Era::Ancient,
        70,
        &[c_foreign_trade],
        false,
        0,
    );
    let c_mysticism = add_civic(
        "mysticism",
        "Mysticism",
        Era::Ancient,
        50,
        &[c_foreign_trade],
        false,
        1,
    );
    let c_games_and_recreation = add_civic(
        "games_and_recreation",
        "Games and Recreation",
        Era::Classical,
        110,
        &[c_state_workforce],
        false,
        0,
    );
    let c_political_philosophy = add_civic(
        "political_philosophy",
        "Political Philosophy",
        Era::Classical,
        110,
        &[c_state_workforce, c_early_empire],
        false,
        0,
    );
    let c_drama_and_poetry = add_civic(
        "drama_and_poetry",
        "Drama and Poetry",
        Era::Classical,
        110,
        &[c_early_empire],
        false,
        0,
    );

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
    let niter = add_res("niter", "Niter", ResourceClass::Strategic, Some(gunpowder), mine, Yields::whole(1, 1, 0, 0, 0, 0));
    let wine = add_res("wine", "Wine", ResourceClass::Luxury, None, plantation, Yields::whole(1, 0, 1, 0, 0, 0));
    let silk = add_res("silk", "Silk", ResourceClass::Luxury, None, plantation, Yields::whole(0, 0, 0, 0, 1, 0));
    let diamonds = add_res("diamonds", "Diamonds", ResourceClass::Luxury, None, mine, Yields::whole(0, 0, 3, 0, 0, 0));
    let fish = add_res("fish", "Fish", ResourceClass::Bonus, None, fishing_boats, Yields::whole(1, 0, 0, 0, 0, 0));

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

    r.buildings[monument.index()].modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::LoyaltyPerTurn,
        predicate: Predicate::Always,
        op: ModifierOp::Add(1),
    });

    // --- Units ---
    let mut add_unit = |def: UnitDef| -> UnitKind {
        let kind = UnitKind::new(r.units.len() as u16);
        let mut def = def;
        def.kind = kind;
        r.units.push(def);
        kind
    };

    let melee_flags = UnitFlags {
        exerts_zoc: true,
        can_capture_cities: true,
        can_attack_after_moving: true,
        ..UnitFlags::default()
    };
    let ranged_flags = UnitFlags {
        can_attack_after_moving: true,
        ..UnitFlags::default()
    };
    let cav_flags = UnitFlags {
        exerts_zoc: true,
        ignores_zoc: true,
        can_capture_cities: true,
        can_attack_after_moving: true,
        ..UnitFlags::default()
    };
    let siege_flags = UnitFlags {
        can_attack_after_moving: false,
        ..UnitFlags::default()
    };

    let settler = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "settler".into(),
        name: "Settler".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Civilian,
        formation: FormationClass::Civilian,
        base_movement: 2,
        sight: 3,
        melee: 0,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 80,
        cost_progression: 30,
        faith_cost: 0,
        population_cost: 1,
        maintenance: 0,
        charges: 1,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: UnitFlags {
            can_found_city: true,
            capturable_civilian: true,
            ..UnitFlags::default()
        },
        modifiers: Vec::new(),
    });
    let builder = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "builder".into(),
        name: "Builder".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Civilian,
        formation: FormationClass::Civilian,
        base_movement: 2,
        sight: 2,
        melee: 0,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 50,
        cost_progression: 4,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 3,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: UnitFlags {
            can_improve: true,
            capturable_civilian: true,
            ..UnitFlags::default()
        },
        modifiers: Vec::new(),
    });
    let scout = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "scout".into(),
        name: "Scout".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Recon,
        formation: FormationClass::LandCombat,
        base_movement: 3,
        sight: 2,
        melee: 10,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 30,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 0,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: melee_flags,
        modifiers: Vec::new(),
    });
    let warrior = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "warrior".into(),
        name: "Warrior".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Melee,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 20,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 40,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 0,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: Some(iron_working),
        upgrade_to: None,
        flags: melee_flags,
        modifiers: Vec::new(),
    });
    let slinger = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "slinger".into(),
        name: "Slinger".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Ranged,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 5,
        ranged: 15,
        bombard: 0,
        range: 1,
        cost: 35,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 0,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: Some(archery),
        upgrade_to: None,
        flags: ranged_flags,
        modifiers: Vec::new(),
    });
    let archer = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "archer".into(),
        name: "Archer".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Ranged,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 15,
        ranged: 25,
        bombard: 0,
        range: 2,
        cost: 60,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 1,
        charges: 0,
        prereq_tech: Some(archery),
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: Some(machinery),
        upgrade_to: None,
        flags: ranged_flags,
        modifiers: Vec::new(),
    });
    let spearman = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "spearman".into(),
        name: "Spearman".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::AntiCavalry,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 25,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 65,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 1,
        charges: 0,
        prereq_tech: Some(bronze_working),
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: melee_flags,
        modifiers: Vec::new(),
    });
    let heavy_chariot = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "heavy_chariot".into(),
        name: "Heavy Chariot".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::HeavyCavalry,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 28,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 65,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 1,
        charges: 0,
        prereq_tech: Some(wheel),
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: Some(stirrups),
        upgrade_to: None,
        flags: cav_flags,
        modifiers: Vec::new(),
    });
    let horseman = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "horseman".into(),
        name: "Horseman".into(),
        era: Era::Classical,
        domain: Domain::Land,
        class: UnitClass::LightCavalry,
        formation: FormationClass::LandCombat,
        base_movement: 4,
        sight: 2,
        melee: 36,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 80,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 2,
        charges: 0,
        prereq_tech: Some(horseback_riding),
        prereq_civic: None,
        prereq_resource: Some(horses),
        resource_cost: 20,
        obsolete_tech: None,
        upgrade_to: None,
        flags: cav_flags,
        modifiers: Vec::new(),
    });
    let swordsman = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "swordsman".into(),
        name: "Swordsman".into(),
        era: Era::Classical,
        domain: Domain::Land,
        class: UnitClass::Melee,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 35,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 90,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 2,
        charges: 0,
        prereq_tech: Some(iron_working),
        prereq_civic: None,
        prereq_resource: Some(iron),
        resource_cost: 20,
        obsolete_tech: Some(gunpowder),
        upgrade_to: None,
        flags: melee_flags,
        modifiers: Vec::new(),
    });
    let catapult = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "catapult".into(),
        name: "Catapult".into(),
        era: Era::Classical,
        domain: Domain::Land,
        class: UnitClass::Siege,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 23,
        ranged: 0,
        bombard: 35,
        range: 2,
        cost: 120,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 2,
        charges: 0,
        prereq_tech: Some(engineering),
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: siege_flags,
        modifiers: Vec::new(),
    });
    let knight = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "knight".into(),
        name: "Knight".into(),
        era: Era::Medieval,
        domain: Domain::Land,
        class: UnitClass::HeavyCavalry,
        formation: FormationClass::LandCombat,
        base_movement: 4,
        sight: 2,
        melee: 50,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 220,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 4,
        charges: 0,
        prereq_tech: Some(stirrups),
        prereq_civic: None,
        prereq_resource: Some(iron),
        resource_cost: 20,
        obsolete_tech: None,
        upgrade_to: None,
        flags: cav_flags,
        modifiers: Vec::new(),
    });
    let crossbowman = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "crossbowman".into(),
        name: "Crossbowman".into(),
        era: Era::Medieval,
        domain: Domain::Land,
        class: UnitClass::Ranged,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 30,
        ranged: 40,
        bombard: 0,
        range: 2,
        cost: 180,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 3,
        charges: 0,
        prereq_tech: Some(machinery),
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: ranged_flags,
        modifiers: Vec::new(),
    });
    let musketman = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "musketman".into(),
        name: "Musketman".into(),
        era: Era::Renaissance,
        domain: Domain::Land,
        class: UnitClass::Melee,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 55,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 240,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 4,
        charges: 0,
        prereq_tech: Some(gunpowder),
        prereq_civic: None,
        prereq_resource: Some(niter),
        resource_cost: 20,
        obsolete_tech: None,
        upgrade_to: None,
        flags: melee_flags,
        modifiers: Vec::new(),
    });
    let infantry = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "infantry".into(),
        name: "Infantry".into(),
        era: Era::Modern,
        domain: Domain::Land,
        class: UnitClass::Melee,
        formation: FormationClass::LandCombat,
        base_movement: 2,
        sight: 2,
        melee: 75,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 430,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 6,
        charges: 0,
        prereq_tech: Some(rocketry),
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: melee_flags,
        modifiers: Vec::new(),
    });
    let galley = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "galley".into(),
        name: "Galley".into(),
        era: Era::Ancient,
        domain: Domain::Sea,
        class: UnitClass::NavalMelee,
        formation: FormationClass::Naval,
        base_movement: 3,
        sight: 2,
        melee: 30,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 65,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 1,
        charges: 0,
        prereq_tech: Some(sailing),
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: Some(cartography),
        upgrade_to: None,
        flags: melee_flags,
        modifiers: Vec::new(),
    });
    let caravel = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "caravel".into(),
        name: "Caravel".into(),
        era: Era::Renaissance,
        domain: Domain::Sea,
        class: UnitClass::NavalMelee,
        formation: FormationClass::Naval,
        base_movement: 4,
        sight: 3,
        melee: 55,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 240,
        cost_progression: 0,
        faith_cost: 0,
        population_cost: 0,
        maintenance: 4,
        charges: 0,
        prereq_tech: Some(cartography),
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: UnitFlags {
            can_enter_ocean: true,
            ..melee_flags
        },
        modifiers: Vec::new(),
    });

    let trader = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "trader".into(),
        name: "Trader".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Civilian,
        formation: FormationClass::Civilian,
        base_movement: 2,
        sight: 2,
        melee: 0,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 40,
        faith_cost: 0,
        cost_progression: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 0,
        prereq_tech: None,
        prereq_civic: Some(c_foreign_trade),
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: UnitFlags {
            is_trader: true,
            ignores_closed_borders: true,
            ..UnitFlags::default()
        },
        modifiers: Vec::new(),
    });
    let missionary = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "missionary".into(),
        name: "Missionary".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Religious,
        formation: FormationClass::Civilian,
        base_movement: 4,
        sight: 2,
        melee: 0,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 0,
        faith_cost: 75,
        cost_progression: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 3,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: UnitFlags {
            can_spread_religion: true,
            ignores_closed_borders: true,
            ..UnitFlags::default()
        },
        modifiers: Vec::new(),
    });
    let apostle = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "apostle".into(),
        name: "Apostle".into(),
        era: Era::Classical,
        domain: Domain::Land,
        class: UnitClass::Religious,
        formation: FormationClass::Civilian,
        base_movement: 4,
        sight: 2,
        melee: 0,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 0,
        faith_cost: 200,
        cost_progression: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 3,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: UnitFlags {
            can_spread_religion: true,
            ignores_closed_borders: true,
            ..UnitFlags::default()
        },
        modifiers: Vec::new(),
    });
    let great_prophet = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "great_prophet".into(),
        name: "Great Prophet".into(),
        era: Era::Ancient,
        domain: Domain::Land,
        class: UnitClass::Civilian,
        formation: FormationClass::Civilian,
        base_movement: 4,
        sight: 2,
        melee: 0,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 0,
        faith_cost: 0,
        cost_progression: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 1,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: UnitFlags {
            can_found_religion: true,
            ..UnitFlags::default()
        },
        modifiers: Vec::new(),
    });
    let great_general = add_unit(UnitDef {
        kind: UnitKind::NONE,
        key: "great_general".into(),
        name: "Great General".into(),
        era: Era::Classical,
        domain: Domain::Land,
        class: UnitClass::Civilian,
        formation: FormationClass::Civilian,
        base_movement: 4,
        sight: 2,
        melee: 0,
        ranged: 0,
        bombard: 0,
        range: 0,
        cost: 0,
        faith_cost: 0,
        cost_progression: 0,
        population_cost: 0,
        maintenance: 0,
        charges: 1,
        prereq_tech: None,
        prereq_civic: None,
        prereq_resource: None,
        resource_cost: 0,
        obsolete_tech: None,
        upgrade_to: None,
        flags: UnitFlags {
            general_aura: true,
            ..UnitFlags::default()
        },
        modifiers: Vec::new(),
    });

    // Wire upgrade chains.
    r.units[warrior.index()].upgrade_to = Some(swordsman);
    r.units[swordsman.index()].upgrade_to = Some(musketman);
    r.units[musketman.index()].upgrade_to = Some(infantry);
    r.units[slinger.index()].upgrade_to = Some(archer);
    r.units[archer.index()].upgrade_to = Some(crossbowman);
    r.units[heavy_chariot.index()].upgrade_to = Some(knight);
    r.units[galley.index()].upgrade_to = Some(caravel);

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
