//! Immutable game rules, data-driven entity definitions, and the single unified
//! declarative modifier IR compiled into O(1) lookup tables.

pub mod catalog;
pub mod defs;
pub mod modifier;
mod research;
mod units;
mod structures;
mod governance;
mod promotions;
mod beliefs;
mod leaders;
mod traits;
mod wonders;
pub use wonders::WonderReward;
pub use leaders::{Civilization, Leader, LeaderDef, StartBias, Unlock};

pub use catalog::{StockIds, stock_rules};
pub use defs::*;
pub use modifier::{
    Channel, CompiledModifier, CompiledModifiers, CompiledRules, ModifierDef, ModifierOp,
    Grant, ModifierHook, ModifierSource, Predicate, RuleFlag, TargetKind,
};
