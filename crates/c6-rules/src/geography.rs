//! Named terrain collections for the stock Duel. Numbers are zero-based
//! positions in the XP2 collections, independent of localized names.
use crate::Civilization;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TerritoryClass {
    Desert,
    Mountain,
    Lake,
    Sea,
    Ocean,
}

impl TerritoryClass {
    /// Maps_XP2 minimum territory plot counts on Duel.
    pub const fn minimum(self) -> usize {
        match self {
            Self::Lake => 1,
            Self::Ocean => 6,
            Self::Desert | Self::Mountain | Self::Sea => 3,
        }
    }

    pub const fn name_count(self) -> u16 {
        match self {
            Self::Desert => 55,
            Self::Mountain => 227,
            Self::Lake => 294,
            Self::Sea => 199,
            Self::Ocean => 9,
        }
    }

    /// Named*Civilizations collection order for the two Duel civilizations.
    pub const fn preferred(self, civ: Civilization) -> &'static [u16] {
        use Civilization::{China, Rome};
        match (self, civ) {
            (Self::Desert, Rome) => &[0],
            (Self::Desert, China) => &[13, 44],
            (Self::Mountain, Rome) => &[7, 12, 39, 50, 51, 159],
            (Self::Mountain, China) => &[68, 71, 72, 88, 94, 100, 127, 138, 180],
            (Self::Lake, Rome) => &[26, 70, 73, 74, 104, 115, 174, 183],
            (Self::Lake, China) => &[13, 22, 38, 40, 109, 163, 230, 231, 263],
            (Self::Sea, Rome) => &[1, 103, 119, 122, 178],
            (Self::Sea, China) => &[34, 50, 93, 158, 186],
            _ => &[],
        }
    }
}

impl Civilization {
    pub const fn has_territory_names(self) -> bool {
        matches!(self, Self::Rome | Self::China)
    }
}
