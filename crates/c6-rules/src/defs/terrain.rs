use c6_core::Yields;
use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Terrain {
    #[default]
    Grassland = 0,
    Plains = 1,
    Desert = 2,
    Tundra = 3,
    Snow = 4,
    Coast = 5,
    Ocean = 6,
    Mountain = 7,
}

impl Terrain {
    pub const COUNT: usize = 8;

    #[inline]
    pub const fn is_water(self) -> bool {
        matches!(self, Self::Coast | Self::Ocean)
    }

    #[inline]
    pub const fn is_passable_land(self) -> bool {
        !self.is_water() && !matches!(self, Self::Mountain)
    }

    /// Stock Gathering Storm base terrain yields (in hundredths).
    #[inline]
    pub const fn base_yields(self) -> Yields {
        match self {
            Self::Grassland => Yields::whole(2, 0, 0, 0, 0, 0),
            Self::Plains => Yields::whole(1, 1, 0, 0, 0, 0),
            Self::Desert => Yields::ZERO,
            Self::Tundra => Yields::whole(1, 0, 0, 0, 0, 0),
            Self::Snow => Yields::ZERO,
            Self::Coast => Yields::whole(1, 0, 1, 0, 0, 0),
            Self::Ocean => Yields::whole(1, 0, 0, 0, 0, 0),
            Self::Mountain => Yields::ZERO,
        }
    }
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Feature {
    #[default]
    None = 0,
    Woods = 1,
    Rainforest = 2,
    Marsh = 3,
    Floodplains = 4,
    Ice = 5,
    Oasis = 6,
    Reef = 7,
    VolcanicSoil = 8,
    Lake = 9,
    Volcano = 10,
    GeothermalFissure = 11,
    BurningWoods,
    BurntWoods,
    BurningRainforest,
    BurntRainforest,
}

impl Feature {
    pub const COUNT: usize = Self::BurntRainforest as usize + 1;

    /// Influence and pathfinder danger. Burnt features retain their movement
    /// surcharge after the flames go out.
    pub const fn danger(self) -> u8 {
        match self {
            Self::BurningWoods | Self::BurningRainforest => 80,
            _ => 0,
        }
    }

    pub const fn vegetation(self) -> bool {
        matches!(self, Self::Woods | Self::Rainforest | Self::Marsh)
    }

    pub const fn fire_affected(self) -> bool {
        matches!(
            self,
            Self::BurningWoods | Self::BurntWoods | Self::BurningRainforest | Self::BurntRainforest
        )
    }

    /// Additional movement cost (whole points) for entering a tile with this feature.
    #[inline]
    pub const fn movement_surcharge(self) -> u32 {
        match self {
            f if f.fire_affected() => 1,
            Self::Woods | Self::Rainforest | Self::Marsh => 1,
            _ => 0,
        }
    }

    /// Combat defense modifier for defending on this feature.
    #[inline]
    pub const fn defense_modifier(self) -> i32 {
        match self {
            f if f.fire_affected() => 3,
            Self::Woods | Self::Rainforest | Self::Reef => 3,
            Self::Marsh | Self::Floodplains => -2,
            _ => 0,
        }
    }

    /// Whether this feature blocks line of sight (like hills).
    #[inline]
    pub const fn blocks_sight(self) -> bool {
        self.fire_affected() || matches!(self, Self::Woods | Self::Rainforest)
    }

    #[inline]
    pub const fn yields_on(self, terrain: Terrain) -> Yields {
        match (self, terrain) {
            (Self::Floodplains, Terrain::Grassland | Terrain::Plains) => Yields::ZERO,
            _ => self.yield_delta(),
        }
    }

    #[inline]
    pub const fn yield_delta(self) -> Yields {
        match self {
            Self::Woods => Yields::whole(0, 1, 0, 0, 0, 0),
            Self::Rainforest => Yields::whole(1, 0, 0, 0, 0, 0),
            Self::Marsh => Yields::whole(1, 0, 0, 0, 0, 0),
            Self::Floodplains => Yields::whole(2, 0, 0, 0, 0, 0),
            Self::Oasis => Yields::whole(3, 0, 1, 0, 0, 0),
            Self::Reef => Yields::whole(1, 1, 0, 0, 0, 0),
            // Eruptions roll individual permanent yields.
            Self::VolcanicSoil => Yields::ZERO,
            Self::GeothermalFissure => Yields::whole(0, 0, 0, 1, 0, 0),
            Self::BurningWoods
            | Self::BurntWoods
            | Self::BurningRainforest
            | Self::BurntRainforest
            | Self::None
            | Self::Ice
            | Self::Lake
            | Self::Volcano => Yields::ZERO,
        }
    }
}
