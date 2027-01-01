//! The NPC driver makes decisions from the acting player's view. Each seat
//! preserves its own plans and phase. Query buffers live only in the driver.

mod production;
use c6_sim::{CityOrder, UnitOrder};
mod assault;
mod collections;
pub(crate) mod development;
mod dispatch;
mod homeland;
pub use assault::{AssaultForce, AssaultProposal, AssaultStage, AssaultType, CityTargets};
mod settlement;
pub use dispatch::ActivationPhase;
pub use homeland::Sighting;
mod orders;
pub use orders::TacticalOrder;
mod raids;
mod research;
pub mod schedule;
mod staging;
pub use raids::RaidPhase;
mod tactics;
pub(crate) mod value;
pub use tactics::{Activation, Captive};

use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_sim::Command;
use c6_sim::state::PlayerKind;
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

/// Land members of UNITTYPE_MELEE in UnitAiInfos. Ranged strength
/// does not disqualify the Immortal, Keshig or Giant Death Robot.
fn land_melee(d: &c6_rules::UnitDef) -> bool {
    use c6_core::UnitKind;
    use c6_rules::UnitClass::*;
    d.formation == c6_rules::FormationClass::LandCombat
        && match d.kind {
            UnitKind::BarbarianHorseman => false,
            UnitKind::MongolianKeshig => true,
            _ => matches!(d.class, Melee | AntiCavalry | HeavyCavalry | LightCavalry),
        }
}

/// An independent garrison, reinforcement or free-city assignment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NpcOperation {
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
    Assault(AssaultForce),
    FreeCityAssault {
        incident: u64,
        rally: PlotId,
        home_city: CityId,
        target_city: CityId,
        target_plot: PlotId,
        at_target: bool,
        waiting: Vec<UnitId>,
        units: Vec<UnitId>,
    },
}

impl NpcOperation {
    fn members(&self) -> &[UnitId] {
        use NpcOperation::*;
        match self {
            Assault(force) => &force.units,
            Garrison { unit, .. } => std::slice::from_ref(unit),
            DefendHome { units, .. } | Relief { units, .. } | FreeCityAssault { units, .. } => {
                units
            }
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
    #[serde(skip)]
    values: Values,
    pub operations: Vec<NpcOperation>,
    patrols: [Option<tactics::Patrol>; 2],
    pub city_targets: CityTargets,
    pub observations: Vec<Sighting>,
    deposits: Vec<(CityId, u32, c6_core::ResourceKind)>,
    previews: research::Previews,
    preferences: research::Preferences,
    named_veterans: Vec<c6_core::UnitId>,
    #[serde(skip)]
    pending_research: Option<Box<c6_sim::state::research::Ballot>>,
    pub research_target: Option<c6_core::TechKind>,
    defenses: Vec<homeland::KnownCity>,
    reviews: homeland::Reviews,
    standing: homeland::StandingArmy,
    controllers: homeland::Controllers,
    pub savings: production::Savings,
    prices: Vec<production::CityBids>,
    pub captives: Vec<Captive>,
    schedule: schedule::Schedule,
    pub development: Contracts,
    routes: tactics::routes::Routes,
    pub activation: Activation,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contracts {
    workers: Vec<tactics::workers::Contract>,

    districts: Vec<production::DistrictGoal>,
    orders: Vec<production::OrderGoal>,
    assaults: Vec<production::Request>,
    receipts: Vec<production::Receipt>,
    build_values: Vec<(CityId, i32)>,
    clear: Vec<(CityId, Vec<c6_sim::state::ProductionItem>)>,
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
}

impl MinorSeat {
    fn plan(&mut self, view: &PlayerView<'_>) {
        if view.player().kind == PlayerKind::Barbarian {
            self.operations.clear();
        } else {
            if view.player().kind == PlayerKind::CityState {
                self.controllers.patrol = self
                    .patrols
                    .iter()
                    .flatten()
                    .flat_map(|t| t.members.iter().copied())
                    .collect();
                self.standing
                    .review(view, &self.operations, &self.controllers, &self.patrols);
            }
            homeland::plan(
                &self.standing,
                view,
                &mut self.operations,
                &mut self.observations,
                &mut self.defenses,
                &mut self.controllers,
                &mut self.activation,
            );
        }
    }
}

impl NpcOperation {
    /// Only an active City Defense operation owns the guard and relief.
    fn defender(ops: &[Self], id: UnitId) -> bool {
        ops.iter().any(|op| match op {
            Self::Relief {
                home_plot, units, ..
            } => units.contains(&id)
                || ops.iter().any(
                    |g| matches!(g, Self::Garrison{home_plot:p,unit} if p==home_plot && *unit==id),
                ),
            _ => false,
        })
    }
}

impl MinorSeat {
    // A triggered upgrade or deletion retires the old ID. Never infer
    // continuity from a replacement occupying the same tile.
    fn prune_roster(&mut self, v: &PlayerView<'_>) {
        self.operations.retain_mut(|op| match op {
            NpcOperation::Garrison { unit, .. } => v.own_unit(*unit).is_some(),
            NpcOperation::DefendHome { units, .. } => {
                units.retain(|&id| v.own_unit(id).is_some());
                !units.is_empty()
            }
            NpcOperation::Relief { units, .. } => {
                units.retain(|&id| v.own_unit(id).is_some());
                true
            }
            NpcOperation::Assault(f) => f.refresh(v),
            NpcOperation::FreeCityAssault { .. } => true,
        });
    }
}

/// Reproducible from this seat's observations and the current player view.
/// Saves and equality include the observations, never the evaluation scratch.
#[derive(Default)]
struct Values {
    research: research::Analyses,
}
impl Clone for Values {
    fn clone(&self) -> Self {
        Self::default()
    }
}
impl PartialEq for Values {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}
impl Eq for Values {}
impl std::fmt::Debug for Values {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Values")
    }
}
