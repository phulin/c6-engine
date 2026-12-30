//! High-throughput Civ VI simulation engine (`c6-sim`).
//!
//! Organized into ~8 cohesive domains with zero AI imports and zero catch-all
//! `query.rs` dumping ground.

mod climate;
pub mod combat;
pub mod diplomacy;
mod disasters;
pub use disasters::{DisasterNotice, current_affected_cities};
pub mod economy;
pub mod engine;
pub mod espionage;
pub mod lifecycle;
pub mod modifiers;
pub mod movement;
pub mod progression;
pub mod runtime;
pub mod state;
mod traits;
pub mod visibility;
pub mod world;

pub use c6_rules::GameSpeed;
pub use diplomacy::congress::Order as CongressOrder;
pub use economy::actions::BuilderAction;
pub use engine::{
    CityOrder, CombatOrder, Command, CommandError, CultureOrder, Decision, DecisionDraws,
    DiplomacyOrder, MovementOrder, Notice, Obligation, Observation, ProgressionOrder, RaidOrder,
    ReligionOrder, ResearchMode, ResearchSelection, Simulator, TeamMatchError, UnitOrder,
};
pub use lifecycle::ownership::CaptureDisposition;
pub use runtime::SimRuntime;
pub use world::{
    CityStateSelection, CityStateSelectionError, MapOptions, MapProfile, MapScript, MapSettings,
    MapSize, MatchConfig, Rainfall, ResourceAbundance, SeaLevel, SeatDifficulty, StartPosition,
    StockSetup, Temperature, WorldAge,
};

pub use runtime::World;
pub use state::WorldMut;

/// A forecast advances only the observing player's accounts. It cannot
/// resolve rival claims, advance other players' clocks or consume draws.
#[derive(Clone, Copy)]
pub(crate) enum Activation<'a> {
    Live,
    /// Only the selected city's order receives enough credit to finish.
    Forecast {
        state: &'a state::GameState,
        order: Option<(c6_core::CityId, state::ProductionItem)>,
    },
}
impl Activation<'_> {
    pub(crate) fn is_live(self) -> bool {
        matches!(self, Self::Live)
    }
}
