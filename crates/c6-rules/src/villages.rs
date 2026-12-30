//! Ancient starts, base game plus the XP2 overrides.
//! Category and subtype order are significant for seeded weighted draws.
use crate::UnitClass;
use c6_core::{CivicKind, ResourceKind, UnitKind};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Category {
    Culture,
    Gold,
    Faith,
    Military,
    Science,
    Survivors,
    Diplomacy,
    Meteor,
}

impl Category {
    pub const TRIBAL: [Self; 7] = [
        Self::Culture,
        Self::Gold,
        Self::Faith,
        Self::Military,
        Self::Science,
        Self::Survivors,
        Self::Diplomacy,
    ];

    pub const COUNT: usize = Self::Meteor as usize + 1;
    /// The initial multiplier counts every installed definition before
    /// filtering by improvement type. Halve in Q8, rounding once at
    /// the end. At ten previous awards the floor of one is permanent.
    pub fn weight(self, previous: u32, content: crate::Content) -> u32 {
        let initial = (Self::TRIBAL.len() as u32 + u32::from(content.maya_gran_colombia)) * 100;
        ((((initial << 8) >> previous.min(10)) + 128) >> 8).max(1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reward {
    Relic,
    Inspirations(u8),
    Gold(u16),
    Faith(u16),
    BestUnit(UnitClass),
    Experience(u16),
    Heal { amount: i16, divisor: i16 },
    Strategic(u16),
    Technology,
    Eurekas(u8),
    Population { inspiration: CivicKind },
    Unit(UnitKind),
    Trader(UnitKind),
    GovernorTitle,
    Envoy,
    Favor(i32),
}

impl Reward {
    /// GoodyHutSubTypes.RequiresUnit. XP2 adds resources to Military
    /// without requiring a unit, so the category survives annexation.
    pub fn requires_unit(self) -> bool {
        matches!(
            self,
            Self::BestUnit(_)
                | Self::Experience(_)
                | Self::Heal { .. }
                | Self::Population { .. }
                | Self::Unit(_)
                | Self::Trader(_)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub weight: u32,
    pub turn: u32,
    pub needs_city: bool,
    pub reward: Reward,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Villages {
    pub choices: [Vec<Choice>; Category::TRIBAL.len()],
    pub strategics: [ResourceKind; 7],
    pub recon_experience: u16,
}

impl Villages {
    pub(crate) fn stock() -> Self {
        use Reward::*;
        let choice = |weight, turn, needs_city, reward| Choice {
            weight,
            turn,
            needs_city,
            reward,
        };
        // Zero-weight upgrade and settler rows never participate.
        Self {
            choices: [
                vec![
                    choice(15, 0, true, Relic),
                    choice(30, 30, false, Inspirations(2)),
                    choice(55, 0, false, Inspirations(1)),
                ],
                vec![
                    choice(15, 40, true, Gold(120)),
                    choice(30, 20, true, Gold(75)),
                    choice(55, 0, true, Gold(40)),
                ],
                vec![
                    choice(15, 60, true, Faith(100)),
                    choice(30, 40, true, Faith(60)),
                    choice(55, 20, true, Faith(20)),
                ],
                vec![
                    choice(35, 0, true, BestUnit(UnitClass::Recon)),
                    choice(20, 0, false, Experience(20)),
                    choice(
                        25,
                        0,
                        false,
                        Heal {
                            amount: 100,
                            divisor: 4,
                        },
                    ),
                    choice(20, 0, false, Strategic(20)),
                ],
                vec![
                    choice(15, 50, true, Technology),
                    choice(30, 30, false, Eurekas(2)),
                    choice(55, 0, false, Eurekas(1)),
                ],
                vec![
                    choice(
                        40,
                        0,
                        true,
                        Population {
                            inspiration: CivicKind::EarlyEmpire,
                        },
                    ),
                    choice(35, 0, true, Unit(UnitKind::Builder)),
                    choice(25, 15, true, Trader(UnitKind::Trader)),
                ],
                vec![
                    choice(15, 30, false, GovernorTitle),
                    choice(40, 0, false, Envoy),
                    choice(45, 30, false, Favor(20)),
                ],
            ],
            strategics: [
                ResourceKind::Aluminum,
                ResourceKind::Coal,
                ResourceKind::Horses,
                ResourceKind::Iron,
                ResourceKind::Niter,
                ResourceKind::Oil,
                ResourceKind::Uranium,
            ],
            recon_experience: 5,
        }
    }
}
