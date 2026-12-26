//! Gathering Storm game speed rows and duration overrides.
//! General cost adjustment runs through Q8. Duration tables and integer
//! inverse adjustment instead use the signed integer percentage utilities.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GameSpeed {
    Online,
    Quick,
    #[default]
    Standard,
    Epic,
    Marathon,
}

struct Speed {
    cost: i32,
    /// Maximum, per-turn drop and minimum gold for unlocking policies.
    policy: [i32; 3],
    half: i32,
    slight: i32,
    /// Explicit SCALING_HALF durations for 5, 10, 15, 29, 30 and 60.
    durations: [i32; 6],
    /// Months per turn and number of turns in each calendar segment.
    calendar: &'static [(i32, u32)],
}

fn ratio(value: i32, numerator: i32, denominator: i32) -> i32 {
    (i64::from(value) * i64::from(numerator) / i64::from(denominator))
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

impl GameSpeed {
    pub const ALL: [Self; 5] = [
        Self::Online,
        Self::Quick,
        Self::Standard,
        Self::Epic,
        Self::Marathon,
    ];

    const fn row(self) -> &'static Speed {
        match self {
            Self::Online => &Speed {
                cost: 50,
                policy: [50, 5, 10],
                half: 66,
                slight: 80,
                durations: [5, 8, 10, 19, 20, 40],
                calendar: &[
                    (960, 35),
                    (600, 30),
                    (480, 20),
                    (240, 20),
                    (120, 30),
                    (48, 25),
                    (24, 60),
                    (12, 30),
                ],
            },
            Self::Quick => &Speed {
                cost: 67,
                policy: [75, 10, 15],
                half: 87,
                slight: 90,
                durations: [5, 9, 12, 24, 25, 50],
                calendar: &[
                    (720, 50),
                    (480, 30),
                    (360, 20),
                    (240, 30),
                    (120, 25),
                    (60, 40),
                    (24, 65),
                    (12, 70),
                ],
            },
            Self::Standard => &Speed {
                cost: 100,
                policy: [100, 10, 20],
                half: 100,
                slight: 100,
                durations: [5, 10, 15, 29, 30, 60],
                calendar: &[
                    (480, 75),
                    (300, 60),
                    (240, 25),
                    (120, 50),
                    (60, 60),
                    (24, 50),
                    (12, 120),
                    (6, 60),
                ],
            },
            Self::Epic => &Speed {
                cost: 150,
                policy: [150, 15, 30],
                half: 125,
                slight: 110,
                durations: [10, 15, 20, 39, 40, 80],
                calendar: &[
                    (300, 140),
                    (180, 90),
                    (120, 40),
                    (60, 90),
                    (24, 70),
                    (12, 100),
                    (6, 220),
                ],
            },
            Self::Marathon => &Speed {
                cost: 300,
                policy: [300, 30, 60],
                half: 200,
                slight: 120,
                durations: [15, 25, 30, 59, 60, 120],
                calendar: &[
                    (180, 100),
                    (120, 300),
                    (60, 170),
                    (24, 201),
                    (12, 129),
                    (6, 180),
                    (3, 264),
                    (1, 156),
                ],
            },
        }
    }
    pub const fn cost_multiplier(self) -> i32 {
        self.row().cost
    }
    pub const fn policy_costs(self) -> [i32; 3] {
        self.row().policy
    }
    pub fn turn_limit(self) -> u32 {
        self.calendar().iter().map(|&(_, n)| n).sum()
    }
    /// The final increment continues beyond the standard turn limit.
    pub fn elapsed_months(self, mut turns: u32) -> i32 {
        let mut elapsed = 0_i64;
        let mut increment = 0;
        for &(rate, count) in self.calendar() {
            increment = rate;
            let n = turns.min(count);
            elapsed += i64::from(n) * i64::from(rate);
            turns -= n;
            if turns == 0 {
                break;
            }
        }
        (elapsed + i64::from(increment) * i64::from(turns)).min(i64::from(i32::MAX)) as i32
    }
    pub(crate) const fn calendar(self) -> &'static [(i32, u32)] {
        self.row().calendar
    }
    pub fn adjust(self, value: i32) -> i32 {
        self.adjust_q8(value.wrapping_shl(8)) >> 8
    }
    pub fn adjust_q8(self, value: i32) -> i32 {
        ratio(value, self.cost_multiplier(), 100)
    }
    pub fn inverse(self, value: i32) -> i32 {
        ratio(value, 100, self.cost_multiplier())
    }
    pub fn inverse_q8(self, value: i32) -> i32 {
        ratio(value, 100, self.cost_multiplier())
    }
    pub fn half(self, turns: i32) -> i32 {
        let row = self.row();
        if let Some(i) = [5, 10, 15, 29, 30, 60].iter().position(|&n| n == turns) {
            return row.durations[i];
        }
        self.scaled_turns(turns, row.half)
    }
    pub fn slight(self, turns: i32) -> i32 {
        self.scaled_turns(turns, self.row().slight)
    }
    fn scaled_turns(self, turns: i32, multiplier: i32) -> i32 {
        let scaled = ratio(turns, multiplier, 100);
        if scaled == 0 {
            ratio(turns, self.cost_multiplier(), 100)
        } else {
            scaled
        }
    }
}
