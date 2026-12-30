//! Immutable game rules, data-driven entity definitions, and the single unified
//! declarative modifier IR compiled into O(1) lookup tables.

mod ability_tags;
pub use ability_tags::AbilityTags;
mod agendas;
pub use agendas::{HistoricalAgenda, RandomAgenda, RandomAgenda as OpeningAgenda};
pub mod archaeology;
pub mod barbarians;
mod beliefs;
pub mod boosts;
mod calendar;
pub use calendar::Calendar;
pub mod catalog;
mod city_states;
pub mod resources;
pub use city_states::{CityState, CityStateCategory, CityStatePool, EnvoyBuilding};
mod concerts;
pub mod congress;
pub use congress::CompetitionKind;
pub mod defs;
pub mod disasters;
pub use concerts::{ConcertEffect, ConcertResult, Venue};
mod espionage;
pub use espionage::{Mission, SpyEffect};
mod geography;
mod governors;
pub use geography::TerritoryClass;
pub mod great_people;
pub use governors::GovernorPromotion;
mod governance;
mod leaders;
pub mod modifier;
pub mod natural;
mod promotions;
mod religions;
mod research;
pub use religions::{ReligionIdentity, ReligionKind};
mod speed;
pub use speed::GameSpeed;
pub mod opening;
pub mod starts;
mod structures;
pub mod training;
mod traits;
mod units;
mod unlocks;
pub use unlocks::{ResearchUnlocks, UnlockIndex};
pub mod villages;
pub mod weather;
mod wonders;
pub mod works;
pub use leaders::{Civilization, Leader, LeaderDef, StartBias, Unlock};
pub use wonders::WonderReward;

pub use catalog::stock_rules;
pub use defs::*;
pub use modifier::{
    Channel, CombatTrigger, CompiledModifier, CompiledModifiers, CompiledRules, Grant, ModifierDef,
    ModifierHook, ModifierOp, ModifierSource, PostTrigger, Predicate, ReligionMetric, RewardYield,
    RuleFlag, SourceRun, Sources, TargetKind, UnitTrigger,
};
