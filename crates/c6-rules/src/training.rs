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
}

impl Training {
    pub fn accepts(self, unit: &UnitDef) -> bool {
        match self {
            Self::Altitude => unit.domain == Domain::Land && unit.class == UnitClass::Religious,
            Self::Alpine => unit.domain == Domain::Land && unit.military_ability_class(),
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
        self.0 |= other.0;
    }
    pub fn ignores_hills(self) -> bool {
        self.has(Training::Altitude) || self.has(Training::Alpine)
    }
    pub fn strength(self, hills: bool) -> i32 {
        i32::from(hills && self.has(Training::Alpine)) * 3
    }
    pub fn xp_bonus(self) -> i32 {
        use Training::*;
        if self.0 == 0 {
            return 0;
        }
        [
            (Timur, 25),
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
