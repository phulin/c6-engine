//! A city-state can ask each major for one objective at a time.
use c6_core::{CivicKind, DistrictKind, PlayerId, ReligionId, TechKind, UnitKind};
use c6_rules::GreatPersonClass;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Quest {
    ConvertCapital(ReligionId),
    SendTradeRoute,
    ClearCamp,
    TrainUnit(UnitKind),
    ZoneDistrict(DistrictKind),
    Eureka(TechKind),
    Inspiration(CivicKind),
    Recruit(GreatPersonClass),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assignment {
    pub actor: PlayerId,
    pub minor: PlayerId,
    pub objective: Quest,
}

impl Assignment {
    pub fn for_pair(&self, actor: PlayerId, minor: PlayerId) -> bool {
        self.actor == actor && self.minor == minor
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quests {
    active: Vec<Assignment>,
    completed: Vec<Assignment>,
    last: Vec<Assignment>,
}

impl Quests {
    pub fn active(&self) -> &[Assignment] {
        &self.active
    }

    pub fn previous(&self, actor: PlayerId, minor: PlayerId) -> Option<Quest> {
        self.last
            .iter()
            .find(|a| a.for_pair(actor, minor))
            .map(|a| a.objective)
    }

    pub fn assign(&mut self, assignment: Assignment) {
        assert!(
            !self
                .active
                .iter()
                .any(|a| a.for_pair(assignment.actor, assignment.minor))
        );
        self.active.push(assignment);
    }

    pub fn finish(&mut self, assignment: Assignment, success: bool) {
        self.active.retain(|a| *a != assignment);
        if success
            && !self
                .completed
                .iter()
                .any(|a| a.for_pair(assignment.actor, assignment.minor))
        {
            self.completed.push(assignment);
        }
    }

    pub fn needs_cleanup(&self) -> bool {
        !self.completed.is_empty()
    }

    /// The next round's reroll excludes only the most recently completed type.
    pub fn cleanup(&mut self) {
        for q in self.completed.drain(..) {
            self.last.retain(|a| !a.for_pair(q.actor, q.minor));
            self.last.push(q);
        }
    }

    pub fn cancel_for(&mut self, player: PlayerId) {
        self.active
            .retain(|a| a.actor != player && a.minor != player);
    }
}

impl crate::state::GameState {
    pub fn quests(&self) -> &Quests {
        &self.quests
    }

    pub fn quest(&self, actor: PlayerId, minor: PlayerId) -> Option<Quest> {
        self.quests
            .active
            .iter()
            .find(|a| a.for_pair(actor, minor))
            .map(|a| a.objective)
    }
}
