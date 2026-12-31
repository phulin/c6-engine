//! Stock Maps and setup MapSizes agree on player counts. The script
//! selects generation rules independently from the size and seat count.
use super::MatchConfig;
pub use crate::state::climate::MapSize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapScript {
    Pangaea,
    Continents,
    Fractal,
    SplinteredFractal,
    SmallContinents,
    IslandPlates,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapProfile {
    DuelPangaea,
    StandardContinents,
    Stock {
        size: MapSize,
        script: MapScript,
    },
    Custom {
        width: u16,
        height: u16,
        wrap_x: bool,
    },
    /// A stock rules row and script on an explicitly sized grid.
    StockOnGrid {
        size: MapSize,
        script: MapScript,
        width: u16,
        height: u16,
        wrap_x: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapSettings {
    pub width: u16,
    pub height: u16,
    pub major_players: u8,
    pub city_states: u8,
    pub natural_wonders: u8,
    pub plate_value: u8,
    pub continents: u8,
}

impl MapSettings {
    pub const fn stock(size: MapSize) -> Self {
        let (width, height, major_players, city_states, natural_wonders, plate_value, continents) =
            match size {
                MapSize::Duel => (44, 26, 2, 3, 2, 3, 1),
                MapSize::Tiny => (60, 38, 4, 6, 3, 3, 2),
                MapSize::Small => (74, 46, 6, 9, 4, 4, 3),
                MapSize::Standard => (84, 54, 8, 12, 5, 4, 4),
                MapSize::Large => (96, 60, 10, 15, 6, 5, 5),
                MapSize::Huge => (106, 66, 12, 18, 7, 5, 6),
            };
        Self {
            width,
            height,
            major_players,
            city_states,
            natural_wonders,
            plate_value,
            continents,
        }
    }
}
impl MapProfile {
    /// Map::Generator falls back to a 64×32 grid if there is no Maps
    /// row. Horizontal wrapping is independent of the dimensions.
    pub const fn unlisted(wrap_x: bool) -> Self {
        Self::Custom {
            width: 64,
            height: 32,
            wrap_x,
        }
    }

    /// Return the selected rules row even when the grid dimensions changed.
    pub const fn stock_selection(self) -> Option<(MapSize, MapScript)> {
        match self {
            Self::DuelPangaea => Some((MapSize::Duel, MapScript::Pangaea)),
            Self::StandardContinents => Some((MapSize::Standard, MapScript::Continents)),
            Self::Stock { size, script } | Self::StockOnGrid { size, script, .. } => {
                Some((size, script))
            }
            Self::Custom { .. } => None,
        }
    }
    pub const fn dimensions(self) -> (u16, u16, bool) {
        match self {
            Self::Custom {
                width,
                height,
                wrap_x,
            }
            | Self::StockOnGrid {
                width,
                height,
                wrap_x,
                ..
            } => (width, height, wrap_x),
            _ => {
                let Some((size, _)) = self.stock_selection() else {
                    unreachable!()
                };
                let row = MapSettings::stock(size);
                (row.width, row.height, true)
            }
        }
    }
    /// Keep the stock script, climate and wonder count when changing the grid.
    pub const fn with_dimensions(self, width: u16, height: u16, wrap_x: bool) -> Self {
        match self.stock_selection() {
            Some((size, script)) => Self::StockOnGrid {
                size,
                script,
                width,
                height,
                wrap_x,
            },
            None => Self::Custom {
                width,
                height,
                wrap_x,
            },
        }
    }
}
impl MatchConfig<'_> {
    /// Use the official lobby defaults for a map size. Explicit seat counts
    /// in MatchConfig always win, including those on the convenience presets.
    pub fn stock(size: MapSize, script: MapScript) -> Self {
        Self::for_profile(MapProfile::Stock { size, script })
    }
    pub fn for_profile(profile: MapProfile) -> Self {
        let (major_players, city_states) = match profile.stock_selection() {
            Some((size, _)) => {
                let row = MapSettings::stock(size);
                (row.major_players, row.city_states)
            }
            // AssignStartingPlots uses eight players if there is no Maps
            // row and derives the default minor count at three per pair.
            None => (8, 12),
        };
        Self {
            profile,
            roster: super::Roster {
                major_players,
                city_states,
                ..Default::default()
            },
            ..Self::default()
        }
    }
}
