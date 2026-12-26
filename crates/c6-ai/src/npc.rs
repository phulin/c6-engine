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
        unit: UnitId,
        camp: PlotId,
        report: Option<(CityId, PlotId)>,
    },
    RaidCity {
        target_city: CityId,
        target_plot: PlotId,
        phase: RaidPhase,
        units: Vec<UnitId>,
    },
    DefendHome {
        home_plot: PlotId,
        units: Vec<UnitId>,
    },
    Garrison {
        home_plot: PlotId,
        unit: UnitId,
    },
    Relief {
        home_plot: PlotId,
        threat: PlotId,
        units: Vec<UnitId>,
    },
    FreeCityAssault {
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
    pub seats: Vec<MinorSeat>,
}

impl NpcAiState {
    pub fn seat_mut(&mut self, actor: PlayerId) -> &mut MinorSeat {
        let index = actor.index();
        if index >= self.seats.len() {
            self.seats.resize_with(index + 1, MinorSeat::default);
        }
        &mut self.seats[index]
    }
}

/// Persistent decisions and knowledge belong to one player. The activation
/// records only that player's progress through its current turn.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MinorSeat {
    pub operations: Vec<NpcOperation>,
    pub observations: Vec<Sighting>,
    pub savings: production::Savings,
    pub captives: Vec<Captive>,
    pub development: Contracts,
    routes: tactics::routes::Routes,
    pub activation: Activation,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contracts {
    workers: Vec<tactics::workers::Contract>,
    districts: Vec<production::DistrictGoal>,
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
        let seat = self.state.seat_mut(view.actor());
        if seat.activation.turn == Some(view.turn())
            && let Some(cmd) = seat.activation.next_pending(view, &mut self.targets)
        {
            return cmd;
        }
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
        if seat.activation.turn != Some(view.turn()) {
            seat.activation = Activation::new(view.turn());
            seat.plan(view);
            if kind == PlayerKind::CityState {
                production::plan(view, &mut seat.development, rng);
            }
        }

        if kind == PlayerKind::Barbarian
            && let Some(command) = seat.tribe_command(view, &mut self.barbarian)
        {
            return command;
        }

        if matches!(kind, PlayerKind::CityState | PlayerKind::FreeCities) {
            if let Some(order) = homeland::research(view, rng) {
                return Command::Progression(order);
            }
            if kind == PlayerKind::FreeCities
                && let Some(cmd) = homeland::mobilize(view, &seat.operations)
            {
                return Command::Raid(cmd);
            }
            if kind == PlayerKind::CityState {
                if let Some(command) = production::choose(
                    view,
                    &mut seat.development,
                    &mut seat.savings,
                    &seat.observations,
                    &mut seat.activation.economy,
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
            if let Some(cmd) = homeland::garrison_move(view, &seat.operations) {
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
        seat.tactics(view, rng, scratch, &mut self.targets)
    }
}

impl MinorSeat {
    fn order(&self, unit: UnitId) -> Option<&NpcOperation> {
        self.operations
            .iter()
            .find(|op| op.members().contains(&unit))
    }

    /// Update once per activation. A report survives fog, but requires a
    /// living scout to get back within one hex of its original outpost.
    fn plan(&mut self, view: &PlayerView<'_>) {
        use NpcOperation::*;
        self.operations
            .retain(|op| matches!(op, Scout { .. } | RaidCity { .. }));
        if view.player().kind != PlayerKind::Barbarian {
            homeland::plan(view, &mut self.operations, &mut self.observations);
        }
    }
}
