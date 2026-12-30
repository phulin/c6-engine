//! Gathering Storm trigger parameters. Resolve catalog keys once, keeping
//! dispatch typed and independent of the order of entity IDs.
use crate::Ruleset;
use c6_core::{
    BuildingKind, CivicKind, DistrictKind, ImprovementKind, ResourceKind, TechKind, UnitKind,
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reward {
    Eureka(TechKind),
    Inspiration(CivicKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistrictTrigger {
    Copies(DistrictKind, u8),
    SpecialtyTypes(u8),
    Appeal(DistrictKind, i32),
    ForeignAirbase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImprovementTrigger {
    ImprovedTiles(u8),
    Copies(ImprovementKind, u8, bool),
    Resource(ResourceKind, ImprovementKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitTrigger {
    Copies(UnitKind, u8),
    Land(u8),
    Corps(u8),
    Armies(u8),
    UnitAndImprovement(UnitKind, ResourceKind, ImprovementKind),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum KillTrigger {
    With(UnitKind),
    Against(UnitKind),
    Barbarians(u16),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Boosts {
    pub technology: Vec<(TechKind, CivicKind)>,
    pub civic: Vec<(CivicKind, TechKind)>,
    pub government: [Reward; 3],
    pub inspiration_override: (CivicKind, i32),
    pub building: Vec<(BuildingKind, u8, Reward)>,
    pub astronomy: (BuildingKind, TechKind),
    pub district: Vec<(DistrictTrigger, Reward)>,
    pub wonder: CivicKind,
    pub classical_wonder: TechKind,
    pub industrial_wonder: TechKind,
    pub improvement: Vec<(ImprovementTrigger, Reward)>,
    pub unit: Vec<(UnitTrigger, Reward)>,
    pub kill: Vec<(KillTrigger, Reward)>,
    pub recruitment: CivicKind,
    pub population: [(u16, CivicKind); 2],
    pub empire: CivicKind,
    pub natural_wonder: TechKind,
    pub continent: CivicKind,
    pub writing: TechKind,
    pub city_states: CivicKind,
    pub receive_war: CivicKind,
    pub casus_belli: CivicKind,
    pub pantheon: CivicKind,
    pub religion: CivicKind,
    pub conversion: CivicKind,
    pub park: TechKind,
}

pub(crate) fn install(r: &mut Ruleset) {
    use DistrictTrigger as D;
    use ImprovementTrigger as I;
    use KillTrigger as K;
    use Reward::*;
    use UnitTrigger as U;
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
            (tech("construction"), CivicKind::GamesAndRecreation),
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
            (BuildingKind::WaterMill, 1, t("construction")),
            (BuildingKind::AncientWalls, 1, t("engineering")),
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
            (BuildingKind::CoalPowerPlant, 1, t("refining")),
        ],
        astronomy: (b("university"), tech("astronomy")),
        // XP2 rebuilds Boosts in file order (Expansion1_Civics,
        // Expansion1_Technologies, then the Expansion2 additions).
        // Subscribers to the same signal run in this order.
        district: vec![
            (D::SpecialtyTypes(1), c("state_workforce")),
            (
                D::Copies(DistrictKind::Encampment, 1),
                c("military_training"),
            ),
            (D::Copies(DistrictKind::Campus, 2), c("recorded_history")),
            (D::SpecialtyTypes(7), c("civil_engineering")),
            (D::Appeal(d("neighborhood"), 4), c("conservation")),
            (
                D::Copies(DistrictKind::EntertainmentComplex, 2),
                c("professional_sports"),
            ),
            (D::ForeignAirbase, c("rapid_deployment")),
            (D::Copies(DistrictKind::Spaceport, 1), c("space_race")),
            (D::SpecialtyTypes(3), t("mathematics")),
            (
                D::Copies(DistrictKind::Aqueduct, 1),
                t("military_engineering"),
            ),
            (D::Copies(DistrictKind::Harbor, 2), t("cartography")),
            (D::Copies(d("neighborhood"), 2), t("sanitation")),
            (D::Copies(d("aerodrome"), 2), t("synthetic_materials")),
        ],
        wonder: CivicKind::DramaAndPoetry,
        classical_wonder: tech("buttress"),
        industrial_wonder: tech("flight"),
        improvement: vec![
            (I::ImprovedTiles(3), Inspiration(CivicKind::Craftsmanship)),
            (I::Copies(ImprovementKind::Farm, 6, false), c("feudalism")),
            (I::Copies(ImprovementKind::Farm, 1, true), t("irrigation")),
            (I::Copies(ImprovementKind::Quarry, 1, true), t("masonry")),
            (I::Copies(ImprovementKind::Mine, 1, true), t("wheel")),
            (
                I::Copies(ImprovementKind::FishingBoats, 2, true),
                t("celestial_navigation"),
            ),
            (
                I::Copies(ImprovementKind::Pasture, 1, true),
                t("horseback_riding"),
            ),
            (
                I::Resource(ResourceKind::Iron, ImprovementKind::Mine),
                t("iron_working"),
            ),
            (
                I::Copies(ImprovementKind::Mine, 3, false),
                t("apprenticeship"),
            ),
            (
                I::Copies(ImprovementKind::LumberMill, 1, false),
                t("mass_production"),
            ),
            (I::Copies(ImprovementKind::Fort, 2, false), t("ballistics")),
            (
                I::Resource(ResourceKind::Niter, ImprovementKind::Mine),
                t("rifling"),
            ),
            (
                I::Resource(resource("oil"), ImprovementKind::OilWell),
                t("plastics"),
            ),
            (
                I::Resource(resource("aluminum"), ImprovementKind::Mine),
                t("nanotechnology"),
            ),
            (I::Copies(i("solar_farm"), 2, false), c("environmentalism")),
            (
                I::Resource(resource("uranium"), ImprovementKind::Mine),
                c("corporate_libertarianism"),
            ),
        ],
        unit: vec![
            (U::Land(8), c("mercenaries")),
            (U::Copies(u("caravel"), 2), c("exploration")),
            (U::Copies(u("great_artist"), 1), c("humanism")),
            (U::Copies(u("great_merchant"), 1), c("mercantilism")),
            (U::Copies(u("field_cannon"), 2), c("scorched_earth")),
            (U::Corps(3), Inspiration(CivicKind::Mobilization)),
            (U::Copies(UnitKind::Galley, 2), t("shipbuilding")),
            (U::Copies(u("archer"), 3), t("machinery")),
            (U::Copies(u("great_scientist"), 1), t("education")),
            (U::Copies(u("crossbowman"), 2), t("metal_casting")),
            (U::Copies(u("trebuchet"), 2), t("siege_tactics")),
            (U::Copies(u("line_infantry"), 3), t("replaceable_parts")),
            (
                U::UnitAndImprovement(
                    UnitKind::Ironclad,
                    ResourceKind::Coal,
                    ImprovementKind::Mine,
                ),
                t("steel"),
            ),
            (U::Copies(u("privateer"), 2), t("electricity")),
            (U::Copies(u("biplane"), 2), t("advanced_flight")),
            (U::Armies(3), t("combined_arms")),
            (U::Copies(u("drone"), 2), t("lasers")),
            (U::Copies(u("tank"), 3), t("composites")),
            (U::Copies(u("rock_band"), 1), c("digital_democracy")),
        ],
        kill: vec![
            (K::With(u("quadrireme")), c("naval_tradition")),
            (K::With(u("slinger")), t("archery")),
            (K::Barbarians(3), Eureka(TechKind::BronzeWorking)),
            (K::With(u("spearman")), t("military_tactics")),
            (K::With(u("musketman")), t("square_rigging")),
            (K::With(u("knight")), t("military_science")),
            (K::Against(u("fighter")), t("guidance_systems")),
        ],
        recruitment: civic("the_enlightenment"),
        population: [(10, CivicKind::CivilService), (15, civic("urbanization"))],
        empire: CivicKind::EarlyEmpire,
        natural_wonder: TechKind::Astrology,
        continent: CivicKind::ForeignTrade,
        writing: TechKind::Writing,
        city_states: CivicKind::PoliticalPhilosophy,
        receive_war: CivicKind::DefensiveTactics,
        casus_belli: CivicKind::Nationalism,
        pantheon: CivicKind::Mysticism,
        religion: civic("theology"),
        conversion: civic("reformed_church"),
        park: tech("radio"),
    });
}

impl Boosts {
    pub fn resource_rewards(&self) -> impl Iterator<Item = (ResourceKind, Reward)> + '_ {
        self.improvement
            .iter()
            .filter_map(|&(trigger, reward)| match trigger {
                ImprovementTrigger::Resource(resource, _) => Some((resource, reward)),
                _ => None,
            })
    }
}

#[test]
fn stock_boost_coverage_has_one_row_per_target() {
    use Reward::*;
    let r = crate::stock_rules();
    let b = r.boosts.as_ref().unwrap();
    let mut targets = vec![
        Eureka(TechKind::Sailing),
        Eureka(TechKind::Currency),
        Eureka(TechKind::Chemistry),
        Eureka(r.archaeology.unwrap().combustion),
        Inspiration(CivicKind::MedievalFaires),
        Inspiration(CivicKind::MilitaryTradition),
        Inspiration(b.casus_belli),
        Inspiration(b.receive_war),
        Inspiration(CivicKind::DiplomaticService),
        Inspiration(r.archaeology.unwrap().heritage),
        Eureka(b.astronomy.1),
        Eureka(b.classical_wonder),
        Eureka(b.industrial_wonder),
        Eureka(b.natural_wonder),
        Eureka(b.writing),
        Eureka(b.park),
        Inspiration(b.wonder),
        Inspiration(b.recruitment),
        Inspiration(b.empire),
        Inspiration(b.continent),
        Inspiration(b.city_states),
        Inspiration(b.pantheon),
        Inspiration(b.religion),
        Inspiration(b.conversion),
    ];
    targets.extend(b.government);
    targets.extend(b.technology.iter().map(|&(_, k)| Inspiration(k)));
    targets.extend(b.civic.iter().map(|&(_, k)| Eureka(k)));
    targets.extend(b.population.iter().map(|&(_, k)| Inspiration(k)));
    targets.extend(b.building.iter().map(|t| t.2));
    targets.extend(b.district.iter().map(|t| t.1));
    targets.extend(b.improvement.iter().map(|t| t.1));
    targets.extend(b.unit.iter().map(|t| t.1));
    targets.extend(b.kill.iter().map(|t| t.1));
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
