//! UnitAbilities are copied independently on upgrade and formation.
//! Identical XP percentages may come from distinct, stackable abilities.
use crate::{AbilityTags as Tags, Domain, UnitDef};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Training {
    Altitude,
    Alpine,
    Timur,
    JohnMonash,
    VijayaWimalaratne,
    SergeyGorshkov,
    LaskarinaBouboulina,
    ClancyFernando,
    SpearOfFionn,
    MysteriousCurrents,
    WaterOfLife,
    Lysefjord,
    Basilikoi,
    Lighthouse,
    Shipyard,
    Seaport,
    Barracks = 16,
    Stable,
    Armory,
    MilitaryAcademy,
    Ordu,
    OrduMovement,
    Hangar,
    Airport,
    GuruGuidance = 25,
    ArchaeologistPassage = 26,
    Dockyard,
    Himerios,
    Toqui,
    ToquiConquered,
    Paez,
    Marino,
    Piar,
    Montilla,
}

impl Training {
    pub(crate) fn building(key: &str) -> Option<Self> {
        Some(match key {
            "basilikoi_paides" => Self::Basilikoi,
            "lighthouse" => Self::Lighthouse,
            "shipyard" => Self::Shipyard,
            "seaport" => Self::Seaport,
            "barracks" => Self::Barracks,
            "stable" => Self::Stable,
            "armory" => Self::Armory,
            "military_academy" => Self::MilitaryAcademy,
            "ordu" => Self::Ordu,
            "hangar" => Self::Hangar,
            "airport" => Self::Airport,
            _ => return None,
        })
    }

    pub fn accepts(self, unit: &UnitDef) -> bool {
        let tags = unit.flags.ability_tags;
        match self {
            Self::Himerios | Self::Dockyard | Self::Lighthouse | Self::Shipyard | Self::Seaport => {
                tags.matches(Tags::ADMIRAL)
            }
            Self::Toqui | Self::ToquiConquered => tags.matches(Tags::MILITARY),
            Self::Barracks => tags.matches(Tags::BARRACKS),
            Self::Stable => tags.matches(Tags::STABLE),
            Self::Basilikoi => {
                Self::Barracks.accepts(unit)
                    || tags.matches(Tags::SIEGE)
                    || unit.flags.basilikoi_cavalry
            }
            Self::Armory | Self::MilitaryAcademy => {
                Self::Barracks.accepts(unit) || Self::Stable.accepts(unit)
            }
            Self::Ordu => Self::Stable.accepts(unit) || unit.flags.ordu_ranged_cavalry,
            Self::OrduMovement => Self::Ordu.accepts(unit) && !tags.matches(Tags::SIEGE),
            Self::Hangar | Self::Airport => tags.matches(Tags::AIRCRAFT),
            Self::GuruGuidance | Self::ArchaeologistPassage => {
                unit.wonder_training.is_some_and(|(_, t)| t == self)
            }
            Self::Altitude => tags.matches(Tags::RELIGIOUS_ALL),
            Self::Alpine => tags.matches(Tags::ALPINE),
            Self::SpearOfFionn => tags.matches(Tags::GENERAL),
            Self::MysteriousCurrents => tags.matches(Tags::ADMIRAL),
            Self::WaterOfLife => unit.domain == Domain::Land && unit.is_combat(),
            Self::Piar | Self::Montilla => unit.is_combat(),
            Self::Paez => tags.matches(
                Tags::LIGHT_CAVALRY
                    .or(Tags::HEAVY_CAVALRY)
                    .or(Tags::RANGED_CAVALRY),
            ),
            Self::Marino => tags.matches(Tags::MELEE.or(Tags::ANTI_CAVALRY)),
            Self::Lysefjord => unit.domain == Domain::Sea,
            Self::Timur | Self::JohnMonash | Self::VijayaWimalaratne => {
                tags.matches(Tags::LAND_TRAINING)
            }
            Self::SergeyGorshkov | Self::LaskarinaBouboulina | Self::ClancyFernando => {
                tags.matches(Tags::ADMIRAL)
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingFlags(u64);

impl TrainingFlags {
    pub fn has(self, t: Training) -> bool {
        self.0 & (1 << t as u8) != 0
    }
    pub fn insert(&mut self, t: Training) {
        self.0 |= 1 << t as u8;
    }
    pub fn train(&mut self, training: Training, unit: &UnitDef) {
        if training.accepts(unit) {
            self.insert(training);
            if training == Training::Ordu && Training::OrduMovement.accepts(unit) {
                self.insert(Training::OrduMovement);
            }
        }
    }
    pub fn merge(&mut self, other: Self) {
        // A direct experience grant belongs to the original unit only.
        self.0 |= other.0 & !(1 << Training::Lysefjord as u8);
    }
    /// Upgrade re-grants permanent abilities through CanHaveAbility on
    /// the successor. A direct grant such as Lysefjord has no ability.
    pub fn upgraded(self, unit: &UnitDef) -> Self {
        use Training::*;
        let mut next = Self::default();
        for ability in [
            Altitude,
            Alpine,
            Timur,
            JohnMonash,
            VijayaWimalaratne,
            SergeyGorshkov,
            LaskarinaBouboulina,
            ClancyFernando,
            SpearOfFionn,
            MysteriousCurrents,
            WaterOfLife,
            Basilikoi,
            Lighthouse,
            Shipyard,
            Seaport,
            Barracks,
            Stable,
            Armory,
            MilitaryAcademy,
            Ordu,
            OrduMovement,
            Hangar,
            Airport,
            GuruGuidance,
            ArchaeologistPassage,
            Dockyard,
            Himerios,
            Toqui,
            ToquiConquered,
            Paez,
            Marino,
            Piar,
            Montilla,
        ] {
            if self.has(ability) && ability.accepts(unit) {
                next.insert(ability);
            }
        }
        next
    }
    pub fn ignores_hills(self) -> bool {
        self.has(Training::Altitude) || self.has(Training::Alpine)
    }
    pub fn strength(self, hills: bool) -> i32 {
        i32::from(hills && self.has(Training::Alpine)) * 3
            + i32::from(self.has(Training::SpearOfFionn)) * 5
            + i32::from(self.has(Training::Paez)) * 4
            + i32::from(self.has(Training::Marino)) * 4
            + i32::from(self.has(Training::Piar)) * 7
    }
    pub fn healing(self) -> i32 {
        i32::from(self.has(Training::WaterOfLife)) * 10
    }
    pub fn movement(self) -> i32 {
        i32::from(self.has(Training::MysteriousCurrents))
            + i32::from(self.has(Training::OrduMovement))
            + i32::from(self.has(Training::Dockyard))
    }
    pub fn xp_bonus(self) -> i32 {
        use Training::*;
        if self.0 == 0 {
            return 0;
        }
        [
            (Toqui, 10),
            (ToquiConquered, 30),
            (Himerios, 25),
            (Timur, 25),
            (Basilikoi, 25),
            (Lighthouse, 25),
            (Shipyard, 25),
            (Seaport, 25),
            (Barracks, 25),
            (Stable, 25),
            (Armory, 25),
            (MilitaryAcademy, 25),
            (Ordu, 25),
            (Hangar, 25),
            (Airport, 50),
            (JohnMonash, 75),
            (VijayaWimalaratne, 100),
            (SergeyGorshkov, 100),
            (LaskarinaBouboulina, 50),
            (ClancyFernando, 200),
        ]
        .into_iter()
        .filter_map(|(t, n)| self.has(t).then_some(n))
        .sum()
    }
}
