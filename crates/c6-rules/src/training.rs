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
}

impl Training {
    pub(crate) fn building(key: &str) -> Option<Self> {
        Some(match key {
            "basilikoi_paides" => Self::Basilikoi,
            "lighthouse" => Self::Lighthouse,
            "shipyard" => Self::Shipyard,
            "seaport" => Self::Seaport,
            _ => return None,
        })
    }

    pub fn accepts(self, unit: &UnitDef) -> bool {
        match self {
            Self::Lighthouse | Self::Shipyard | Self::Seaport => matches!(
                unit.class,
                UnitClass::NavalMelee
                    | UnitClass::NavalRanged
                    | UnitClass::NavalRaider
                    | UnitClass::NavalCarrier
            ),
            Self::Basilikoi => {
                unit.flags.basilikoi_cavalry
                    || matches!(
                        unit.class,
                        UnitClass::Melee
                            | UnitClass::Ranged
                            | UnitClass::AntiCavalry
                            | UnitClass::Siege
                    )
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
            _ => unit.military_ability_class(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrainingFlags(u16);

impl TrainingFlags {
    pub fn has(self, t: Training) -> bool {
        self.0 & (1 << t as u8) != 0
    }
    pub fn insert(&mut self, t: Training) {
        self.0 |= 1 << t as u8;
    }
    pub fn merge(&mut self, other: Self) {
        // A direct experience grant belongs to the original unit only.
        self.0 |= other.0 & !(1 << Training::Lysefjord as u8);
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
