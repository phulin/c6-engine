//! Gathering Storm trigger parameters. Resolve catalog keys once, keeping
//! dispatch typed and independent of the order of entity IDs.
use crate::{Ruleset, StockIds};
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, ImprovementKind, ResourceKind, TechKind, UnitKind,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reward {
    Eureka(TechKind),
    Inspiration(CivicKind),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boosts {
    pub technology: Vec<(TechKind, CivicKind)>,
    pub civic: Vec<(CivicKind, TechKind)>,
    pub government: [Reward; 3],
    pub inspiration_override: (CivicKind, i32),
    pub building: Vec<(BuildingKind, u8, Reward)>,
    pub astronomy: (BuildingKind, TechKind),
    pub district: Vec<(DistrictKind, u8, Reward)>,
    pub specialty: [(u8, Reward); 3],
    pub wonder: CivicKind,
    pub classical_wonder: TechKind,
    pub industrial_wonder: TechKind,
    pub conservation: (DistrictKind, CivicKind),
    pub airbase: CivicKind,
    pub improvement: Vec<(ImprovementKind, u8, bool, Reward)>,
    pub resource: Vec<(ResourceKind, ImprovementKind, Reward)>,
    pub steel: (UnitKind, ResourceKind, ImprovementKind, TechKind),
    pub unit: Vec<(UnitKind, u8, Reward)>,
    pub kill_with: Vec<(UnitKind, Reward)>,
    pub kill_target: (UnitKind, TechKind),
    pub corps: CivicKind,
    pub armies: TechKind,
    pub land_units: CivicKind,
    pub recruitment: CivicKind,
    pub population: [(u16, CivicKind); 2],
    pub empire: CivicKind,
    pub natural_wonder: TechKind,
    pub continent: CivicKind,
    pub writing: TechKind,
    pub city_states: CivicKind,
    pub pantheon: CivicKind,
    pub religion: CivicKind,
    pub conversion: CivicKind,
    pub park: TechKind,
    pub improved_tiles: CivicKind,
    pub barbarians: TechKind,
}

pub(crate) fn install(r: &mut Ruleset, ids: StockIds) {
    use Reward::*;
    macro_rules! kind {
        ($field:ident) => {
            |key: &str| {
                r.$field
                    .iter()
                    .find(|d| d.key == key)
                    .unwrap_or_else(|| panic!("unknown boost key {key}"))
                    .kind
            }
        };
    }
    let tech = kind!(techs);
    let civic = kind!(civics);
    let b = kind!(buildings);
    let d = kind!(districts);
    let u = kind!(units);
    let i = kind!(improvements);
    let resource = kind!(resources);
    let t = |k| Eureka(tech(k));
    let c = |k| Inspiration(civic(k));
    r.boosts = Some(Boosts {
        technology: vec![
            (tech("construction"), ids.c_games_and_recreation),
            (tech("astronomy"), civic("colonialism")),
            (tech("radio"), civic("mass_media")),
            (tech("nuclear_fission"), civic("cold_war")),
            (tech("telecommunications"), civic("social_media")),
            (tech("robotics"), civic("synthetic_technocracy")),
        ],
        civic: vec![
            (civic("feudalism"), tech("stirrups")),
            (civic("guilds"), tech("banking")),
            (civic("the_enlightenment"), tech("scientific_theory")),
            (civic("globalization"), tech("robotics")),
        ],
        inspiration_override: (civic("near_future_governance"), 90),
        government: [t("castles"), t("computers"), c("near_future_governance")],
        building: vec![
            (ids.water_mill, 1, t("construction")),
            (ids.ancient_walls, 1, t("engineering")),
            (b("armory"), 1, t("gunpowder")),
            (b("market"), 2, c("guilds")),
            (b("temple"), 2, c("divine_right")),
            (b("museum_art"), 1, c("opera_ballet")),
            (b("museum_artifact"), 1, c("natural_history")),
            (b("stock_exchange"), 2, c("capitalism")),
            (b("research_lab"), 1, c("nuclear_program")),
            (b("sewer"), 4, c("suffrage")),
            (b("military_academy"), 3, c("totalitarianism")),
            (b("factory"), 3, c("class_struggle")),
            (b("airport"), 2, c("globalization")),
            (b("university"), 2, t("printing")),
            (b("workshop"), 2, t("industrialization")),
            (b("shipyard"), 2, t("steam_power")),
            (b("bank"), 2, t("economics")),
            (b("oil_power_plant"), 1, t("advanced_ballistics")),
            (b("broadcast_center"), 2, t("satellites")),
            (b("nuclear_power_plant"), 1, t("nuclear_fusion")),
            (ids.coal_plant, 1, t("refining")),
        ],
        astronomy: (b("university"), tech("astronomy")),
        district: vec![
            (ids.encampment, 1, c("military_training")),
            (ids.campus, 2, c("recorded_history")),
            (ids.entertainment_complex, 2, c("professional_sports")),
            (ids.spaceport, 1, c("space_race")),
            (ids.aqueduct, 1, t("military_engineering")),
            (ids.harbor, 2, t("cartography")),
            (d("neighborhood"), 2, t("sanitation")),
            (d("aerodrome"), 2, t("synthetic_materials")),
        ],
        specialty: [
            (1, c("state_workforce")),
            (3, t("mathematics")),
            (7, c("civil_engineering")),
        ],
        wonder: ids.c_drama_and_poetry,
        classical_wonder: tech("buttress"),
        industrial_wonder: tech("flight"),
        conservation: (d("neighborhood"), civic("conservation")),
        airbase: civic("rapid_deployment"),
        improvement: vec![
            (ids.farm, 6, false, c("feudalism")),
            (ids.farm, 1, true, t("irrigation")),
            (ids.quarry, 1, true, t("masonry")),
            (ids.mine, 1, true, t("wheel")),
            (ids.fishing_boats, 2, true, t("celestial_navigation")),
            (ids.pasture, 1, true, t("horseback_riding")),
            (ids.mine, 3, false, t("apprenticeship")),
            (ids.lumber_mill, 1, false, t("mass_production")),
            (ids.fort, 2, false, t("ballistics")),
            (i("solar_farm"), 2, false, c("environmentalism")),
        ],
        resource: vec![
            (ids.iron, ids.mine, t("iron_working")),
            (ids.niter, ids.mine, t("rifling")),
            (resource("oil"), ids.oil_well, t("plastics")),
            (resource("aluminum"), ids.mine, t("nanotechnology")),
            (resource("uranium"), ids.mine, c("corporate_libertarianism")),
        ],
        steel: (ids.ironclad, ids.coal, ids.mine, tech("steel")),
        unit: vec![
            (u("caravel"), 2, c("exploration")),
            (u("field_cannon"), 2, c("scorched_earth")),
            (ids.galley, 2, t("shipbuilding")),
            (u("archer"), 3, t("machinery")),
            (u("crossbowman"), 2, t("metal_casting")),
            (u("trebuchet"), 2, t("siege_tactics")),
            (u("line_infantry"), 3, t("replaceable_parts")),
            (u("privateer"), 2, t("electricity")),
            (u("biplane"), 2, t("advanced_flight")),
            (u("drone"), 2, t("lasers")),
            (u("tank"), 3, t("composites")),
            (u("great_artist"), 1, c("humanism")),
            (u("great_merchant"), 1, c("mercantilism")),
            (u("great_scientist"), 1, t("education")),
            (u("rock_band"), 1, c("digital_democracy")),
        ],
        kill_with: vec![
            (u("quadrireme"), c("naval_tradition")),
            (u("slinger"), t("archery")),
            (u("spearman"), t("military_tactics")),
            (u("musketman"), t("square_rigging")),
            (u("knight"), t("military_science")),
        ],
        kill_target: (u("fighter"), tech("guidance_systems")),
        corps: ids.c_mobilization,
        armies: tech("combined_arms"),
        land_units: civic("mercenaries"),
        recruitment: civic("the_enlightenment"),
        population: [(10, ids.c_civil_service), (15, civic("urbanization"))],
        empire: ids.c_early_empire,
        natural_wonder: ids.astrology,
        continent: ids.c_foreign_trade,
        writing: ids.writing,
        city_states: ids.c_political_philosophy,
        pantheon: ids.c_mysticism,
        religion: civic("theology"),
        conversion: civic("reformed_church"),
        park: tech("radio"),
        improved_tiles: ids.c_craftsmanship,
        barbarians: ids.bronze_working,
    });
}

#[test]
fn stock_boost_coverage_has_one_row_per_target() {
    use Reward::*;
    let (r, ids) = crate::stock_rules();
    let b = r.boosts.as_ref().unwrap();
    let mut targets = vec![
        Eureka(ids.sailing),
        Eureka(ids.currency),
        Eureka(ids.chemistry),
        Eureka(r.archaeology.unwrap().combustion),
        Inspiration(ids.c_medieval_faires),
        Inspiration(ids.c_military_tradition),
        Inspiration(ids.c_nationalism),
        Inspiration(ids.c_defensive_tactics),
        Inspiration(ids.c_diplomatic_service),
        Inspiration(r.archaeology.unwrap().heritage),
        Eureka(b.astronomy.1),
        Eureka(b.classical_wonder),
        Eureka(b.industrial_wonder),
        Eureka(b.steel.3),
        Eureka(b.kill_target.1),
        Eureka(b.armies),
        Eureka(b.natural_wonder),
        Eureka(b.writing),
        Eureka(b.park),
        Eureka(b.barbarians),
        Inspiration(b.wonder),
        Inspiration(b.conservation.1),
        Inspiration(b.airbase),
        Inspiration(b.corps),
        Inspiration(b.land_units),
        Inspiration(b.recruitment),
        Inspiration(b.empire),
        Inspiration(b.continent),
        Inspiration(b.city_states),
        Inspiration(b.pantheon),
        Inspiration(b.religion),
        Inspiration(b.conversion),
        Inspiration(b.improved_tiles),
    ];
    targets.extend(b.government);
    targets.extend(b.technology.iter().map(|&(_, k)| Inspiration(k)));
    targets.extend(b.civic.iter().map(|&(_, k)| Eureka(k)));
    targets.extend(b.population.iter().map(|&(_, k)| Inspiration(k)));
    targets.extend(b.building.iter().map(|t| t.2));
    targets.extend(b.district.iter().map(|t| t.2));
    targets.extend(b.specialty.iter().map(|t| t.1));
    targets.extend(b.improvement.iter().map(|t| t.3));
    targets.extend(b.resource.iter().map(|t| t.2));
    targets.extend(b.unit.iter().map(|t| t.2));
    targets.extend(b.kill_with.iter().map(|t| t.1));
    assert_eq!(targets.len(), 115);
    // No event for these eleven. The distinct espionage priority flag
    // also covers Lasers and Nuclear Fusion, both normally triggerable.
    for key in [
        "rocketry",
        "nuclear_fission",
        "telecommunications",
        "stealth_technology",
        "seasteads",
        "advanced_ai",
        "advanced_power_cells",
        "cybernetics",
        "smart_materials",
        "predictive_systems",
        "offworld_mission",
    ] {
        targets.push(Eureka(r.techs.iter().find(|t| t.key == key).unwrap().kind));
    }
    for t in &r.techs {
        assert_eq!(
            targets.iter().filter(|&&k| k == Eureka(t.kind)).count(),
            usize::from(t.has_boost),
            "{}",
            t.key
        );
    }
    for c in &r.civics {
        assert_eq!(
            targets
                .iter()
                .filter(|&&k| k == Inspiration(c.kind))
                .count(),
            usize::from(c.has_boost),
            "{}",
            c.key
        );
    }
}
