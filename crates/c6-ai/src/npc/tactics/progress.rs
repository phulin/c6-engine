//! A suspended phase owns its local work. Finishing a phase drops the
//! cursor or orders that would otherwise be meaningless in the next one.
use super::*;
use crate::npc::{ActivationPhase, production::EconomicActivation, research::Track};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct HomelandPass {
    pub(in crate::npc) settlers: Option<crate::npc::settlement::Plan>,
    pub(super) evacuations: Option<Vec<refuge::Evacuation>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) enum Progress {
    Setup(HomelandPass),
    Tribe,
    Research(Track),
    Mobilize(usize),
    Economy(EconomicActivation),
    FreeProduction(usize),
    Garrison(usize),
    Strike,
    Rampage(usize),
    Combat(attacks::CampPass),
    Movement(MovementBatch),
    Fortify {
        cursor: usize,
        reposition: bool,
    },
    Workers {
        pass: HomelandPass,
        reposition: bool,
    },
    End {
        reposition: bool,
    },
}

impl Default for Progress {
    fn default() -> Self {
        Self::Setup(HomelandPass::default())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct MovementBatch {
    // None requests a fresh movement plan. An exhausted queue instead
    // advances to the next scouting pass, including after a checkpoint.
    pub(in crate::npc) orders: Option<Vec<QueuedStep>>,
    // Default Barbarian HL chooses all safety points before exploration.
    pub(super) evacuations: Option<Vec<refuge::Evacuation>>,
    // Once scouting starts, a reassignment can invalidate the queued
    // orders but never resets the scout pass or its reserved destinations.
    pub(super) exploration: Option<exploration::Exploration>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct QueuedStep {
    pub(super) unit: UnitId,
    pub(super) from: PlotId,
    pub(super) to: PlotId,
    pub(super) assignment: Option<Mission>,
    pub(super) travel: Travel,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Travel {
    Step,
    // A tunnel may be a Via command with no intervening hexes.
    Via(Vec<PlotId>),
    // The landing list is generated at execution, after earlier moves.
    Paradrop,
}

impl Activation {
    pub fn phase(&self) -> ActivationPhase {
        use Progress::*;
        match &self.progress {
            Setup(_) => ActivationPhase::Setup,
            Tribe => ActivationPhase::Tribe,
            Research(_) => ActivationPhase::Research,
            Mobilize(_) => ActivationPhase::Mobilize,
            Economy(_) | FreeProduction(_) => ActivationPhase::Economy,
            Garrison(_) => ActivationPhase::Garrison,
            Strike => ActivationPhase::Strike,
            Rampage(_) => ActivationPhase::Rampage,
            Combat(_) => ActivationPhase::Combat,
            Movement(batch) if batch.exploration.is_some() => ActivationPhase::Exploration,
            Movement(_) => ActivationPhase::Movement,
            Fortify { .. } => ActivationPhase::Fortify,
            Workers { .. } => ActivationPhase::Workers,
            End { .. } => ActivationPhase::End,
        }
    }

    pub(in crate::npc) fn homeland_pass(&mut self) -> &mut HomelandPass {
        match &mut self.progress {
            Progress::Setup(pass) | Progress::Workers { pass, .. } => pass,
            _ => unreachable!("Homeland runs only at opening and worker priorities"),
        }
    }

    // Replanning after movement permits tactical repositioning in a
    // reaction, without restarting travel, exploration or fortification.
    pub(in crate::npc) fn replan(&mut self) {
        use Progress::*;
        match &mut self.progress {
            Movement(batch) => batch.orders = None,
            Tribe => self.tribal_moves.orders = None,
            Fortify { reposition, .. } | Workers { reposition, .. } | End { reposition } => {
                *reposition = true
            }
            _ => {}
        }
        self.volley = Default::default();
    }

    pub(super) fn can_reposition(&self) -> bool {
        use Progress::*;
        match &self.progress {
            Movement(batch) => batch.orders.is_none(),
            Tribe => self.tribal_moves.orders.is_none(),
            Fortify { reposition, .. } | Workers { reposition, .. } | End { reposition } => {
                *reposition
            }
            _ => true,
        }
    }
}
