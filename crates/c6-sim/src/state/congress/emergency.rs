//! A discussion is identified by both kind and target. Simultaneous aid
//! requests do not share entrants or scores.
use super::{Congress, Entrant, Stage};
use c6_core::{PlayerId, PlotId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EmergencyKind {
    DisasterAid,
    MilitaryAid,
    Military,
    CityState,
    Religious,
    Nuclear,
    Betrayal,
}
impl EmergencyKind {
    pub fn aid(self) -> bool {
        matches!(self, Self::DisasterAid | Self::MilitaryAid)
    }
    pub fn armed(self) -> bool {
        !self.aid() && self != Self::Religious
    }
    pub(crate) fn grants_movement(self) -> bool {
        matches!(self, Self::Nuclear | Self::Military | Self::Betrayal)
    }
    pub fn duration(self) -> u32 {
        if matches!(self, Self::Nuclear | Self::Betrayal) {
            60
        } else {
            30
        }
    }
    pub fn lockout(self) -> u32 {
        match self {
            Self::DisasterAid | Self::MilitaryAid => 30,
            Self::Religious => 10,
            _ => 1,
        }
    }
}

/// Permanent modifier recipients are frozen when Congress settles an emergency.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmergencyReward {
    /// City-backed emergency modifiers detach when that city instance is destroyed.
    pub source_city: Option<c6_core::CityId>,
    pub key: EmergencyKey,
    pub members: Vec<Entrant>,
    pub success: bool,
}
impl EmergencyReward {
    pub fn member(&self, id: PlayerId) -> bool {
        self.members.iter().any(|e| e.player == id)
    }
    pub fn scored(&self, id: PlayerId) -> bool {
        self.members.iter().any(|e| e.player == id && e.score != 0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmergencyKey {
    pub kind: EmergencyKind,
    pub target: PlayerId,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Emergency {
    pub key: EmergencyKey,
    pub stage: Stage,
    pub objective: Option<PlotId>,
    pub victim: Option<PlayerId>,
    pub progress: u8,
    pub forced_failure: bool,
    pub success: bool,
    pub start: u32,
    pub end: u32,
    pub entrants: Vec<Entrant>,
}

impl Emergency {
    pub fn score(&self, id: PlayerId) -> Option<i32> {
        self.entrants
            .iter()
            .find(|e| e.player == id)
            .map(|e| e.score)
    }

    pub fn voting_eligible(&self, id: PlayerId) -> bool {
        self.key.target == id || self.score(id).is_some()
    }

    pub fn accepting_scores(&self) -> bool {
        matches!(self.stage, Stage::Approved | Stage::Active)
    }
}

impl Congress {
    pub fn emergency(&self, key: EmergencyKey) -> Option<&Emergency> {
        self.emergencies.iter().find(|e| e.key == key)
    }

    pub fn can_send_aid(&self, id: PlayerId) -> bool {
        self.emergencies
            .iter()
            .any(|e| e.key.kind.aid() && e.stage == Stage::Active && e.score(id).is_some())
    }
}

impl Congress {
    fn active(&self) -> impl Iterator<Item = &Emergency> {
        self.emergencies.iter().filter(|e| e.stage == Stage::Active)
    }

    pub fn emergency_loyalty(&self, plot: PlotId) -> i32 {
        20 * self
            .active()
            .filter(|e| e.key.kind.armed() && e.objective == Some(plot))
            .count() as i32
    }
    pub fn nuclear_pressure(&self, source: PlayerId) -> i32 {
        -(self
            .emergency_rewards
            .iter()
            .filter(|e| !e.success && e.key.kind == EmergencyKind::Nuclear && e.member(source))
            .count() as i32)
    }
    pub fn emergency_movement(&self, id: PlayerId, territory: Option<PlayerId>) -> i32 {
        self.unit_emergency_movement(c6_core::UnitId::NONE, id, territory)
    }

    pub(crate) fn unit_emergency_movement(
        &self,
        unit: c6_core::UnitId,
        id: PlayerId,
        territory: Option<PlayerId>,
    ) -> i32 {
        self.active()
            .filter(|e| {
                e.key.kind.grants_movement()
                    && e.score(id).is_some()
                    && self
                        .movement_sites
                        .iter()
                        .find(|&&(u, k, _)| u == unit && k == e.key)
                        .map_or(Some(e.key.target) == territory, |&(_, _, on_target)| {
                            on_target
                        })
            })
            .count() as i32
    }
    pub fn emergency_healing(&self, id: PlayerId, territory: Option<PlayerId>) -> i16 {
        5 * self
            .emergency_rewards
            .iter()
            .filter(|e| {
                e.success
                    && e.key.kind == EmergencyKind::Military
                    && Some(e.key.target) == territory
                    && e.scored(id)
            })
            .count() as i16
    }
    /// The modifier applies to the target's strength, including when
    /// defending. Only the permanent betrayal reward also covers sites.
    pub fn emergency_strength(&self, id: PlayerId, opponent: PlayerId, units: bool) -> i32 {
        let mut delta = 0;
        if units {
            for e in self
                .active()
                .filter(|e| e.key.target == id && e.score(opponent).is_some())
            {
                delta -= match e.key.kind {
                    EmergencyKind::Military | EmergencyKind::Nuclear => 2,
                    EmergencyKind::Betrayal => 3,
                    _ => 0,
                }
            }
        }
        for e in &self.emergency_rewards {
            if e.success
                && e.key.target == id
                && (e.key.kind == EmergencyKind::Betrayal
                    || units && e.key.kind == EmergencyKind::Nuclear)
                && e.scored(opponent)
            {
                delta -= 3
            }
        }
        delta
    }
    pub fn emergency_strike(&self, id: PlayerId, opponent: PlayerId) -> i32 {
        self.emergency_strength(id, opponent, false)
            + 2 * self
                .emergency_rewards
                .iter()
                .filter(|e| {
                    !e.success
                        && e.key.kind == EmergencyKind::Military
                        && e.key.target == id
                        && e.member(opponent)
                })
                .count() as i32
    }
    pub fn member_trade(&self, origin: PlayerId, destination: PlayerId) -> i32 {
        if origin == destination {
            return 0;
        }
        2 * self
            .active()
            .filter(|e| {
                e.key.kind == EmergencyKind::Betrayal
                    && e.score(origin).is_some()
                    && e.score(destination).is_some()
            })
            .count() as i32
    }
    pub fn minor_trade(&self, id: PlayerId) -> i32 {
        2 * self
            .emergency_rewards
            .iter()
            .filter(|e| !e.success && e.key.kind == EmergencyKind::CityState && e.key.target == id)
            .count() as i32
    }
    pub fn emergency_envoy_gold(&self, id: PlayerId) -> i32 {
        self.emergency_rewards
            .iter()
            .filter(|e| e.success && e.key.kind == EmergencyKind::CityState && e.scored(id))
            .count() as i32
    }
}
