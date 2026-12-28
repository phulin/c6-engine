//! A point contains 6400 units. Public hundredths and XP2 ticks are both
//! exact in this representation, including grants made between activations.
use crate::Player;
use serde::{Deserialize, Serialize};

pub const CENT: i64 = 64;
pub const TICK: i64 = 25;

/// Treasury and Religion use AddClamped on a signed 32-bit Q8 balance.
/// Retain sub-cent carry until the sum actually hits a fixed-point limit.
pub fn balance_after(balance: i64, delta: i64) -> i64 {
    balance
        .saturating_add(delta)
        .clamp(i64::from(i32::MIN) * TICK, i64::from(i32::MAX) * TICK)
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
        i64::from(self.tech_progress[i]) * CENT + i64::from(self.income_fractions.tech[i])
    }
    pub fn civic_progress_precise(&self, i: usize) -> i64 {
        i64::from(self.civic_progress[i]) * CENT + i64::from(self.income_fractions.civic[i])
    }
    pub fn gold_precise(&self) -> i64 {
        self.gold
            .saturating_mul(CENT)
            .saturating_add(i64::from(self.income_fractions.gold))
    }
    pub fn faith_precise(&self) -> i64 {
        self.faith
            .saturating_mul(CENT)
            .saturating_add(i64::from(self.income_fractions.faith))
    }
    pub fn lifetime_culture_precise(&self) -> i64 {
        self.lifetime_culture
            .saturating_mul(CENT)
            .saturating_add(i64::from(self.income_fractions.lifetime_culture))
    }
    pub fn science_overflow_precise(&self) -> i64 {
        i64::from(self.science_overflow)
            .saturating_mul(CENT)
            .saturating_add(i64::from(self.income_fractions.science_overflow))
    }
    pub fn culture_overflow_precise(&self) -> i64 {
        i64::from(self.culture_overflow)
            .saturating_mul(CENT)
            .saturating_add(i64::from(self.income_fractions.culture_overflow))
    }
}
