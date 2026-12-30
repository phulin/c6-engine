//! A point contains 6400 units. Public hundredths and XP2 ticks are both
//! exact in this representation, including grants made between activations.
use crate::state::Player;
use c6_core::Precise;
use serde::{Deserialize, Serialize};

pub use c6_core::fixed::{CENT, TICK};

/// Treasury and Religion use AddClamped on a signed 32-bit Q8 balance.
/// Retain sub-cent carry until the sum actually hits a fixed-point limit.
pub fn balance_after(balance: i64, delta: i64) -> i64 {
    Precise(balance).add_clamped_q8(delta).0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fractions {
    pub tech: Vec<u8>,
    pub civic: Vec<u8>,
    pub gold: u8,
    pub faith: u8,
    pub lifetime_culture: u8,
    pub science_overflow: u8,
    pub culture_overflow: u8,
}

/// The two XP2 treasury samples, in the same 1/6400 units as gold_precise().
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreasuryIncome {
    /// Last tax after losses and maintenance, before clamping or bankruptcy.
    pub net: i64,
    /// Gross yield minus incoming agreements plus outgoing agreements.
    /// Refreshed at tax and when a recurring Gold item registers or unregisters.
    pub excluding_trade: i64,
}

impl Player {
    pub fn tech_progress_precise(&self, i: usize) -> i64 {
        Precise::from_parts(self.tech_progress[i], self.income_fractions.tech[i]).0
    }
    pub fn civic_progress_precise(&self, i: usize) -> i64 {
        Precise::from_parts(self.civic_progress[i], self.income_fractions.civic[i]).0
    }
    pub fn gold_precise(&self) -> i64 {
        Precise::from_parts(self.gold, self.income_fractions.gold).0
    }
    pub fn faith_precise(&self) -> i64 {
        Precise::from_parts(self.faith, self.income_fractions.faith).0
    }
    pub fn lifetime_culture_precise(&self) -> i64 {
        Precise::from_parts(
            self.lifetime_culture,
            self.income_fractions.lifetime_culture,
        )
        .0
    }
    pub fn science_overflow_precise(&self) -> i64 {
        Precise::from_parts(
            self.science_overflow,
            self.income_fractions.science_overflow,
        )
        .0
    }
    pub fn culture_overflow_precise(&self) -> i64 {
        Precise::from_parts(
            self.culture_overflow,
            self.income_fractions.culture_overflow,
        )
        .0
    }
}
