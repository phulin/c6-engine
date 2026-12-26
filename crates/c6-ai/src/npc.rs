//! Unified NPC Driver for Barbarians, City-States, and Free Cities.
//!
//! Replaces the old 37k-LOC split between `src/npc/` and `src/engine/turn/`
//! with ONE shared tactical controller + typed `Operation` enum operating
//! purely over `PlayerView` and standard `Command`s.

mod production;
use c6_sim::{CityOrder, UnitOrder};
pub(crate) mod development;
mod homeland;
pub use homeland::Sighting;
mod raids;
pub use raids::RaidPhase;
mod tactics;
pub(crate) mod value;
pub use tactics::{Activation, Captive};

use c6_core::{CityId, PlayerId, PlotId, Rng, UnitId};
use c6_sim::Command;
use c6_state::PlayerKind;
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

/// Typed NPC operation (replacing nullable 17-field kitchen-sink structs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NpcOperation {
    Scout {
        owner: PlayerId,
        unit: UnitId,
        camp: PlotId,
        report: Option<(CityId, PlotId)>,
    },
    RaidCity {
        owner: PlayerId,
        target_city: CityId,
        target_plot: PlotId,
        #[serde(default)]
        phase: RaidPhase,
        units: Vec<UnitId>,
    },
    DefendHome {
        owner: PlayerId,
        home_plot: PlotId,
        units: Vec<UnitId>,
    },
    Garrison {
        owner: PlayerId,
        home_plot: PlotId,
        unit: UnitId,
    },
    Relief {
        owner: PlayerId,
        home_plot: PlotId,
        threat: PlotId,
        units: Vec<UnitId>,
    },
    FreeCityAssault {
        owner: PlayerId,
        home_city: CityId,
        target_city: CityId,
        target_plot: PlotId,
        units: Vec<UnitId>,
    },
}

impl NpcOperation {
    fn members(&self) -> &[UnitId] {
        use NpcOperation::*;
        match self {
            Scout { unit, .. } | Garrison { unit, .. } => std::slice::from_ref(unit),
            RaidCity { units, .. }
            | DefendHome { units, .. }
            | Relief { units, .. }
            | FreeCityAssault { units, .. } => units,
        }
    }
}

/// Serializable external AI state persisted alongside `GameState` in `MatchSnapshot`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcAiState {
    pub operations: Vec<NpcOperation>,
    #[serde(default)]
    pub activation: Activation,
    /// Dense by player slot. A change of active player must not reset savings.
    #[serde(default)]
    pub savings: Vec<production::Savings>,
    #[serde(default)]
    pub observations: Vec<Sighting>,
    #[serde(default)]
    pub captives: Vec<Captive>,
}

#[derive(Debug, Default)]
pub struct NpcDriver {
    state: NpcAiState,
    spatial: c6_sim::movement::SpatialScratch,
    // Keep the widely explored Barbarian map across minor activations.
    barbarian: c6_sim::movement::SpatialScratch,
    targets: tactics::Targets,
}

impl Clone for NpcDriver {
    fn clone(&self) -> Self {
        Self::from_state(self.state.clone())
    }
}

impl NpcDriver {
    pub fn new() -> Self {
        Self::from_state(NpcAiState::default())
    }

    pub fn from_state(state: NpcAiState) -> Self {
        Self {
            state,
            ..Default::default()
        }
    }

    pub fn state(&self) -> &NpcAiState {
        &self.state
    }

    /// Unified tactical + homeland decision step for Barbarians, City-States, and Free Cities.
    pub fn choose_command(&mut self, view: &PlayerView<'_>, rng: &mut Rng) -> Command {
        if let Some(city) = view.pending_capture() {
            return Command::City(CityOrder::ResolveCapture {
                city,
                disposition: c6_sim::CaptureDisposition::Keep,
            });
        }
        let kind = view.player().kind;
        // 1. City-States: found initial city immediately if they have a Settler.
        if kind == PlayerKind::CityState {
            for (uid, u) in view.owned_units() {
                if view.rules().unit(u.kind).flags.can_found_city && view.can_found_city(uid) {
                    return Command::Unit(UnitOrder::FoundCity {
                        settler: uid,
                        name: view.player().name.clone(),
                    });
                }
            }
        }
        let key = (view.turn(), view.actor());
        if self.state.activation.key != Some(key) {
            self.state.activation.reset(key);
            self.state.plan(view);
            if kind == PlayerKind::CityState {
                production::plan(view, &mut self.state.activation, rng);
            }
        }

        if kind == PlayerKind::Barbarian
            && let Some(command) = self.state.tribe_command(view, &mut self.barbarian)
        {
            return command;
        }

        if matches!(kind, PlayerKind::CityState | PlayerKind::FreeCities) {
            if let Some(order) = homeland::research(view, rng) {
                return Command::Progression(order);
            }
            if kind == PlayerKind::FreeCities
                && let Some(cmd) = homeland::mobilize(view, &self.state.operations)
            {
                return Command::Raid(cmd);
            }
            if kind == PlayerKind::CityState {
                if let Some(command) = production::choose(
                    view,
                    &mut self.state.activation,
                    &mut self.state.savings,
                    &self.state.observations,
                ) {
                    return command;
                }
            } else {
                for (city, c) in view.owned_cities() {
                    if c.queue.is_empty()
                        && let Some(item) = homeland::production(view, c)
                    {
                        return Command::City(CityOrder::SetProduction { city, item });
                    }
                }
            }
            if let Some(cmd) = homeland::garrison_move(view, &self.state.operations) {
                return Command::Movement(cmd);
            }
            if let Some(strike) = tactics::defensive_strike(view) {
                return strike;
            }
        }

        let scratch = if kind == PlayerKind::Barbarian {
            &mut self.barbarian
        } else {
            &mut self.spatial
        };
        self.state.tactics(view, rng, scratch, &mut self.targets)
    }
}

impl NpcAiState {
    fn order(&self, unit: UnitId) -> Option<&NpcOperation> {
        self.operations
            .iter()
            .find(|op| op.members().contains(&unit))
    }

    /// Update once per activation. A report survives fog, but requires a
    /// living scout to get back within one hex of its original outpost.
    fn plan(&mut self, view: &PlayerView<'_>) {
        use NpcOperation::*;
        let actor = view.actor();
        // The tribe phase also runs after each command, including a
        // transfer or release between steps. Keep one validation path.
        self.operations.retain(|op| match op {
            DefendHome { owner, .. }
            | Garrison { owner, .. }
            | Relief { owner, .. }
            | FreeCityAssault { owner, .. } => *owner != actor,
            _ => true,
        });
        if view.player().kind != PlayerKind::Barbarian {
            homeland::plan(view, &mut self.operations, &mut self.observations);
        }
    }
}
