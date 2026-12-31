//! Authoritative, 100% serializable simulation state (`GameState`) and its
//! closed mutation barrier (`WorldMut`) with synchronous gameplay operations.
//!
//! Derived indexes are disposable and excluded from snapshot identity.

mod derived;
pub use derived::{EconomyRevision, SightRevision};

pub mod air;
pub mod archaeology;
pub mod board;
pub mod climate;
pub mod congress;
pub mod diplomacy;
pub mod disasters;
pub mod entities;
mod era_scores;
pub mod reports;
pub use era_scores::{EraQuest, EraScores, QuestScores};
pub mod espionage;
pub mod game;
mod government;
pub mod governors;
pub use government::{Dedications, GovernmentReview, PolicyPlacement, PolicyPosition};
pub mod great_people;
pub mod income;
mod instances;
pub mod intelligence;
mod orders;
pub use instances::{UnitInstance, UnitTurnEnd};
pub use orders::{
    Activity, ConstructionRequest, MoveMode, Operation, PreviousProduction, QueuePlacement,
    UnitOperation,
};
pub mod quests;
mod religion;
pub mod research;
pub use religion::{CityFaith, InheritedReligion, NextReligion, ReligionProgress};
mod sparse;
mod tribes;
pub use tribes::{
    Clan, ClanTransaction, Expedition, ExpeditionProgress, Muster, ScoutReport, Tribe,
};
mod victory;
pub use victory::VictoryOptions;
pub mod works;
pub mod world_mut;
pub use world_mut::UnitGrants;

pub use board::{Board, RememberedPlot, WonderSite};
pub use diplomacy::{DiplomacyMatrix, Relation};
pub use entities::{
    AgeProgress, Anarchy, Arsenal, BarbarianCamp, CitizenFocus, City, District, FocusDirective,
    FocusYield, NalandaReward, Phase, Player, PlayerKind, ProductionItem, ProductionOrder,
    Religion, SpaceProgress, TradeRoute, Unit, UnitOrders, Victory, VictoryKind,
};
pub use game::{GameSettings, GameState, MomentKey, PendingCapture};
pub use world_mut::{TeamSetupError, WorldMut};
