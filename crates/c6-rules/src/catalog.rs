//! Stock Gathering Storm core ruleset builder.
//! Exposes `StockIds` with exact typed indices for fast lookups in tests,
//! map generation, and policies without ever comparing strings.

mod global;
mod tiles;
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
    pub great_admiral: UnitKind,
    pub great_engineer: UnitKind,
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
    pub missile_silo: ImprovementKind,
    pub mountain_tunnel: ImprovementKind,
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
    pub c_medieval_faires: CivicKind,
    pub c_military_tradition: CivicKind,
    pub c_state_workforce: CivicKind,
    pub c_civil_service: CivicKind,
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
    pub lagrange_laser: ProjectKind,
    pub terrestrial_laser: ProjectKind,
}

fn terrain_mask(terrains: &[Terrain]) -> u8 {
    terrains.iter().fold(0u8, |m, &t| m | (1u8 << (t as u8)))
}

pub fn build_stock_rules() -> (Arc<CompiledRules>, StockIds) {
    let mut r = Ruleset {
        name: "Gathering Storm Core".into(),
        boost_percent: 40,
        natural_wonders: [
            ("Mount Kilimanjaro", true, Yields::whole(2, 0, 0, 0, 0, 0)),
            ("Matterhorn", false, Yields::whole(0, 0, 0, 0, 1, 0)),
            ("Mount Vesuvius", true, Yields::whole(0, 1, 0, 0, 0, 0)),
            ("Mount Everest", false, Yields::whole(0, 0, 0, 0, 0, 1)),
            ("Tsingy de Bemaraha", false, Yields::whole(0, 0, 0, 1, 1, 0)),
        ]
        .into_iter()
        .map(|(name, volcano, adjacent)| NaturalWonderDef {
            name: name.into(),
            volcano,
            adjacent,
        })
        .collect(),
        ..Ruleset::default()
    };

    global::install(&mut r);
    crate::research::install(&mut r);
    let tech = |key: &str| {
        r.techs
            .iter()
            .find(|t| t.key == key)
            .expect("stock tech")
            .kind
    };
    let civic = |key: &str| {
        r.civics
            .iter()
            .find(|c| c.key == key)
            .expect("stock civic")
            .kind
    };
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
    let fission = tech("nuclear_fission");
    let fusion = tech("nuclear_fusion");
    let c_code_of_laws = civic("code_of_laws");
    let c_craftsmanship = civic("craftsmanship");
    let c_foreign_trade = civic("foreign_trade");
    let c_medieval_faires = civic("medieval_faires");
    let c_military_tradition = civic("military_tradition");
    let c_state_workforce = civic("state_workforce");
    let c_civil_service = civic("civil_service");
    let c_early_empire = civic("early_empire");
    let c_mysticism = civic("mysticism");
    let c_games_and_recreation = civic("games_and_recreation");
    let c_political_philosophy = civic("political_philosophy");
    let c_drama_and_poetry = civic("drama_and_poetry");

    let tiles::TileIds {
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
        missile_silo,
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
    } = tiles::install(&mut r);
    crate::structures::install(&mut r);
    let city_center = r
        .districts
        .iter()
        .find(|d| d.key == "city_center")
        .unwrap()
        .kind;
    let campus = r.districts.iter().find(|d| d.key == "campus").unwrap().kind;
    let holy_site = r
        .districts
        .iter()
        .find(|d| d.key == "holy_site")
        .unwrap()
        .kind;
    let commercial_hub = r
        .districts
        .iter()
        .find(|d| d.key == "commercial_hub")
        .unwrap()
        .kind;
    let harbor = r.districts.iter().find(|d| d.key == "harbor").unwrap().kind;
    let encampment = r
        .districts
        .iter()
        .find(|d| d.key == "encampment")
        .unwrap()
        .kind;
    let theater_square = r
        .districts
        .iter()
        .find(|d| d.key == "theater_square")
        .unwrap()
        .kind;
    let industrial_zone = r
        .districts
        .iter()
        .find(|d| d.key == "industrial_zone")
        .unwrap()
        .kind;
    let entertainment_complex = r
        .districts
        .iter()
        .find(|d| d.key == "entertainment_complex")
        .unwrap()
        .kind;
    let spaceport = r
        .districts
        .iter()
        .find(|d| d.key == "spaceport")
        .unwrap()
        .kind;
    let palace = r.buildings.iter().find(|d| d.key == "palace").unwrap().kind;
    let monument = r
        .buildings
        .iter()
        .find(|d| d.key == "monument")
        .unwrap()
        .kind;
    let granary = r
        .buildings
        .iter()
        .find(|d| d.key == "granary")
        .unwrap()
        .kind;
    let water_mill = r
        .buildings
        .iter()
        .find(|d| d.key == "water_mill")
        .unwrap()
        .kind;
    let ancient_walls = r
        .buildings
        .iter()
        .find(|d| d.key == "ancient_walls")
        .unwrap()
        .kind;
    let medieval_walls = r
        .buildings
        .iter()
        .find(|d| d.key == "medieval_walls")
        .unwrap()
        .kind;
    let library = r
        .buildings
        .iter()
        .find(|d| d.key == "library")
        .unwrap()
        .kind;
    let university = r
        .buildings
        .iter()
        .find(|d| d.key == "university")
        .unwrap()
        .kind;
    let shrine = r.buildings.iter().find(|d| d.key == "shrine").unwrap().kind;
    let temple = r.buildings.iter().find(|d| d.key == "temple").unwrap().kind;
    let market = r.buildings.iter().find(|d| d.key == "market").unwrap().kind;
    let lighthouse = r
        .buildings
        .iter()
        .find(|d| d.key == "lighthouse")
        .unwrap()
        .kind;
    let barracks = r
        .buildings
        .iter()
        .find(|d| d.key == "barracks")
        .unwrap()
        .kind;
    let amphitheater = r
        .buildings
        .iter()
        .find(|d| d.key == "amphitheater")
        .unwrap()
        .kind;
    let workshop = r
        .buildings
        .iter()
        .find(|d| d.key == "workshop")
        .unwrap()
        .kind;
    let arena = r.buildings.iter().find(|d| d.key == "arena").unwrap().kind;
    let factory = r
        .buildings
        .iter()
        .find(|d| d.key == "factory")
        .unwrap()
        .kind;
    let coal_plant = r
        .buildings
        .iter()
        .find(|d| d.key == "coal_power_plant")
        .unwrap()
        .kind;
    let oil_plant = r
        .buildings
        .iter()
        .find(|d| d.key == "oil_power_plant")
        .unwrap()
        .kind;
    let nuclear_plant = r
        .buildings
        .iter()
        .find(|d| d.key == "nuclear_power_plant")
        .unwrap()
        .kind;
    let research_lab = r
        .buildings
        .iter()
        .find(|d| d.key == "research_lab")
        .unwrap()
        .kind;
    for (kind, fuel, output_per_fuel) in [
        (coal_plant, coal, 4),
        (oil_plant, oil, 4),
        (nuclear_plant, uranium, 16),
    ] {
        r.buildings[kind.index()].plant = Some(PowerPlant {
            fuel,
            output_per_fuel,
            range: 6,
        });
    }
    for (rank, bonus) in [
        (MilitaryFormation::Corps, 10),
        (MilitaryFormation::Army, 17),
    ] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Combat,
            channel: Channel::CombatStrength,
            predicate: Predicate::Formation(rank),
            op: ModifierOp::Add(bonus),
        });
    }
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::Combat,
        channel: Channel::CombatStrength,
        predicate: Predicate::ResourceShortage,
        op: ModifierOp::Add(-5),
    });
    r.buildings[monument.index()].modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::LoyaltyPerTurn,
        predicate: Predicate::Always,
        op: ModifierOp::Add(1),
    });

    crate::units::install(&mut r);
    let unit = |key: &str| {
        r.units
            .iter()
            .find(|u| u.key == key)
            .expect("stock unit")
            .kind
    };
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
    let great_admiral = unit("great_admiral");
    let great_engineer = unit("great_engineer");
    let great_writer = unit("great_writer");
    let great_artist = unit("great_artist");
    let great_musician = unit("great_musician");

    crate::governance::populate(&mut r);
    let government = |key: &str| r.governments.iter().find(|g| g.key == key).unwrap().kind;
    let chiefdom = government("chiefdom");
    let autocracy = government("autocracy");
    let oligarchy = government("oligarchy");
    let classical_republic = government("classical_republic");
    let policy = |key: &str| r.policies.iter().find(|g| g.key == key).unwrap().kind;
    let discipline = policy("discipline");
    let urban_planning = policy("urban_planning");
    let god_king = policy("god_king");
    let agoge = policy("agoge");
    let colonization = policy("colonization");
    let conscription = policy("conscription");
    let oligarchic_legacy = policy("oligarchic_legacy");

    let stonehenge = r
        .wonders
        .iter()
        .find(|d| d.key == "stonehenge")
        .unwrap()
        .kind;
    let pyramids = r.wonders.iter().find(|d| d.key == "pyramids").unwrap().kind;
    let oracle = r.wonders.iter().find(|d| d.key == "oracle").unwrap().kind;
    r.wonders[pyramids.index()].modifiers.push(ModifierDef {
        target: TargetKind::Player,
        channel: Channel::BuilderCharges,
        predicate: Predicate::Always,
        op: ModifierOp::Add(1),
    });

    crate::promotions::populate(&mut r);
    let promotion = |key: &str| r.promotions.iter().find(|p| p.key == key).unwrap().kind;
    let battlecry = promotion("battlecry");
    let tortoise = promotion("tortoise");
    let volley = promotion("volley");
    let garrison = promotion("garrison");

    // Keep the original project IDs stable for queued orders in saved matches.
    let project_tech = |key: &str| r.techs.iter().find(|t| t.key == key).unwrap().kind;
    let mut add_proj = |key: &str, name: &str, cost: i32, tech: &str, mission: SpaceProject| {
        let kind = ProjectKind::new(r.projects.len() as u16);
        r.projects.push(ProjectDef {
            once_per_player: true,
            progress_target_percent: None,
            citizen_pressure_q8: 0,
            completion_loyalty: 0,
            kind,
            key: key.into(),
            name: name.into(),
            district: spaceport,
            cost,
            prereq_tech: Some(project_tech(tech)),
            space: Some(mission),
            weapon: None,
        });
        kind
    };
    let earth_satellite = add_proj(
        "earth_satellite",
        "Launch Earth Satellite",
        900,
        "rocketry",
        SpaceProject::EarthSatellite,
    );
    let moon_landing = add_proj(
        "moon_landing",
        "Launch Moon Landing",
        1500,
        "satellites",
        SpaceProject::MoonLanding,
    );
    let mars_colony = add_proj(
        "mars_colony",
        "Launch Mars Colony",
        1800,
        "nanotechnology",
        SpaceProject::MarsColony,
    );
    let exoplanet = add_proj(
        "exoplanet",
        "Launch Exoplanet Expedition",
        2100,
        "smart_materials",
        SpaceProject::Expedition,
    );

    for (device, tech_key, unlock, name, build, title, cost) in [
        (
            Device::Nuclear,
            fission,
            "manhattan_project",
            "Manhattan Project",
            "build_nuclear_device",
            "Build Nuclear Device",
            800,
        ),
        (
            Device::Thermonuclear,
            fusion,
            "operation_ivy",
            "Operation Ivy",
            "build_thermonuclear_device",
            "Build Thermonuclear Device",
            1000,
        ),
    ] {
        let prereq_tech = Some(tech_key);
        for (key, name, cost, weapon) in [
            (unlock, name, 1000, WeaponProject::Unlock(device)),
            (build, title, cost, WeaponProject::Produce(device, uranium)),
        ] {
            r.projects.push(ProjectDef {
                once_per_player: matches!(weapon, WeaponProject::Unlock(_)),
                progress_target_percent: None,
                citizen_pressure_q8: 0,
                completion_loyalty: 0,
                kind: ProjectKind::new(r.projects.len() as u16),
                key: key.into(),
                name: name.into(),
                district: city_center,
                cost,
                prereq_tech,
                weapon: Some(weapon),
                space: None,
            });
        }
    }
    let mut station = |key: &str, name: &str, space| {
        let kind = ProjectKind::new(r.projects.len() as u16);
        r.projects.push(ProjectDef {
            once_per_player: false,
            progress_target_percent: None,
            citizen_pressure_q8: 0,
            completion_loyalty: 0,
            kind,
            key: key.into(),
            name: name.into(),
            district: spaceport,
            cost: 600,
            prereq_tech: Some(project_tech("offworld_mission")),
            space: Some(space),
            weapon: None,
        });
        kind
    };
    let lagrange_laser = station(
        "lagrange_laser",
        "Lagrange Laser Station",
        SpaceProject::LagrangeLaser(aluminum),
    );
    let terrestrial_laser = station(
        "terrestrial_laser",
        "Terrestrial Laser Station",
        SpaceProject::TerrestrialLaser,
    );
    for (key, district_key) in [
        ("bread_and_circuses", "entertainment_complex"),
        ("water_bread_and_circuses", "water_entertainment_complex"),
    ] {
        let district = r
            .districts
            .iter()
            .find(|d| d.key == district_key)
            .expect("stock entertainment district")
            .kind;
        r.projects.push(ProjectDef {
            once_per_player: false,
            kind: ProjectKind::new(r.projects.len() as u16),
            key: key.into(),
            name: "Bread and Circuses".into(),
            district,
            cost: 25,
            progress_target_percent: Some(1500),
            citizen_pressure_q8: 256,
            completion_loyalty: 20,
            prereq_tech: None,
            weapon: None,
            space: None,
        });
    }
    crate::beliefs::populate(&mut r);
    let belief = |key: &str| r.beliefs.iter().find(|b| b.key == key).unwrap().id;
    let belief_religious_settlements = belief("religious_settlements");
    let belief_fertility_rites = belief("fertility_rites");
    let belief_god_of_craftsmen = belief("god_of_craftsmen");
    let belief_tithe = belief("tithe");
    let belief_choral_music = belief("choral_music");
    let belief_work_ethic = belief("work_ethic");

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
        great_admiral,
        great_engineer,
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
        missile_silo,
        mountain_tunnel,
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
        c_medieval_faires,
        c_military_tradition,
        c_state_workforce,
        c_civil_service,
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
        lagrange_laser,
        terrestrial_laser,
    };

    r.camp_inspiration = Some(ids.c_military_tradition);
    crate::leaders::populate(&mut r, ids);
    crate::wonders::populate(&mut r, ids);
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
        assert!(
            !rules
                .modifiers
                .slice(TargetKind::Combat, Channel::CombatStrength)
                .is_empty()
        );
        assert!(
            !rules
                .modifiers
                .slice(TargetKind::City, Channel::YieldFlat)
                .is_empty()
        );
    }
}
