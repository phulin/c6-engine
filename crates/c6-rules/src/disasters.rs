//! XP2 RealismSettings and per-site RandomEvent_Frequencies, in tenths of
//! an occurrence per game. The collection order also determines draw order.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Intensity {
    Minimal,
    Light,
    #[default]
    Moderate,
    Heavy,
    Hyperreal,
}

impl Intensity {
    pub fn active_percent(self) -> u32 {
        [45, 60, 70, 80, 95][self as usize]
    }
    pub fn extra_range(self) -> bool {
        matches!(self, Self::Heavy | Self::Hyperreal)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Source {
    River,
    Kilimanjaro,
    Vesuvius,
    Volcano,
    Blizzard,
    Dust,
    Tornado,
    Hurricane,
    Drought,
    SeaLevel,
    NuclearAccident,
    Eyjafjallajokull,
    MeteorShower,
    RainforestFire,
    ForestFire,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Severity {
    Minor,
    Major,
    Extreme,
    Phase(u8),
}
impl Severity {
    pub const fn index(self) -> usize {
        match self {
            Self::Minor => 0,
            Self::Major => 1,
            Self::Extreme => 2,
            Self::Phase(n) => n as usize,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Event {
    pub source: Source,
    pub severity: Severity,
    pub frequency: [u32; 5],
    /// Chance to destroy an improvement or pillage a district.
    pub destruction: u32,
    /// Chance to remove one citizen or kill civilians.
    pub casualties: u32,
    /// Base land unit, garrison and defense damage, before a 0..20 roll.
    pub damage: i16,
    /// Food, production, science, culture percentages on adjacent plots.
    pub fertility: [u32; 4],
}

impl Event {
    pub fn weight(self, intensity: Intensity, first: bool, warming: f32) -> u32 {
        let base = self.frequency[intensity as usize] * if first { 130 } else { 100 } / 100;
        let increase = if self.source == Source::River { 20 } else { 0 };
        base.saturating_add_signed(((base * increase) as f32 * warming) as i32 / 100)
    }
}

use Severity::*;
use Source::*;

const fn event(
    source: Source,
    severity: Severity,
    frequency: [u32; 5],
    damage: (u32, u32, i16),
    fertility: [u32; 4],
) -> Event {
    Event {
        source,
        severity,
        frequency,
        destruction: damage.0,
        casualties: damage.1,
        damage: damage.2,
        fertility,
    }
}

#[rustfmt::skip]
pub const EVENTS: [Event; 11] = [
    event(Eyjafjallajokull, Major, [20,30,40,60,60], (75,30,40), [50,25,10,0]),
    event(Eyjafjallajokull, Extreme, [10,20,25,40,40], (80,40,60), [75,35,15,0]),
    event(River, Minor, [10,15,20,30,15], (0,0,0), [0;4]),
    event(River, Major, [6,10,15,20,20], (50,15,30), [0;4]),
    event(River, Extreme, [0,6,10,15,30], (80,25,50), [0;4]),
    event(Kilimanjaro, Minor, [20,30,40,60,40], (0,0,0), [50,25,0,0]),
    event(Kilimanjaro, Major, [10,20,25,40,60], (80,20,40), [50,35,15,0]),
    event(Vesuvius, Extreme, [30,50,70,90,90], (80,100,70), [25,25,25,50]),
    event(Volcano, Minor, [20,30,40,60,20], (0,0,0), [35,15,0,0]),
    event(Volcano, Major, [10,20,25,40,40], (75,20,40), [50,25,10,0]),
    event(Volcano, Extreme, [5,10,15,20,60], (80,35,60), [75,35,15,0]),
];

/// Food and production rolls for desert, grassland and plains respectively.
pub const FLOOD_YIELDS: [[[u32; 2]; 3]; 3] = [
    [[25, 0], [15, 0], [30, 0]],
    [[30, 15], [25, 30], [45, 10]],
    [[45, 25], [40, 40], [60, 15]],
];

/// Unlike global weather, reactor frequency multiplies age before subtracting
/// MinTurnAtRisk. XP2 Minimal has twice the other settings' frequency.
pub fn accident_weight(
    intensity: Intensity,
    severity: Severity,
    age: u32,
    speed: crate::GameSpeed,
) -> Option<u32> {
    let minimum = speed.adjust(*[10, 20, 30].get(severity.index())?) as u32;
    (age >= minimum).then(|| {
        age * if intensity == Intensity::Minimal {
            2
        } else {
            1
        } - minimum
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Destroy,
    Improvement,
    District,
    Building,
    Population,
    Civilians,
    Land,
    Naval,
    Garrison,
    Walls,
    Fallout(u32),
    DestroySpecifiedBuilding,
}

impl Source {
    /// XP2 rolls MinHP + Rand(MaxHP - MinHP).
    pub fn damage_span(self) -> u32 {
        if matches!(self, Self::RainforestFire | Self::ForestFire) {
            51
        } else if self == Self::NuclearAccident {
            30
        } else {
            20
        }
    }
}

pub fn accident_damage(severity: Severity) -> &'static [(Effect, u32)] {
    use Effect::*;
    match severity {
        Severity::Minor => &[(Improvement, 10), (Building, 20), (Fallout(2), 100)],
        Severity::Major => &[
            (Civilians, 50),
            (Improvement, 40),
            (District, 50),
            (Building, 100),
            (Fallout(10), 100),
            (Land, 50),
            (Naval, 50),
            (Garrison, 50),
        ],
        Severity::Extreme => &[
            (Improvement, 100),
            (DestroySpecifiedBuilding, 100),
            (District, 100),
            (Population, 80),
            (Fallout(20), 100),
            (Land, 100),
            (Naval, 100),
            (Garrison, 100),
            (Civilians, 100),
        ],
        Severity::Phase(_) => &[],
    }
}

/// Ordinary, non-triggered additions from the Maya and Gran Colombia pack.
/// Registration order controls the single shared event roll.
pub const ONE_OFFS: [Source; 3] = [MeteorShower, RainforestFire, ForestFire];

impl Source {
    pub fn one_off_weight(self, intensity: Intensity, plots: u32, temperature: f32) -> u32 {
        let base = [30, 40, 60, 100, 150][intensity as usize] * plots / (84 * 54);
        match self {
            MeteorShower => base,
            ForestFire | RainforestFire => {
                base.saturating_add_signed(((base * 50) as f32 * temperature) as i32 / 100)
            }
            _ => 0,
        }
    }
    pub fn ignition(self, feature: crate::Feature) -> bool {
        matches!(
            (self, feature),
            (ForestFire, crate::Feature::Woods) | (RainforestFire, crate::Feature::Rainforest)
        )
    }
    pub fn succession(self, age: u32) -> Option<(crate::Feature, c6_core::Yields)> {
        use crate::Feature::{
            BurningRainforest, BurningWoods, BurntRainforest, BurntWoods, Rainforest, Woods,
        };
        let feature = match (self, age) {
            (ForestFire, 0) => BurningWoods,
            (RainforestFire, 0) => BurningRainforest,
            (ForestFire, 2) => BurntWoods,
            (RainforestFire, 2) => BurntRainforest,
            (ForestFire, 6) => Woods,
            (RainforestFire, 6) => Rainforest,
            _ => return None,
        };
        Some((
            feature,
            c6_core::Yields::whole(i32::from(age == 2), i32::from(age == 6), 0, 0, 0, 0),
        ))
    }
}
