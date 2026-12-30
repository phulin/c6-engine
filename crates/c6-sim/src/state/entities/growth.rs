use serde::{Deserialize, Serialize};

/// Last turn each city growth warning was sent to the owner. Each has
/// its own ten-turn cooldown. A new city instance starts with none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrowthNotices {
    pub starvation: Option<u32>,
    pub food_focus: Option<u32>,
    pub housing: Option<u32>,
    pub amenities: Option<u32>,
}

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CitizenFocus {
    #[default]
    Balanced = 0,
    Food = 1,
    Production = 2,
    Gold = 3,
    Science = 4,
    Culture = 5,
    Faith = 6,
    /// Independent masks correspond to the city's two SetFocus directives.
    Custom {
        favored: YieldMask,
        disfavored: YieldMask,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct YieldMask {
    pub food: bool,
    pub production: bool,
    pub gold: bool,
    pub science: bool,
    pub culture: bool,
    pub faith: bool,
}

impl CitizenFocus {
    pub fn masks(self) -> (YieldMask, YieldMask) {
        let mut favored = YieldMask::default();
        match self {
            Self::Balanced => (),
            Self::Food => favored.food = true,
            Self::Production => favored.production = true,
            Self::Gold => favored.gold = true,
            Self::Science => favored.science = true,
            Self::Culture => favored.culture = true,
            Self::Faith => favored.faith = true,
            Self::Custom {
                favored,
                disfavored,
            } => return (favored, disfavored),
        }
        (favored, YieldMask::default())
    }
}
