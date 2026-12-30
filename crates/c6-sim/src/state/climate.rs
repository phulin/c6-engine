//! XP2 climate history. Footprints are derived from the recorded quantities,
//! so fractional unit consumption survives both turn boundaries and snapshots.
use c6_core::{PlayerId, ResourceKind};
use c6_rules::{CompiledRules, GameSpeed};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MapSize {
    Duel,
    Tiny,
    Small,
    Standard,
    Large,
    Huge,
}

impl MapSize {
    /// Map_XP2 CO2For1DegreeTempRise in displayed footprint units.
    pub const fn co2_per_degree(self) -> i32 {
        match self {
            Self::Duel => 500,
            Self::Tiny => 1000,
            Self::Small => 1500,
            Self::Standard => 2000,
            Self::Large => 2500,
            Self::Huge => 3000,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consumption {
    /// Includes technology discount but excludes the unit usage factor.
    pub raw_q8: i32,
    pub weighted_q8: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fuel {
    pub resource: ResourceKind,
    pub total: Consumption,
    pub turn: Consumption,
}

impl Fuel {
    fn emissions(&self, rules: &CompiledRules, turn_only: bool) -> i64 {
        let amount = if turn_only { self.turn } else { self.total };
        i64::from((amount.weighted_q8 / 256).max(0))
            * i64::from(rules.resource(self.resource).co2_per_resource)
    }

    pub fn co2(&self, rules: &CompiledRules, speed: GameSpeed, turn_only: bool) -> i32 {
        footprint(self.emissions(rules, turn_only), 0, speed)
    }
}

// The game divides by the cost multiplier before multiplying
// back by 100, then subtracts capture and converts to display units.
fn footprint(emissions: i64, captured: i32, speed: GameSpeed) -> i32 {
    ((emissions / i64::from(speed.cost_multiplier()) * 100 - i64::from(captured)) / 1000)
        .min(i64::from(i32::MAX)) as i32
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarbonAccount {
    pub fuels: Vec<Fuel>,
    pub captured: i32,
    /// Consecutive cumulative footprint readings, sampled at round boundaries.
    pub current: i32,
    pub previous: i32,
}

impl CarbonAccount {
    pub fn co2(&self, rules: &CompiledRules, speed: GameSpeed, turn_only: bool) -> i32 {
        footprint(
            self.fuels
                .iter()
                .map(|f| f.emissions(rules, turn_only))
                .sum(),
            self.captured,
            speed,
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Deforestation {
    Light,
    Expected,
    Heavy,
    Extreme,
}

/// Whole percentages from the last random event selection, before applying
/// its effects. The climate screen reports ordinary chances even when a
/// sea-level event superseded the draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HazardChances {
    pub eruption: u8,
    pub flood: u8,
    pub storm: u8,
    pub drought: u8,
    /// Both kinds of wildfire share one category.
    pub fire: u8,
    /// Meteor showers are the only ordinary non-fire one-off event.
    pub one_off: u8,
    pub fire_from_warming: u8,
    pub flood_from_warming: u8,
    pub storm_from_warming: u8,
    pub drought_from_warming: u8,
}

/// Cumulative polar loss in the seven stock sea-level events, plus the baseline.
pub const ICE_LOSS_PERCENT: [u8; 8] = [0, 10, 20, 30, 40, 55, 70, 85];

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Climate {
    pub hazard_chances: HazardChances,
    pub disasters: crate::state::disasters::Disasters,
    /// Only seasonal ice is scheduled for loss. Permanent ice has no entry.
    pub melting_ice: Vec<(c6_core::PlotId, u8)>,
    pub map_size: Option<MapSize>,
    /// Player ID indexed. Eliminated major civilizations retain their footprint.
    pub accounts: Vec<CarbonAccount>,
    /// Unscaled by the display divisor. Unlike player totals, usage statistics
    /// count fractional fuel on every expenditure.
    pub power_emissions: i32,
    pub project_emissions: i32,
    pub unit_emissions: i32,
    pub route_emissions: i32,
    pub worst_change: i32,
    pub average_change: i32,
    pub initial_removable: Option<i32>,
    pub removed_features: i32,
    pub planted_woods: i32,
    pub first_consumption: Option<u32>,
    pub deforestation: Option<Deforestation>,
    pub deforestation_points: i32,
    pub modifier_percent: i32,
    pub phase: u8,
    pub next_ice_loss_turns: Option<i32>,
    pub next_sea_rise_turns: Option<i32>,
}

impl Climate {
    pub fn account(&self, player: PlayerId) -> Option<&CarbonAccount> {
        self.accounts.get(player.index())
    }

    pub fn account_mut(&mut self, player: PlayerId) -> &mut CarbonAccount {
        if self.accounts.len() <= player.index() {
            self.accounts
                .resize_with(player.index() + 1, Default::default);
        }
        &mut self.accounts[player.index()]
    }

    /// The climate, favor and competition components sample the same pair
    /// of rounded cumulative footprints. Current-turn fuel rows cannot be
    /// substituted here because they lose fractional upkeep and capture.
    pub fn footprint_change(&self, player: PlayerId) -> i32 {
        self.account(player).map_or(0, |a| a.current - a.previous)
    }

    pub fn accords_points(&self, player: PlayerId) -> i32 {
        (self.worst_change - self.footprint_change(player)).max(0)
    }

    pub fn favor_change(&self, player: PlayerId) -> i32 {
        let change = self.footprint_change(player);
        ((self.average_change - change) / 3).clamp(-20, 0)
    }

    pub fn adjusted(&self, total: i64) -> i32 {
        (total * i64::from(100 + self.modifier_percent) / 100).min(i64::from(i32::MAX)) as i32
    }

    pub fn total_co2(&self, rules: &CompiledRules, speed: GameSpeed) -> i32 {
        self.adjusted(
            self.accounts
                .iter()
                .map(|a| i64::from(a.co2(rules, speed, false)))
                .sum(),
        )
    }

    pub fn temperature_change(&self, rules: &CompiledRules, speed: GameSpeed) -> f32 {
        self.map_size.map_or(0.0, |size| {
            self.total_co2(rules, speed) as f32 / size.co2_per_degree() as f32
        })
    }

    /// All five stock realism settings contribute zero additional points.
    pub fn level(&self, rules: &CompiledRules, speed: GameSpeed) -> i32 {
        ((self.temperature_change(rules, speed) * 2.0 * 256.0) as i32) >> 8
    }

    pub fn halts_fertility(&self) -> bool {
        self.phase >= 4
    }
    pub fn fertility_removal_chance(&self) -> u8 {
        self.phase.saturating_sub(4) * 15
    }
}

impl crate::state::GameState {
    pub fn climate(&self) -> &Climate {
        &self.climate
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lowland {
    OneMeter,
    TwoMeters,
    ThreeMeters,
}

impl Lowland {
    pub const fn flood_phase(self) -> u8 {
        match self {
            Self::OneMeter => 2,
            Self::TwoMeters => 3,
            Self::ThreeMeters => 5,
        }
    }
    pub const fn submerge_phase(self) -> u8 {
        match self {
            Self::OneMeter => 4,
            Self::TwoMeters => 6,
            Self::ThreeMeters => 7,
        }
    }
}
