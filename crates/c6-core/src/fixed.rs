//! Deterministic fixed-point numeric primitives for movement, yields, and roads.

use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign, Sub, SubAssign};

/// Signed economic balance. A point is exactly 100 hundredths or 256 Q8 ticks.
/// Use the common denominator while accumulating mixed credits and remainders.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Precise(pub i64);

pub const CENT: i64 = 64;
pub const TICK: i64 = 25;

impl Precise {
    pub fn from_hundredths(n: i32) -> Self {
        Self(i64::from(n) * CENT)
    }
    pub fn from_parts(n: impl Into<i64>, carry: u8) -> Self {
        Self(
            n.into()
                .saturating_mul(CENT)
                .saturating_add(i64::from(carry)),
        )
    }
    /// Saved balances use a nonnegative carry even for negative credits.
    pub fn parts(self) -> (i64, u8) {
        (self.0.div_euclid(CENT), self.0.rem_euclid(CENT) as u8)
    }
    pub fn parts_i32(self) -> (i32, u8) {
        let (n, fraction) = self.parts();
        (n as i32, fraction)
    }
    pub fn clamped_parts(self, min: i32) -> (i32, u8) {
        Self(
            self.0
                .clamp(i64::from(min) * CENT, i64::from(i32::MAX) * CENT),
        )
        .parts_i32()
    }
    pub fn trunc_q8(self) -> Q8 {
        Q8(self.0 / TICK)
    }
    pub fn trunc_whole(self) -> i64 {
        self.0 / (100 * CENT)
    }
    pub fn add_clamped_q8(self, delta: i64) -> Self {
        Self(
            self.0
                .saturating_add(delta)
                .clamp(i64::from(i32::MIN) * TICK, i64::from(i32::MAX) * TICK),
        )
    }
}

/// Signed economic ticks. Both conversions to and from hundredths truncate
/// toward zero. Keep each conversion at the boundary used by its caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Q8(pub i64);
impl Q8 {
    pub const ONE: i64 = 256;
    pub fn from_hundredths(n: impl Into<i64>) -> Self {
        Self(n.into() * Self::ONE / 100)
    }
    pub fn trunc_hundredths(self) -> i64 {
        self.0 * 100 / Self::ONE
    }
    pub fn precise(self) -> Precise {
        Precise(self.0 * TICK)
    }
    /// AI values have a signed 32-bit intermediate.
    pub const fn ticks_i32(hundredths: i32) -> i32 {
        hundredths * 256 / 100
    }
    /// Round down to a multiple of one point, retaining the Q8 scale.
    pub const fn floor_whole(ticks: i32) -> i32 {
        ticks & !255
    }
}

/// Q8 movement. JSON checkpoints keep the original quarter-point scale,
/// including exact binary fractions for values between quarter-points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MovementPoints(u32);

impl Serialize for MovementPoints {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        if !serializer.is_human_readable() {
            return serializer.serialize_u32(self.0);
        }
        if self.0 % 64 == 0 {
            serializer.serialize_u32(self.quarters())
        } else {
            serializer.serialize_f64(self.0 as f64 / 64.0)
        }
    }
}

impl<'de> Deserialize<'de> for MovementPoints {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        if !de.is_human_readable() {
            return u32::deserialize(de).map(Self);
        }
        let raw = f64::deserialize(de)? * 64.0;
        if raw.fract() != 0.0 || !(0.0..=u32::MAX as f64).contains(&raw) {
            return Err(serde::de::Error::custom("movement outside Q8 range"));
        }
        Ok(Self(raw as u32))
    }
}

impl MovementPoints {
    pub const ZERO: Self = Self(0);
    pub const QUARTER: Self = Self(64);
    pub const HALF: Self = Self(128);
    pub const THREE_QUARTERS: Self = Self(192);
    pub const ONE: Self = Self(256);
    pub const MAX: Self = Self(u32::MAX);

    pub const fn from_q8(raw: u32) -> Self {
        Self(raw)
    }
    pub const fn q8(self) -> u32 {
        self.0
    }
    pub const fn from_quarters(q: u32) -> Self {
        Self(q.saturating_mul(64))
    }
    pub const fn from_whole(whole: u32) -> Self {
        Self(whole.saturating_mul(256))
    }
    pub const fn quarters(self) -> u32 {
        self.0 / 64
    }

    #[inline]
    pub const fn is_zero(self) -> bool {
        self.0 == 0
    }

    #[inline]
    pub const fn add_signed_whole(self, delta: i32) -> Self {
        let q = (self.0 as i64).saturating_add((delta as i64) * 256);
        if q <= 0 {
            Self::ZERO
        } else if q > u32::MAX as i64 {
            Self(u32::MAX)
        } else {
            Self(q as u32)
        }
    }

    #[inline]
    pub const fn spend(self, cost: Self) -> Self {
        Self(self.0.saturating_sub(cost.0))
    }

    /// Civ VI movement admission: a unit can enter an adjacent passable tile if
    /// `remaining >= cost`, OR if it has its full starting allowance (guarantees
    /// at least 1 tile move per turn for any non-zero allowance).
    #[inline]
    pub const fn can_enter(self, cost: Self, max_allowance: Self) -> bool {
        self.0 > 0 && (self.0 >= cost.0 || self.0 == max_allowance.0)
    }
}

impl Add for MovementPoints {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }
}

impl Sub for MovementPoints {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }
}

/// Six core Civilization VI yields in hundredths (`1.00 == 100`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Yields {
    pub food: i32,
    pub production: i32,
    pub gold: i32,
    pub science: i32,
    pub culture: i32,
    pub faith: i32,
}

impl Yields {
    pub const ZERO: Self = Self {
        food: 0,
        production: 0,
        gold: 0,
        science: 0,
        culture: 0,
        faith: 0,
    };

    #[inline]
    pub const fn whole(
        food: i32,
        production: i32,
        gold: i32,
        science: i32,
        culture: i32,
        faith: i32,
    ) -> Self {
        Self {
            food: food * 100,
            production: production * 100,
            gold: gold * 100,
            science: science * 100,
            culture: culture * 100,
            faith: faith * 100,
        }
    }

    #[inline]
    pub const fn total(self) -> i32 {
        self.food
            .saturating_add(self.production)
            .saturating_add(self.gold)
            .saturating_add(self.science)
            .saturating_add(self.culture)
            .saturating_add(self.faith)
    }

    #[inline]
    pub const fn scale_percent(self, percent: i32) -> Self {
        let factor = 100i64 + percent as i64;
        Self {
            food: ((self.food as i64 * factor) / 100) as i32,
            production: ((self.production as i64 * factor) / 100) as i32,
            gold: ((self.gold as i64 * factor) / 100) as i32,
            science: ((self.science as i64 * factor) / 100) as i32,
            culture: ((self.culture as i64 * factor) / 100) as i32,
            faith: ((self.faith as i64 * factor) / 100) as i32,
        }
    }
}

impl Add for Yields {
    type Output = Self;
    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self {
            food: self.food.saturating_add(rhs.food),
            production: self.production.saturating_add(rhs.production),
            gold: self.gold.saturating_add(rhs.gold),
            science: self.science.saturating_add(rhs.science),
            culture: self.culture.saturating_add(rhs.culture),
            faith: self.faith.saturating_add(rhs.faith),
        }
    }
}

impl AddAssign for Yields {
    #[inline]
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

impl Sub for Yields {
    type Output = Self;
    #[inline]
    fn sub(self, rhs: Self) -> Self {
        Self {
            food: self.food.saturating_sub(rhs.food),
            production: self.production.saturating_sub(rhs.production),
            gold: self.gold.saturating_sub(rhs.gold),
            science: self.science.saturating_sub(rhs.science),
            culture: self.culture.saturating_sub(rhs.culture),
            faith: self.faith.saturating_sub(rhs.faith),
        }
    }
}

impl SubAssign for Yields {
    #[inline]
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}

/// Road/Railroad tiers ordered by upgrade priority.
#[repr(u8)]
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum RouteTier {
    #[default]
    None = 0,
    Ancient = 1,
    Classical = 2,
    Industrial = 3,
    Modern = 4,
    Railroad = 5,
}

impl RouteTier {
    /// Edge movement cost when both endpoints have a route.
    /// Ancient roads do not bridge rivers (full river-crossing penalty applies).
    #[inline]
    pub const fn edge_cost(self, other: Self, crosses_river: bool) -> Option<MovementPoints> {
        let tier = if (self as u8) < (other as u8) {
            self
        } else {
            other
        };
        match tier {
            Self::None => None,
            Self::Ancient if crosses_river => None,
            Self::Ancient | Self::Classical => Some(MovementPoints::ONE),
            Self::Industrial => Some(MovementPoints::THREE_QUARTERS),
            Self::Modern => Some(MovementPoints::HALF),
            Self::Railroad => Some(MovementPoints::QUARTER),
        }
    }
}
