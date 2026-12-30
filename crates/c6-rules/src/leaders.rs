//! Stock leaders, shared civilization abilities, and unique replacements.
//! String keys are resolved once when constructing the stock catalog.
use crate::{ModifierDef, Ruleset};
use c6_core::ImprovementKind;
use c6_core::{BuildingKind, DistrictKind, UnitKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Civilization {
    America,
    Arabia,
    Brazil,
    China,
    Egypt,
    England,
    France,
    Germany,
    Greece,
    India,
    Japan,
    Kongo,
    Norway,
    Rome,
    Russia,
    Scythia,
    Spain,
    Sumeria,
    Cree,
    Netherlands,
    Georgia,
    Korea,
    Mapuche,
    Mongolia,
    Scotland,
    Zulu,
    Canada,
    Hungary,
    Inca,
    Mali,
    Maori,
    Ottomans,
    Phoenicia,
    Sweden,
    Khmer,
    Indonesia,
    Australia,
    Aztec,
    Poland,
    Persia,
    Macedon,
    Babylon,
    Portugal,
    Gaul,
    Vietnam,
    Nubia,
    Maya,
    Ethiopia,
    Byzantium,
    GranColombia,
    Barbarian,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Leader {
    TeddyRoosevelt,
    Saladin,
    Pedro,
    QinShiHuang,
    Cleopatra,
    Victoria,
    Catherine,
    Frederick,
    Gorgo,
    Pericles,
    Gandhi,
    Chandragupta,
    Hojo,
    Mvemba,
    Harald,
    Trajan,
    Peter,
    Tomyris,
    Philip,
    Gilgamesh,
    Poundmaker,
    Wilhelmina,
    Tamar,
    Seondeok,
    Lautaro,
    GenghisKhan,
    RobertTheBruce,
    Shaka,
    Laurier,
    Matthias,
    Pachacuti,
    MansaMusa,
    Kupe,
    Suleiman,
    Dido,
    Kristina,
    EleanorEngland,
    EleanorFrance,
    Jayavarman,
    Gitarja,
    JohnCurtin,
    Montezuma,
    Jadwiga,
    Cyrus,
    Alexander,
    Hammurabi,
    Joao,
    Ambiorix,
    BullMoose,
    LadyTrieu,
    Amanitore,
    LadySixSky,
    Sejong,
    Ramses,
    HaraldVarangian,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StartBias {
    None,
    Desert,
    Jungle,
    River,
    Coast,
    Hills,
    Tundra,
    Plains,
    Mountains,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Unlock {
    Unit(UnitKind, Option<UnitKind>),
    Building(BuildingKind, Option<BuildingKind>),
    District(DistrictKind, Option<DistrictKind>),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaderDef {
    pub leader: Leader,
    /// Required feature mask for population-limited land districts.
    pub specialty_features: u16,
    pub forest_planting_unlock: Option<c6_core::CivicKind>,
    pub building_feature_yields: Vec<(crate::Feature, c6_core::Yields)>,
    pub district_tech_unlock: Option<(DistrictKind, c6_core::TechKind)>,
    pub move_capital_project: Option<c6_core::ProjectKind>,
    pub civilization: Civilization,
    pub ignores_water_housing: bool,
    pub adjacent_luxury_amenities: bool,
    pub improvement_housing: Option<(c6_core::ImprovementKind, i32)>,
    pub avoids_floods: bool,
    pub divine_wind: bool,
    /// Dynamic bonuses replacing the stock half-adjacency rows.
    #[serde(default)]
    pub full_district_adjacency: bool,
    pub full_holy_site_adjacency: bool,
    /// Improvement replacing the generic pair-of-districts adjacency rows.
    pub district_pair_improvement: Option<c6_core::ImprovementKind>,
    pub specialty_away_from_centers: bool,
    #[serde(default)]
    pub replaces_rainforest_science: bool,
    /// Replacement civic for corps and army formation in one domain.
    #[serde(default)]
    pub formation_unlocks: Option<(crate::Domain, [c6_core::CivicKind; 2])>,
    pub citizen_names: u8,
    pub bias: StartBias,
    #[serde(default)]
    pub start: crate::starts::Start,
    pub unlocks: Vec<Unlock>,
    pub abilities: Vec<ModifierDef>,
    pub civilization_abilities: Vec<ModifierDef>,
}

impl Leader {
    pub const ALL: [Self; 55] = [
        Self::TeddyRoosevelt,
        Self::Saladin,
        Self::Pedro,
        Self::QinShiHuang,
        Self::Cleopatra,
        Self::Victoria,
        Self::Catherine,
        Self::Frederick,
        Self::Gorgo,
        Self::Pericles,
        Self::Gandhi,
        Self::Chandragupta,
        Self::Hojo,
        Self::Mvemba,
        Self::Harald,
        Self::Trajan,
        Self::Peter,
        Self::Tomyris,
        Self::Philip,
        Self::Gilgamesh,
        Self::Poundmaker,
        Self::Wilhelmina,
        Self::Tamar,
        Self::Seondeok,
        Self::Lautaro,
        Self::GenghisKhan,
        Self::RobertTheBruce,
        Self::Shaka,
        Self::Laurier,
        Self::Matthias,
        Self::Pachacuti,
        Self::MansaMusa,
        Self::Kupe,
        Self::Suleiman,
        Self::Dido,
        Self::Kristina,
        Self::EleanorEngland,
        Self::EleanorFrance,
        Self::Jayavarman,
        Self::Gitarja,
        Self::JohnCurtin,
        Self::Montezuma,
        Self::Jadwiga,
        Self::Cyrus,
        Self::Alexander,
        Self::Hammurabi,
        Self::Joao,
        Self::Ambiorix,
        Self::BullMoose,
        Self::LadyTrieu,
        Self::Amanitore,
        Self::LadySixSky,
        Self::Sejong,
        Self::Ramses,
        Self::HaraldVarangian,
    ];
    fn definition(self, r: &Ruleset) -> LeaderDef {
        let unit = |key: &str| {
            r.units
                .iter()
                .find(|u| u.key == key)
                .unwrap_or_else(|| panic!("missing unit {key}"))
                .kind
        };
        let district = |key: &str| {
            r.districts
                .iter()
                .find(|u| u.key == key)
                .unwrap_or_else(|| panic!("missing district {key}"))
                .kind
        };
        let building = |key: &str| {
            r.buildings
                .iter()
                .find(|u| u.key == key)
                .unwrap_or_else(|| panic!("missing building {key}"))
                .kind
        };
        let (civilization, bias, unlocks): (Civilization, StartBias, &[Unlock]) = match self {
            Self::TeddyRoosevelt => (
                Civilization::America,
                StartBias::None,
                &[
                    Unlock::Unit(unit("american_rough_rider"), Some(unit("cuirassier"))),
                    Unlock::Unit(unit("american_p51"), Some(unit("fighter"))),
                    Unlock::Building(building("film_studio"), Some(building("broadcast_center"))),
                ],
            ),
            Self::BullMoose => (
                Civilization::America,
                StartBias::None,
                &[
                    Unlock::Unit(unit("american_p51"), Some(unit("fighter"))),
                    Unlock::Building(building("film_studio"), Some(building("broadcast_center"))),
                ],
            ),
            Self::Saladin => (
                Civilization::Arabia,
                StartBias::Desert,
                &[
                    Unlock::Unit(unit("arabian_mamluk"), Some(unit("knight"))),
                    Unlock::Building(building("madrasa"), Some(building("university"))),
                ],
            ),
            Self::Pedro => (
                Civilization::Brazil,
                StartBias::Jungle,
                &[
                    Unlock::Unit(unit("brazilian_minas_geraes"), Some(unit("battleship"))),
                    Unlock::District(
                        district("street_carnival"),
                        Some(district("entertainment_complex")),
                    ),
                    Unlock::District(
                        district("water_street_carnival"),
                        Some(district("water_entertainment_complex")),
                    ),
                ],
            ),
            Self::QinShiHuang => (
                Civilization::China,
                StartBias::None,
                &[Unlock::Unit(unit("chinese_crouching_tiger"), None)],
            ),
            Self::Cleopatra | Self::Ramses => (
                Civilization::Egypt,
                StartBias::River,
                &[Unlock::Unit(unit("egyptian_chariot_archer"), None)],
            ),
            Self::Victoria => (
                Civilization::England,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("english_seadog"), Some(unit("privateer"))),
                    Unlock::Unit(unit("english_redcoat"), Some(unit("line_infantry"))),
                    Unlock::District(district("royal_navy_dockyard"), Some(district("harbor"))),
                ],
            ),
            Self::Catherine => (
                Civilization::France,
                StartBias::River,
                &[Unlock::Unit(
                    unit("french_garde_imperiale"),
                    Some(unit("line_infantry")),
                )],
            ),
            Self::Frederick => (
                Civilization::Germany,
                StartBias::None,
                &[
                    Unlock::Unit(unit("german_uboat"), Some(unit("submarine"))),
                    Unlock::District(district("hansa"), Some(district("industrial_zone"))),
                ],
            ),
            Self::Gorgo => (
                Civilization::Greece,
                StartBias::Hills,
                &[
                    Unlock::Unit(unit("greek_hoplite"), Some(unit("spearman"))),
                    Unlock::District(district("acropolis"), Some(district("theater_square"))),
                ],
            ),
            Self::Pericles => (
                Civilization::Greece,
                StartBias::Hills,
                &[
                    Unlock::Unit(unit("greek_hoplite"), Some(unit("spearman"))),
                    Unlock::District(district("acropolis"), Some(district("theater_square"))),
                ],
            ),
            Self::Gandhi => (
                Civilization::India,
                StartBias::River,
                &[Unlock::Unit(unit("indian_varu"), None)],
            ),
            Self::Chandragupta => (
                Civilization::India,
                StartBias::River,
                &[Unlock::Unit(unit("indian_varu"), None)],
            ),
            Self::Hojo => (
                Civilization::Japan,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("japanese_samurai"), Some(unit("man_at_arms"))),
                    Unlock::Building(building("electronics_factory"), Some(building("factory"))),
                ],
            ),
            Self::Mvemba => (
                Civilization::Kongo,
                StartBias::Jungle,
                &[
                    Unlock::Unit(unit("kongo_shield_bearer"), Some(unit("swordsman"))),
                    Unlock::District(district("mbanza"), Some(district("neighborhood"))),
                ],
            ),
            Self::HaraldVarangian => (
                Civilization::Norway,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("norwegian_berserker"), Some(unit("man_at_arms"))),
                    Unlock::Building(building("stave_church"), Some(building("temple"))),
                ],
            ),
            Self::Harald => (
                Civilization::Norway,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("norwegian_berserker"), Some(unit("man_at_arms"))),
                    Unlock::Unit(unit("norwegian_longship"), Some(unit("galley"))),
                    Unlock::Building(building("stave_church"), Some(building("temple"))),
                ],
            ),
            Self::Trajan => (
                Civilization::Rome,
                StartBias::None,
                &[
                    Unlock::Unit(unit("roman_legion"), Some(unit("swordsman"))),
                    Unlock::District(district("bath"), Some(district("aqueduct"))),
                ],
            ),
            Self::Peter => (
                Civilization::Russia,
                StartBias::Tundra,
                &[
                    Unlock::Unit(unit("russian_cossack"), Some(unit("cavalry"))),
                    Unlock::District(district("lavra"), Some(district("holy_site"))),
                ],
            ),
            Self::Tomyris => (
                Civilization::Scythia,
                StartBias::Plains,
                &[Unlock::Unit(unit("scythian_horse_archer"), None)],
            ),
            Self::Philip => (
                Civilization::Spain,
                StartBias::Coast,
                &[Unlock::Unit(
                    unit("spanish_conquistador"),
                    Some(unit("musketman")),
                )],
            ),
            Self::Gilgamesh => (
                Civilization::Sumeria,
                StartBias::River,
                &[Unlock::Unit(unit("sumerian_war_cart"), None)],
            ),
            Self::Poundmaker => (
                Civilization::Cree,
                StartBias::None,
                &[Unlock::Unit(unit("cree_okihtcitaw"), Some(unit("scout")))],
            ),
            Self::Wilhelmina => (
                Civilization::Netherlands,
                StartBias::River,
                &[Unlock::Unit(
                    unit("de_zeven_provincien"),
                    Some(unit("frigate")),
                )],
            ),
            Self::Tamar => (
                Civilization::Georgia,
                StartBias::Hills,
                &[
                    Unlock::Unit(unit("georgian_khevsureti"), Some(unit("man_at_arms"))),
                    Unlock::Building(building("tsikhe"), Some(building("renaissance_walls"))),
                ],
            ),
            Self::Seondeok | Self::Sejong => (
                Civilization::Korea,
                StartBias::Hills,
                &[
                    Unlock::Unit(unit("korean_hwacha"), Some(unit("field_cannon"))),
                    Unlock::District(district("seowon"), Some(district("campus"))),
                ],
            ),
            Self::Lautaro => (
                Civilization::Mapuche,
                StartBias::Mountains,
                &[Unlock::Unit(unit("mapuche_malon_raider"), None)],
            ),
            Self::GenghisKhan => (
                Civilization::Mongolia,
                StartBias::Plains,
                &[
                    Unlock::Unit(unit("mongolian_keshig"), None),
                    Unlock::Building(building("ordu"), Some(building("stable"))),
                ],
            ),
            Self::RobertTheBruce => (
                Civilization::Scotland,
                StartBias::Hills,
                &[Unlock::Unit(
                    unit("scottish_highlander"),
                    Some(unit("ranger")),
                )],
            ),
            Self::Shaka => (
                Civilization::Zulu,
                StartBias::None,
                &[
                    Unlock::Unit(unit("zulu_impi"), Some(unit("pikeman"))),
                    Unlock::District(district("ikanda"), Some(district("encampment"))),
                ],
            ),
            Self::Laurier => (
                Civilization::Canada,
                StartBias::Tundra,
                &[Unlock::Unit(unit("canada_mountie"), None)],
            ),
            Self::Matthias => (
                Civilization::Hungary,
                StartBias::River,
                &[
                    Unlock::Unit(unit("hungary_black_army"), Some(unit("courser"))),
                    Unlock::Unit(unit("hungary_huszar"), Some(unit("cavalry"))),
                    Unlock::Building(building("thermal_bath"), Some(building("zoo"))),
                ],
            ),
            Self::Pachacuti => (
                Civilization::Inca,
                StartBias::Mountains,
                &[Unlock::Unit(unit("inca_warakaq"), Some(unit("skirmisher")))],
            ),
            Self::MansaMusa => (
                Civilization::Mali,
                StartBias::Desert,
                &[
                    Unlock::Unit(unit("mali_mandekalu_cavalry"), Some(unit("knight"))),
                    Unlock::District(district("suguba"), Some(district("commercial_hub"))),
                ],
            ),
            Self::Kupe => (
                Civilization::Maori,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("maori_toa"), Some(unit("swordsman"))),
                    Unlock::Building(building("marae"), Some(building("amphitheater"))),
                ],
            ),
            Self::Suleiman => (
                Civilization::Ottomans,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("ottoman_barbary_corsair"), Some(unit("privateer"))),
                    Unlock::Unit(unit("suleiman_janissary"), Some(unit("musketman"))),
                    Unlock::Building(building("grand_bazaar"), Some(building("bank"))),
                ],
            ),
            Self::Dido => (
                Civilization::Phoenicia,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("phoenicia_bireme"), Some(unit("galley"))),
                    Unlock::District(district("cothon"), Some(district("harbor"))),
                ],
            ),
            Self::Kristina => (
                Civilization::Sweden,
                StartBias::None,
                &[
                    Unlock::Unit(unit("sweden_carolean"), Some(unit("pike_and_shot"))),
                    Unlock::Building(building("queens_bibliotheque"), None),
                ],
            ),
            Self::EleanorEngland => (
                Civilization::England,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("english_seadog"), Some(unit("privateer"))),
                    Unlock::District(district("royal_navy_dockyard"), Some(district("harbor"))),
                ],
            ),
            Self::Hammurabi => (
                Civilization::Babylon,
                StartBias::River,
                &[
                    Unlock::Unit(unit("babylonian_sabum_kibittum"), None),
                    Unlock::Building(building("palgum"), Some(BuildingKind::WaterMill)),
                ],
            ),
            Self::Joao => (
                Civilization::Portugal,
                StartBias::Coast,
                &[
                    Unlock::Unit(unit("portuguese_nau"), Some(UnitKind::Caravel)),
                    Unlock::Building(
                        building("navigation_school"),
                        Some(BuildingKind::University),
                    ),
                ],
            ),
            Self::Alexander => (
                Civilization::Macedon,
                StartBias::None,
                &[
                    Unlock::Unit(unit("macedonian_hypaspist"), Some(unit("swordsman"))),
                    Unlock::Unit(unit("macedonian_hetairoi"), Some(unit("horseman"))),
                    Unlock::Building(building("basilikoi_paides"), Some(building("barracks"))),
                ],
            ),
            Self::Cyrus => (
                Civilization::Persia,
                StartBias::None,
                &[Unlock::Unit(
                    unit("persian_immortal"),
                    Some(unit("swordsman")),
                )],
            ),
            Self::Jadwiga => (
                Civilization::Poland,
                StartBias::None,
                &[
                    Unlock::Unit(unit("polish_hussar"), Some(unit("cuirassier"))),
                    Unlock::Building(building("sukiennice"), Some(building("market"))),
                ],
            ),
            Self::Montezuma => (
                Civilization::Aztec,
                StartBias::None,
                &[
                    Unlock::Unit(unit("aztec_eagle_warrior"), Some(unit("warrior"))),
                    Unlock::Building(building("tlachtli"), Some(building("arena"))),
                ],
            ),
            Self::JohnCurtin => (
                Civilization::Australia,
                StartBias::Coast,
                &[Unlock::Unit(unit("digger"), Some(unit("infantry")))],
            ),
            Self::Amanitore => (
                Civilization::Nubia,
                StartBias::Desert,
                &[Unlock::Unit(unit("nubian_pitati"), Some(UnitKind::Archer))],
            ),
            Self::LadySixSky => (
                Civilization::Maya,
                StartBias::Plains,
                &[Unlock::Unit(unit("mayan_hulche"), Some(UnitKind::Archer))],
            ),
            Self::LadyTrieu => (
                Civilization::Vietnam,
                StartBias::Jungle,
                &[
                    Unlock::District(district("thanh"), Some(DistrictKind::Encampment)),
                    Unlock::Unit(unit("vietnamese_voi_chien"), Some(UnitKind::Crossbowman)),
                ],
            ),
            Self::Gitarja => (
                Civilization::Indonesia,
                StartBias::Coast,
                &[Unlock::Unit(unit("indonesian_jong"), Some(unit("frigate")))],
            ),
            Self::Jayavarman => (
                Civilization::Khmer,
                StartBias::River,
                &[
                    Unlock::Unit(unit("khmer_domrey"), Some(unit("trebuchet"))),
                    Unlock::Building(building("prasat"), Some(building("temple"))),
                ],
            ),
            Self::Ambiorix => (
                Civilization::Gaul,
                StartBias::None,
                &[
                    Unlock::District(district("oppidum"), Some(DistrictKind::IndustrialZone)),
                    Unlock::Unit(unit("gaul_gaesatae"), Some(UnitKind::Warrior)),
                ],
            ),
            Self::EleanorFrance => (
                Civilization::France,
                StartBias::River,
                &[Unlock::Unit(
                    unit("french_garde_imperiale"),
                    Some(unit("line_infantry")),
                )],
            ),
        };
        let civic = |key| {
            r.civics
                .iter()
                .find(|c| c.key == key)
                .expect("formation civic")
                .kind
        };
        let mut def = LeaderDef {
            formation_unlocks: if self == Leader::Shaka {
                Some((
                    crate::Domain::Land,
                    [civic("mercenaries"), civic("nationalism")],
                ))
            } else if civilization == Civilization::Spain {
                Some((crate::Domain::Sea, [civic("mercantilism"); 2]))
            } else {
                None
            },
            leader: self,
            specialty_features: 0,
            forest_planting_unlock: None,
            building_feature_yields: Vec::new(),
            district_tech_unlock: (self == Leader::QinShiHuang)
                .then(|| (district("canal"), c6_core::TechKind::Masonry)),
            move_capital_project: (self == Leader::Dido).then(|| {
                r.projects
                    .iter()
                    .find(|p| p.key == "cothon_capital_move")
                    .unwrap()
                    .kind
            }),
            ignores_water_housing: civilization == Civilization::Maya,
            adjacent_luxury_amenities: civilization == Civilization::Maya,
            improvement_housing: (civilization == Civilization::Maya)
                .then_some((ImprovementKind::Farm, 1)),
            avoids_floods: civilization == Civilization::Egypt,
            divine_wind: self == Self::Hojo,
            full_district_adjacency: civilization == Civilization::Japan,
            full_holy_site_adjacency: self == Leader::Jadwiga,
            district_pair_improvement: (civilization == Civilization::Gaul)
                .then_some(ImprovementKind::Mine),
            specialty_away_from_centers: civilization == Civilization::Gaul,
            replaces_rainforest_science: civilization == Civilization::Brazil,
            citizen_names: if civilization == Civilization::France {
                42
            } else {
                40
            },
            civilization,
            bias,
            start: crate::starts::Start::major(r, civilization),
            unlocks: unlocks.to_vec(),
            abilities: vec![],
            civilization_abilities: vec![],
        };
        if civilization == Civilization::Maya && r.content.maya_gran_colombia {
            def.unlocks.push(Unlock::District(
                district("observatory"),
                Some(DistrictKind::Campus),
            ));
        }
        crate::traits::populate(&mut def, building, unit);
        def
    }
}

pub(crate) fn populate(r: &mut Ruleset) {
    r.leaders = Leader::ALL.into_iter().map(|l| l.definition(r)).collect();
    for l in &r.leaders {
        for &u in &l.unlocks {
            match u {
                Unlock::District(k, Some(base)) => {
                    let generic = &r.districts[base.index()];
                    let (role, travel) = (generic.role, generic.spy_travel_turns);
                    let d = &mut r.districts[k.index()];
                    d.replaces = Some(base);
                    d.role = role;
                    d.spy_travel_turns = travel;
                }
                Unlock::Building(k, Some(base)) => {
                    let prereq = r.buildings[base.index()].prereq_building;
                    r.buildings[k.index()].replaces = Some(base);
                    r.buildings[k.index()].prereq_building = prereq;
                }
                _ => {}
            }
        }
    }
}

impl Ruleset {
    pub fn leader(&self, id: Option<Leader>) -> Option<&LeaderDef> {
        let id = id?;
        self.leaders.get(id as usize).filter(|d| d.leader == id)
    }
}

impl LeaderDef {
    pub fn unit(&self, kind: UnitKind) -> UnitKind {
        self.unlocks
            .iter()
            .find_map(|u| match *u {
                Unlock::Unit(k, Some(b)) if b == kind => Some(k),
                _ => None,
            })
            .unwrap_or(kind)
    }
    pub fn building(&self, kind: BuildingKind) -> BuildingKind {
        self.unlocks
            .iter()
            .find_map(|u| match *u {
                Unlock::Building(k, Some(b)) if b == kind => Some(k),
                _ => None,
            })
            .unwrap_or(kind)
    }
    pub fn district(&self, kind: DistrictKind) -> DistrictKind {
        self.unlocks
            .iter()
            .find_map(|u| match *u {
                Unlock::District(k, Some(b)) if b == kind => Some(k),
                _ => None,
            })
            .unwrap_or(kind)
    }
}
