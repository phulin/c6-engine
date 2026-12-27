//! Each domain keeps commands, validation and execution together.

pub(super) mod city;
pub(super) mod combat;
pub(super) mod culture;
pub(super) mod diplomacy;
pub(super) mod movement;
pub(super) mod progression;
pub(super) mod raid;
pub(super) mod religion;
pub(super) mod unit;

pub use city::CityOrder;
pub use combat::CombatOrder;
pub use culture::CultureOrder;
pub use diplomacy::DiplomacyOrder;
pub use movement::MovementOrder;
pub use progression::{ProgressionOrder, ResearchMode, ResearchSelection};
pub use raid::RaidOrder;
pub use religion::ReligionOrder;
pub use unit::UnitOrder;
