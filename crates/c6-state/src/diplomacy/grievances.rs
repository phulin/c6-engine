//! XP2 stores incidents in occurrence order, independently of the net
//! balance. City descriptions survive razing, renaming and ID reuse.
use super::{DiplomacyMatrix, PlayerId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GrievanceReason {
    Denounced,
    PromiseRefused,
    PromiseBroken,
    BehaviorContinued,
    WarDeclared,
    WarOnAlly(PlayerId),
    WarOnFriend(PlayerId),
    WarOnCityState(PlayerId),
    CityOccupied(String),
    LastCityOccupied(String),
    CityStateConquered(String),
    CityRazed(String),
    CityStateRazed(String),
    CityCeded(String),
    CityReturned(String),
    CityLiberated(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrievanceEntry {
    pub turn: u32,
    pub initiator: PlayerId,
    pub target: PlayerId,
    /// After Public Relations. Forgiveness is negative.
    pub amount: i32,
    pub reason: GrievanceReason,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tension {
    pub score: i32,
    pub last_increase: Option<u32>,
}

impl DiplomacyMatrix {
    /// All incidents in listener order, before filtering to a bilateral view.
    pub fn grievance_history(&self) -> &[GrievanceEntry] {
        &self.grievance_log
    }

    pub fn grievance_log(
        &self,
        a: PlayerId,
        b: PlayerId,
    ) -> impl DoubleEndedIterator<Item = &GrievanceEntry> {
        self.grievance_log
            .iter()
            .filter(move |e| (e.initiator, e.target) == (a, b) || (e.initiator, e.target) == (b, a))
    }

    /// Only generated grievances raise tension. Cancellation against the
    /// opposite balance, decay and forgiveness never reduce it.
    pub fn tension(&self, a: PlayerId, b: PlayerId) -> Tension {
        let mut result = Tension::default();
        for entry in self.grievance_log(a, b).filter(|e| e.amount > 0) {
            result.score = result.score.saturating_add(entry.amount);
            result.last_increase = Some(entry.turn);
        }
        result
    }
}
