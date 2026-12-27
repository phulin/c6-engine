//! UnitAbilities are copied independently on upgrade and formation.
//! Identical XP percentages may come from distinct, stackable abilities.
use crate::{Domain, UnitClass, UnitDef};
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
        match self {
            Self::Dockyard | Self::Lighthouse | Self::Shipyard | Self::Seaport => matches!(
                unit.class,
                UnitClass::NavalMelee
                    | UnitClass::NavalRanged
                    | UnitClass::NavalRaider
                    | UnitClass::NavalCarrier
            ),
            Self::Barracks => {
                // CLASS_RANGED also occurs on a recon unit. Mobile
                // ranged alone does not satisfy this ability's tag.
                (matches!(
                    unit.class,
                    UnitClass::Melee | UnitClass::Ranged | UnitClass::AntiCavalry
                ) || unit
                    .recruit_tags
                    .contains(crate::barbarians::RecruitTag::Ranged))
                    && !unit.flags.ranged_cavalry
                    && !matches!(
                        unit.promotion_class,
                        UnitClass::Monk | UnitClass::GiantDeathRobot
                    )
            }
            Self::Stable => {
                unit.class == UnitClass::Siege
                    || (matches!(
                        unit.class,
                        UnitClass::HeavyCavalry | UnitClass::LightCavalry
                    ) && !unit.flags.chariot_only)
            }
            Self::Basilikoi => {
                Self::Barracks.accepts(unit)
                    || unit.class == UnitClass::Siege
                    || unit.flags.basilikoi_cavalry
            }
            Self::Armory | Self::MilitaryAcademy => {
                Self::Barracks.accepts(unit) || Self::Stable.accepts(unit)
            }
            Self::Ordu => Self::Stable.accepts(unit) || unit.flags.ordu_ranged_cavalry,
            Self::OrduMovement => Self::Ordu.accepts(unit) && unit.class != UnitClass::Siege,
            Self::Hangar | Self::Airport => {
                matches!(unit.class, UnitClass::AirFighter | UnitClass::AirBomber)
            }
            Self::GuruGuidance | Self::ArchaeologistPassage => {
                unit.wonder_training.is_some_and(|(_, t)| t == self)
            }
            Self::Altitude => unit.domain == Domain::Land && unit.class == UnitClass::Religious,
            Self::Alpine => unit.domain == Domain::Land && unit.military_ability_class(),
            Self::SpearOfFionn => {
                unit.domain == Domain::Land
                    && (unit.military_ability_class() || unit.class == UnitClass::Monk)
            }
            Self::MysteriousCurrents => unit.domain == Domain::Sea && unit.military_ability_class(),
            Self::WaterOfLife => unit.melee > 0 || unit.ranged > 0 || unit.bombard > 0,
            Self::Lysefjord => unit.domain == Domain::Sea,
            Self::Timur | Self::JohnMonash | Self::VijayaWimalaratne => {
                unit.domain == Domain::Land && unit.military_ability_class()
            }
            Self::SergeyGorshkov | Self::LaskarinaBouboulina | Self::ClancyFernando => {
                unit.domain == Domain::Sea && unit.military_ability_class()
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingFlags(u32);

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
