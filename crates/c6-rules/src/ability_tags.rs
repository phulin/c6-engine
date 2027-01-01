//! Stock TypeTags used by military abilities. XP2 CanHaveAbility tests
//! intersection with the ability's tags, independently of the promotion tree.
use crate::UnitClass;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AbilityTags(u32);

impl AbilityTags {
    pub const fn bits(self) -> u32 {
        self.0
    }
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits)
    }

    pub const MELEE: Self = Self(1);
    pub const RANGED: Self = Self(1 << 1);
    pub const ANTI_CAVALRY: Self = Self(1 << 2);
    pub const LIGHT_CAVALRY: Self = Self(1 << 3);
    pub const HEAVY_CAVALRY: Self = Self(1 << 4);
    pub const RANGED_CAVALRY: Self = Self(1 << 5);
    pub const SIEGE: Self = Self(1 << 6);
    pub const RECON: Self = Self(1 << 7);
    pub const NAVAL_MELEE: Self = Self(1 << 8);
    pub const NAVAL_RANGED: Self = Self(1 << 9);
    pub const NAVAL_RAIDER: Self = Self(1 << 10);
    pub const NAVAL_CARRIER: Self = Self(1 << 11);
    pub const AIRCRAFT: Self = Self(1 << 12);
    pub const MONK: Self = Self(1 << 13);
    pub const ROBOT: Self = Self(1 << 14);
    pub const SUPPORT: Self = Self(1 << 15);
    pub const HEAVY_CHARIOT: Self = Self(1 << 16);
    pub const LIGHT_CHARIOT: Self = Self(1 << 17);

    pub const LAND_CIVILIAN: Self = Self(1 << 18);
    pub const RELIGIOUS_ALL: Self = Self(1 << 19);
    pub const RELIGIOUS: Self = Self(1 << 20);

    pub const fn or(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub const fn matches(self, grant: Self) -> bool {
        self.0 & grant.0 != 0
    }

    pub const MOUNTED: Self = Self::LIGHT_CAVALRY.or(Self::HEAVY_CAVALRY);
    pub const BARRACKS: Self = Self::MELEE.or(Self::RANGED).or(Self::ANTI_CAVALRY);
    pub const STABLE: Self = Self::MOUNTED.or(Self::SIEGE);
    pub const LAND_TRAINING: Self = Self::BARRACKS.or(Self::STABLE).or(Self::RECON);
    pub const ALPINE: Self = Self::LAND_TRAINING.or(Self::RANGED_CAVALRY);
    pub const LAND: Self = Self::ALPINE.or(Self::HEAVY_CHARIOT).or(Self::LIGHT_CHARIOT);
    pub const GENERAL: Self = Self::LAND.or(Self::MONK);
    pub const FIGHTING_SHIPS: Self = Self::NAVAL_MELEE
        .or(Self::NAVAL_RANGED)
        .or(Self::NAVAL_RAIDER);
    pub const ADMIRAL: Self = Self::FIGHTING_SHIPS.or(Self::NAVAL_CARRIER);
    pub const BYZANTINE_COMBAT: Self = Self::GENERAL.or(Self::FIGHTING_SHIPS).or(Self::ROBOT);
    pub const MILITARY: Self = Self::LAND.or(Self::FIGHTING_SHIPS).or(Self::AIRCRAFT);

    pub(crate) fn stock(key: &str, class: UnitClass) -> Self {
        use UnitClass::*;
        match key {
            "warrior_monk" => Self::MONK,
            "great_engineer" | "great_admiral" | "great_prophet" | "spy" => Self::default(),
            "inquisitor" => Self::LAND_CIVILIAN.or(Self::RELIGIOUS_ALL),
            "norwegian_longship" => Self::NAVAL_MELEE.or(Self::NAVAL_RAIDER),
            "persian_immortal" => Self::MELEE.or(Self::RANGED),
            "giant_death_robot" => Self::ROBOT,
            "ranger" | "inca_warakaq" => Self::RECON.or(Self::RANGED),
            "barbarian_horse_archer" | "scythian_horse_archer" | "mongolian_keshig" => {
                Self::RANGED_CAVALRY
            }
            "egyptian_chariot_archer" => Self::LIGHT_CHARIOT.or(Self::RANGED_CAVALRY),
            "sumerian_war_cart" => Self::HEAVY_CHARIOT,
            "heavy_chariot" | "tank" | "modern_armor" => {
                Self::HEAVY_CHARIOT.or(Self::HEAVY_CAVALRY)
            }
            _ => match class {
                Melee => Self::MELEE,
                Ranged => Self::RANGED,
                AntiCavalry => Self::ANTI_CAVALRY,
                LightCavalry => Self::LIGHT_CAVALRY,
                HeavyCavalry => Self::HEAVY_CAVALRY,
                Siege => Self::SIEGE,
                Recon => Self::RECON,
                NavalMelee => Self::NAVAL_MELEE,
                NavalRanged => Self::NAVAL_RANGED,
                NavalRaider => Self::NAVAL_RAIDER.or(Self::NAVAL_RANGED),
                NavalCarrier => Self::NAVAL_CARRIER,
                AirFighter | AirBomber => Self::AIRCRAFT,
                Support => Self::SUPPORT,
                Civilian => Self::LAND_CIVILIAN,
                Religious => Self::LAND_CIVILIAN
                    .or(Self::RELIGIOUS_ALL)
                    .or(Self::RELIGIOUS),
                _ => Self::default(),
            },
        }
    }
}
