use serde::{Deserialize, Serialize};

/// Recalculate the trend at the current rate. XP2 divides in fixed point
/// before rounding up. A city at its destination can still have a direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LoyaltyTrend {
    #[default]
    Stable,
    Gaining {
        turns: u32,
    },
    Losing {
        turns: u32,
    },
}

impl LoyaltyTrend {
    pub fn losing(self) -> bool {
        matches!(self, Self::Losing { .. })
    }

    pub fn at_rate(balance_q8: i32, rate_q8: i32) -> Self {
        let turns = |distance: i32| (distance as u32 * 256 / rate_q8.unsigned_abs()).div_ceil(256);
        match rate_q8.cmp(&0) {
            std::cmp::Ordering::Equal => Self::Stable,
            std::cmp::Ordering::Greater => Self::Gaining {
                turns: turns(100 * 256 - balance_q8),
            },
            std::cmp::Ordering::Less => Self::Losing {
                turns: turns(balance_q8),
            },
        }
    }
}
