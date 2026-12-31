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
    LadyTrieu,
    Amanitore,
    LadySixSky,
    RoughRider,
    BasilII,
    MenelikII,
    SimonBolivar,
    KublaiChina,
    KublaiMongolia,
    Magnificence,
    BullMoose,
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
    pub const ALL: [Self; 62] = [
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
        Self::LadyTrieu,
        Self::Amanitore,
        Self::LadySixSky,
        Self::RoughRider,
        Self::BasilII,
        Self::MenelikII,
        Self::SimonBolivar,
        Self::KublaiChina,
        Self::KublaiMongolia,
        Self::Magnificence,
        Self::BullMoose,
        Self::Sejong,
        Self::Ramses,
        Self::HaraldVarangian,
    ];
    fn definition(self, r: &Ruleset) -> LeaderDef {
        let (civilization, bias, unlocks): (Civilization, StartBias, &[Unlock]) = match self {
            Self::TeddyRoosevelt | Self::RoughRider => (
                Civilization::America,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::AmericanRoughRider, Some(UnitKind::Cuirassier)),
                    Unlock::Unit(UnitKind::AmericanP51, Some(UnitKind::Fighter)),
                    Unlock::Building(
                        BuildingKind::FilmStudio,
                        Some(BuildingKind::BroadcastCenter),
                    ),
                ],
            ),
            Self::BullMoose => (
                Civilization::America,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::AmericanP51, Some(UnitKind::Fighter)),
                    Unlock::Building(
                        BuildingKind::FilmStudio,
                        Some(BuildingKind::BroadcastCenter),
                    ),
                ],
            ),
            Self::Saladin => (
                Civilization::Arabia,
                StartBias::Desert,
                &[
                    Unlock::Unit(UnitKind::ArabianMamluk, Some(UnitKind::Knight)),
                    Unlock::Building(BuildingKind::Madrasa, Some(BuildingKind::University)),
                ],
            ),
            Self::Pedro => (
                Civilization::Brazil,
                StartBias::Jungle,
                &[
                    Unlock::Unit(UnitKind::BrazilianMinasGeraes, Some(UnitKind::Battleship)),
                    Unlock::District(
                        DistrictKind::StreetCarnival,
                        Some(DistrictKind::EntertainmentComplex),
                    ),
                    Unlock::District(
                        DistrictKind::WaterStreetCarnival,
                        Some(DistrictKind::WaterEntertainmentComplex),
                    ),
                ],
            ),
            Self::QinShiHuang | Self::KublaiChina => (
                Civilization::China,
                StartBias::None,
                &[Unlock::Unit(UnitKind::ChineseCrouchingTiger, None)],
            ),
            Self::Cleopatra | Self::Ramses => (
                Civilization::Egypt,
                StartBias::River,
                &[Unlock::Unit(UnitKind::EgyptianChariotArcher, None)],
            ),
            Self::Victoria => (
                Civilization::England,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::EnglishSeadog, Some(UnitKind::Privateer)),
                    Unlock::Unit(UnitKind::EnglishRedcoat, Some(UnitKind::LineInfantry)),
                    Unlock::District(DistrictKind::RoyalNavyDockyard, Some(DistrictKind::Harbor)),
                ],
            ),
            Self::Catherine | Self::Magnificence => (
                Civilization::France,
                StartBias::River,
                &[Unlock::Unit(
                    UnitKind::FrenchGardeImperiale,
                    Some(UnitKind::LineInfantry),
                )],
            ),
            Self::Frederick => (
                Civilization::Germany,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::GermanUboat, Some(UnitKind::Submarine)),
                    Unlock::District(DistrictKind::Hansa, Some(DistrictKind::IndustrialZone)),
                ],
            ),
            Self::Gorgo => (
                Civilization::Greece,
                StartBias::Hills,
                &[
                    Unlock::Unit(UnitKind::GreekHoplite, Some(UnitKind::Spearman)),
                    Unlock::District(DistrictKind::Acropolis, Some(DistrictKind::TheaterSquare)),
                ],
            ),
            Self::Pericles => (
                Civilization::Greece,
                StartBias::Hills,
                &[
                    Unlock::Unit(UnitKind::GreekHoplite, Some(UnitKind::Spearman)),
                    Unlock::District(DistrictKind::Acropolis, Some(DistrictKind::TheaterSquare)),
                ],
            ),
            Self::Gandhi => (
                Civilization::India,
                StartBias::River,
                &[Unlock::Unit(UnitKind::IndianVaru, None)],
            ),
            Self::Chandragupta => (
                Civilization::India,
                StartBias::River,
                &[Unlock::Unit(UnitKind::IndianVaru, None)],
            ),
            Self::Hojo => (
                Civilization::Japan,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::JapaneseSamurai, Some(UnitKind::ManAtArms)),
                    Unlock::Building(
                        BuildingKind::ElectronicsFactory,
                        Some(BuildingKind::Factory),
                    ),
                ],
            ),
            Self::Mvemba => (
                Civilization::Kongo,
                StartBias::Jungle,
                &[
                    Unlock::Unit(UnitKind::KongoShieldBearer, Some(UnitKind::Swordsman)),
                    Unlock::District(DistrictKind::Mbanza, Some(DistrictKind::Neighborhood)),
                ],
            ),
            Self::HaraldVarangian => (
                Civilization::Norway,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::NorwegianBerserker, Some(UnitKind::ManAtArms)),
                    Unlock::Building(BuildingKind::StaveChurch, Some(BuildingKind::Temple)),
                ],
            ),
            Self::Harald => (
                Civilization::Norway,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::NorwegianBerserker, Some(UnitKind::ManAtArms)),
                    Unlock::Unit(UnitKind::NorwegianLongship, Some(UnitKind::Galley)),
                    Unlock::Building(BuildingKind::StaveChurch, Some(BuildingKind::Temple)),
                ],
            ),
            Self::Trajan => (
                Civilization::Rome,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::RomanLegion, Some(UnitKind::Swordsman)),
                    Unlock::District(DistrictKind::Bath, Some(DistrictKind::Aqueduct)),
                ],
            ),
            Self::Peter => (
                Civilization::Russia,
                StartBias::Tundra,
                &[
                    Unlock::Unit(UnitKind::RussianCossack, Some(UnitKind::Cavalry)),
                    Unlock::District(DistrictKind::Lavra, Some(DistrictKind::HolySite)),
                ],
            ),
            Self::Tomyris => (
                Civilization::Scythia,
                StartBias::Plains,
                &[Unlock::Unit(UnitKind::ScythianHorseArcher, None)],
            ),
            Self::Philip => (
                Civilization::Spain,
                StartBias::Coast,
                &[Unlock::Unit(
                    UnitKind::SpanishConquistador,
                    Some(UnitKind::Musketman),
                )],
            ),
            Self::Gilgamesh => (
                Civilization::Sumeria,
                StartBias::River,
                &[Unlock::Unit(UnitKind::SumerianWarCart, None)],
            ),
            Self::Poundmaker => (
                Civilization::Cree,
                StartBias::None,
                &[Unlock::Unit(
                    UnitKind::CreeOkihtcitaw,
                    Some(UnitKind::Scout),
                )],
            ),
            Self::Wilhelmina => (
                Civilization::Netherlands,
                StartBias::River,
                &[Unlock::Unit(
                    UnitKind::DeZevenProvincien,
                    Some(UnitKind::Frigate),
                )],
            ),
            Self::Tamar => (
                Civilization::Georgia,
                StartBias::Hills,
                &[
                    Unlock::Unit(UnitKind::GeorgianKhevsureti, Some(UnitKind::ManAtArms)),
                    Unlock::Building(BuildingKind::Tsikhe, Some(BuildingKind::RenaissanceWalls)),
                ],
            ),
            Self::Seondeok | Self::Sejong => (
                Civilization::Korea,
                StartBias::Hills,
                &[
                    Unlock::Unit(UnitKind::KoreanHwacha, Some(UnitKind::FieldCannon)),
                    Unlock::District(DistrictKind::Seowon, Some(DistrictKind::Campus)),
                ],
            ),
            Self::Lautaro => (
                Civilization::Mapuche,
                StartBias::Mountains,
                &[Unlock::Unit(UnitKind::MapucheMalonRaider, None)],
            ),
            Self::GenghisKhan | Self::KublaiMongolia => (
                Civilization::Mongolia,
                StartBias::Plains,
                &[
                    Unlock::Unit(UnitKind::MongolianKeshig, None),
                    Unlock::Building(BuildingKind::Ordu, Some(BuildingKind::Stable)),
                ],
            ),
            Self::RobertTheBruce => (
                Civilization::Scotland,
                StartBias::Hills,
                &[Unlock::Unit(
                    UnitKind::ScottishHighlander,
                    Some(UnitKind::Ranger),
                )],
            ),
            Self::Shaka => (
                Civilization::Zulu,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::ZuluImpi, Some(UnitKind::Pikeman)),
                    Unlock::District(DistrictKind::Ikanda, Some(DistrictKind::Encampment)),
                ],
            ),
            Self::Laurier => (
                Civilization::Canada,
                StartBias::Tundra,
                &[Unlock::Unit(UnitKind::CanadaMountie, None)],
            ),
            Self::Matthias => (
                Civilization::Hungary,
                StartBias::River,
                &[
                    Unlock::Unit(UnitKind::HungaryBlackArmy, Some(UnitKind::Courser)),
                    Unlock::Unit(UnitKind::HungaryHuszar, Some(UnitKind::Cavalry)),
                    Unlock::Building(BuildingKind::ThermalBath, Some(BuildingKind::Zoo)),
                ],
            ),
            Self::Pachacuti => (
                Civilization::Inca,
                StartBias::Mountains,
                &[Unlock::Unit(
                    UnitKind::IncaWarakaq,
                    Some(UnitKind::Skirmisher),
                )],
            ),
            Self::MansaMusa => (
                Civilization::Mali,
                StartBias::Desert,
                &[
                    Unlock::Unit(UnitKind::MaliMandekaluCavalry, Some(UnitKind::Knight)),
                    Unlock::District(DistrictKind::Suguba, Some(DistrictKind::CommercialHub)),
                ],
            ),
            Self::Kupe => (
                Civilization::Maori,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::MaoriToa, Some(UnitKind::Swordsman)),
                    Unlock::Building(BuildingKind::Marae, Some(BuildingKind::Amphitheater)),
                ],
            ),
            Self::Suleiman => (
                Civilization::Ottomans,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::OttomanBarbaryCorsair, Some(UnitKind::Privateer)),
                    Unlock::Unit(UnitKind::SuleimanJanissary, Some(UnitKind::Musketman)),
                    Unlock::Building(BuildingKind::GrandBazaar, Some(BuildingKind::Bank)),
                ],
            ),
            Self::Dido => (
                Civilization::Phoenicia,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::PhoeniciaBireme, Some(UnitKind::Galley)),
                    Unlock::District(DistrictKind::Cothon, Some(DistrictKind::Harbor)),
                ],
            ),
            Self::Kristina => (
                Civilization::Sweden,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::SwedenCarolean, Some(UnitKind::PikeAndShot)),
                    Unlock::Building(BuildingKind::QueensBibliotheque, None),
                ],
            ),
            Self::EleanorEngland => (
                Civilization::England,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::EnglishSeadog, Some(UnitKind::Privateer)),
                    Unlock::District(DistrictKind::RoyalNavyDockyard, Some(DistrictKind::Harbor)),
                ],
            ),
            Self::Hammurabi => (
                Civilization::Babylon,
                StartBias::River,
                &[
                    Unlock::Unit(UnitKind::BabylonianSabumKibittum, None),
                    Unlock::Building(BuildingKind::Palgum, Some(BuildingKind::WaterMill)),
                ],
            ),
            Self::Joao => (
                Civilization::Portugal,
                StartBias::Coast,
                &[
                    Unlock::Unit(UnitKind::PortugueseNau, Some(UnitKind::Caravel)),
                    Unlock::Building(
                        BuildingKind::NavigationSchool,
                        Some(BuildingKind::University),
                    ),
                ],
            ),
            Self::Alexander => (
                Civilization::Macedon,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::MacedonianHypaspist, Some(UnitKind::Swordsman)),
                    Unlock::Unit(UnitKind::MacedonianHetairoi, Some(UnitKind::Horseman)),
                    Unlock::Building(BuildingKind::BasilikoiPaides, Some(BuildingKind::Barracks)),
                ],
            ),
            Self::Cyrus => (
                Civilization::Persia,
                StartBias::None,
                &[Unlock::Unit(
                    UnitKind::PersianImmortal,
                    Some(UnitKind::Swordsman),
                )],
            ),
            Self::Jadwiga => (
                Civilization::Poland,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::PolishHussar, Some(UnitKind::Cuirassier)),
                    Unlock::Building(BuildingKind::Sukiennice, Some(BuildingKind::Market)),
                ],
            ),
            Self::Montezuma => (
                Civilization::Aztec,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::AztecEagleWarrior, Some(UnitKind::Warrior)),
                    Unlock::Building(BuildingKind::Tlachtli, Some(BuildingKind::Arena)),
                ],
            ),
            Self::JohnCurtin => (
                Civilization::Australia,
                StartBias::Coast,
                &[Unlock::Unit(UnitKind::Digger, Some(UnitKind::Infantry))],
            ),
            Self::Amanitore => (
                Civilization::Nubia,
                StartBias::Desert,
                &[Unlock::Unit(UnitKind::NubianPitati, Some(UnitKind::Archer))],
            ),
            Self::LadySixSky => (
                Civilization::Maya,
                StartBias::Plains,
                &[Unlock::Unit(UnitKind::MayanHulche, Some(UnitKind::Archer))],
            ),
            Self::LadyTrieu => (
                Civilization::Vietnam,
                StartBias::Jungle,
                &[
                    Unlock::District(DistrictKind::Thanh, Some(DistrictKind::Encampment)),
                    Unlock::Unit(UnitKind::VietnameseVoiChien, Some(UnitKind::Crossbowman)),
                ],
            ),
            Self::Gitarja => (
                Civilization::Indonesia,
                StartBias::Coast,
                &[Unlock::Unit(
                    UnitKind::IndonesianJong,
                    Some(UnitKind::Frigate),
                )],
            ),
            Self::Jayavarman => (
                Civilization::Khmer,
                StartBias::River,
                &[
                    Unlock::Unit(UnitKind::KhmerDomrey, Some(UnitKind::Trebuchet)),
                    Unlock::Building(BuildingKind::Prasat, Some(BuildingKind::Temple)),
                ],
            ),
            Self::Ambiorix => (
                Civilization::Gaul,
                StartBias::None,
                &[
                    Unlock::District(DistrictKind::Oppidum, Some(DistrictKind::IndustrialZone)),
                    Unlock::Unit(UnitKind::GaulGaesatae, Some(UnitKind::Warrior)),
                ],
            ),
            Self::BasilII => (
                Civilization::Byzantium,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::ByzantineDromon, Some(UnitKind::Quadrireme)),
                    Unlock::Unit(UnitKind::ByzantineTagma, Some(UnitKind::Knight)),
                    Unlock::District(
                        DistrictKind::Hippodrome,
                        Some(DistrictKind::EntertainmentComplex),
                    ),
                ],
            ),
            Self::MenelikII => (
                Civilization::Ethiopia,
                StartBias::Hills,
                &[Unlock::Unit(
                    UnitKind::EthiopianOromoCavalry,
                    Some(UnitKind::Courser),
                )],
            ),
            Self::SimonBolivar => (
                Civilization::GranColombia,
                StartBias::None,
                &[
                    Unlock::Unit(UnitKind::ColombianLlanero, Some(UnitKind::Cavalry)),
                    Unlock::Unit(UnitKind::ComandanteGeneral, None),
                ],
            ),
            Self::EleanorFrance => (
                Civilization::France,
                StartBias::River,
                &[Unlock::Unit(
                    UnitKind::FrenchGardeImperiale,
                    Some(UnitKind::LineInfantry),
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
                .then(|| (DistrictKind::Canal, c6_core::TechKind::Masonry)),
            move_capital_project: (self == Leader::Dido)
                .then(|| c6_core::ProjectKind::CothonCapitalMove),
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
                DistrictKind::Observatory,
                Some(DistrictKind::Campus),
            ));
        }
        crate::traits::populate(&mut def);
        def
    }
}

pub(crate) fn populate(r: &mut Ruleset) {
    r.leaders = Leader::ALL
        .into_iter()
        .filter(|&l| match l {
            Leader::BullMoose => r.content.teddy_personas,
            Leader::Sejong | Leader::Ramses | Leader::HaraldVarangian => r.content.leader_pass,
            _ => true,
        })
        .map(|l| l.definition(r))
        .collect();
    for l in &r.leaders {
        for &u in &l.unlocks {
            match u {
                Unlock::Unit(k, Some(base)) => {
                    r.units[k.index()].civilization_replacement = Some((l.civilization, base));
                }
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
        let index = id as usize
            - usize::from(
                (id as usize) > Leader::BullMoose as usize && !self.content.teddy_personas,
            );
        self.leaders.get(index).filter(|d| d.leader == id)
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
