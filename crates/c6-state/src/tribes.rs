use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::barbarians::TribeName;
use serde::{Deserialize, Serialize};

/// Stable chronological tribe records. Retired names matter to future draws,
/// and surviving units still have a tribe after their outpost is destroyed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tribe {
    pub name: TribeName,
    pub camp: PlotId,
    pub alive: bool,
    /// Owner of the first non-barbarian unit on the destroyed camp.
    #[serde(default)]
    pub rampage_target: Option<PlayerId>,
    pub defender: UnitId,
    pub scout: UnitId,
    pub boldness: i32,
    pub military_count: i32,
    pub military_turns: u16,
    pub scout_turns: u8,
    #[serde(default)]
    pub report: Option<ScoutReport>,
    /// Trigger order across all camps, including captive escorts.
    pub report_sequence: u64,
    pub expedition_sequence: u64,
    #[serde(default)]
    pub delivered: Vec<ScoutReport>,
    /// An invalid component still consumes the activation's queue lookup.
    /// A new scout notice can start a raid independently later that turn.
    pub discarded_target: Option<u32>,
    /// The scout controller is released at the next activation, not when
    /// Notify Owner delivers its report.
    pub last_delivery: Option<u32>,
    /// A successful Notify Owner, distinct from losing a courier's target.
    pub notified_raid: Option<(u32, CityId)>,
    #[serde(default)]
    pub muster: Option<Muster>,
    #[serde(default)]
    pub needed: [u8; 4],
    #[serde(default)]
    /// Last activation that recruited or closed a military operation.
    pub last_recruit: Option<u32>,
    #[serde(default)]
    pub raid_score: i32,
    #[serde(default)]
    pub raided: Vec<ScoutReport>,
    #[serde(default)]
    pub expedition: Option<Expedition>,
}

/// The target belongs to the city owner at the time of the sighting.
/// Its center is supplied by the operation trigger even if only a farm was seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoutReport {
    pub city: CityId,
    pub plot: PlotId,
    pub owner: PlayerId,
    pub difficulty: c6_rules::Difficulty,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Muster {
    pub target: ScoutReport,
    pub started: u32,
    #[serde(default)]
    pub assault: bool,
}

/// The force released by a successful muster. Tactical decisions and
/// movement orders belong to the driver.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expedition {
    pub target: ScoutReport,
    pub assault: bool,
    pub members: Vec<UnitId>,
    #[serde(default)]
    pub progress: ExpeditionProgress,
}

/// Verified milestones survive a game-only save or a change of controller.
/// A city assault must assemble before it can approach its objective.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExpeditionProgress {
    #[default]
    Recruited,
    Assembled,
    AtTarget {
        since: u32,
    },
    /// The movement child completed before the speed-adjusted timeout.
    Returning,
}

impl Expedition {
    /// Barbarian City Attack always enables this branch. Raid City checks
    /// the target handicap with its In Difficulty Range decorator.
    pub fn attacks_city(&self) -> bool {
        self.assault
            || matches!(
                self.target.difficulty,
                c6_rules::Difficulty::Immortal | c6_rules::Difficulty::Deity
            )
    }
}

impl Tribe {
    /// Protect Unit takes precedence over report delivery at 25% damage.
    pub fn vulnerable_scout(u: &crate::Unit) -> bool {
        u.hp <= crate::Unit::MAX_HP * 3 / 4
    }

    /// Raid City nodes 13 and 14. The score check precedes the decorator.
    /// The minimum is unscaled and inclusive. Only the running-child
    /// timeout uses the economic speed adjustment.
    pub fn raid_return_due(&self, turn: u32, speed: c6_rules::GameSpeed) -> bool {
        self.expedition.as_ref().is_some_and(|e| {
            !e.assault
                && match e.progress {
                    ExpeditionProgress::Returning => true,
                    ExpeditionProgress::AtTarget { since } => {
                        let elapsed = turn.saturating_sub(since);
                        self.raid_score >= 10 || elapsed > 10 && elapsed >= speed.adjust(10) as u32
                    }
                    _ => false,
                }
        })
    }

    /// Once the minimum has passed, the pillage branch can also finish
    /// through Operation Move. An active Attack City keeps it running.
    pub fn can_finish_pillage(&self, turn: u32, speed: c6_rules::GameSpeed) -> bool {
        self.expedition.as_ref().is_some_and(|e|!e.assault
            && !e.attacks_city()
            && matches!(e.progress,ExpeditionProgress::AtTarget{since} if turn.saturating_sub(since)>10)
            && !self.raid_return_due(turn,speed))
    }

    /// Operation Defend Units runs throughout Barbarian City Attack,
    /// but only during the pillaging stage of Raid City.
    pub fn defending_member(&self, turn: u32, speed: c6_rules::GameSpeed, u: &crate::Unit) -> bool {
        let Some(e) = &self.expedition else {
            return false;
        };
        self.alive
            && u.hp > 0
            && !u.movement.is_zero()
            && e.members.contains(&u.id)
            && !(self.scout == u.id && self.report.is_some())
            && (e.assault
                || matches!(e.progress, ExpeditionProgress::AtTarget { .. })
                    && !self.raid_return_due(turn, speed))
    }

    /// Ship release and healing pillage require actual damage in addition
    /// to eligibility for the defensive operation.
    pub fn protects_raider(&self, turn: u32, speed: c6_rules::GameSpeed, u: &crate::Unit) -> bool {
        let Some(e) = &self.expedition else {
            return false;
        };
        self.defending_member(turn, speed, u)
            && 100 * (crate::Unit::MAX_HP - u.hp)
                >= crate::Unit::MAX_HP * if e.assault { 66 } else { 33 }
    }

    fn fresh_notice(&self, turn: u32) -> bool {
        self.delivered
            .last()
            .is_some_and(|r| self.notified_raid == Some((turn, r.city)))
    }

    /// OnTurnActivate examines only the newest component after the
    /// boldness test. Missing cities consume that attempt, with no
    /// fallthrough from the invasion queue to the raid queue.
    pub fn discard_missing_target(&mut self, turn: u32) {
        if !self.alive
            || self.expedition.is_some()
            || self.muster.is_some()
            || self.last_recruit == Some(turn)
            || self.discarded_target == Some(turn)
        {
            return;
        }
        let queue = if !self.raided.is_empty() {
            if self.boldness < 25 {
                return;
            }
            &mut self.raided
        } else {
            if self.boldness < self.name.raid_boldness() {
                return;
            }
            &mut self.delivered
        };
        if queue.last().is_some_and(|r| r.city.is_none()) {
            queue.pop();
            self.discarded_target = Some(turn);
        }
    }

    pub fn assembling_assault(&self, turn: u32) -> bool {
        self.muster.map_or_else(
            || {
                // OnTurnActivate checks the assault queue first. When it
                // cannot start one, Notify Owner may still launch a fresh
                // raid directly from a scout's report later in that turn.
                !self.raided.is_empty()
                    && !((self.boldness < 25 || self.discarded_target == Some(turn))
                        && self.fresh_notice(turn))
            },
            |m| m.assault,
        )
    }

    pub fn raid_target(&self, turn: u32) -> Option<ScoutReport> {
        if !self.alive || self.expedition.is_some() || self.last_recruit == Some(turn) {
            return None;
        }
        if let Some(m) = self.muster {
            return Some(m.target);
        }
        if self.discarded_target == Some(turn) && !self.fresh_notice(turn) {
            return None;
        }
        if self.assembling_assault(turn) {
            return self
                .raided
                .last()
                .copied()
                .filter(|r| self.boldness >= 25 && r.city.is_some());
        }
        if self.boldness < self.name.raid_boldness() {
            return None;
        }
        self.delivered.last().copied().filter(|r| r.city.is_some())
    }
}
