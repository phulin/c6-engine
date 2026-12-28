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
