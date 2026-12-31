use c6_core::{CityId, PlayerId, PlotId, UnitId};
use c6_rules::barbarians::{RecruitTag, TribeName};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Clan {
    pub stolen: c6_core::BitMask128,
    /// -1 until the first successful draw. Zero retries on the next activation.
    pub steal_cooldown: i32,
    pub claims: c6_core::BitMask192,
    /// -1 while disabled. Zero is enabled and rolls for progress.
    pub conversion_points: i32,
    /// Recorded roles for imported tribes. Live clans derive these at conversion.
    pub best_units: [Option<c6_core::UnitKind>; 6],
}

impl Clan {
    pub fn change_conversion_points(&mut self, delta: i32) {
        if self.conversion_points >= 0 {
            self.conversion_points = (self.conversion_points + delta).max(0);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClanTransaction {
    pub player: PlayerId,
    pub turn: u32,
    pub deal: c6_rules::barbarians::ClanDeal,
    pub unit: Option<c6_core::UnitKind>,
}

/// Stable chronological tribe records. Retired names matter to future draws,
/// and surviving units still have a tribe after their outpost is destroyed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tribe {
    pub clan: Option<Clan>,
    /// Successful raids in order. Cooldowns are local to the raiding player.
    pub clan_raids: Vec<(PlayerId, u32)>,
    pub transactions: Vec<ClanTransaction>,
    /// Counts down on living tribe activations, independently of deal cooldowns.
    pub bribes: Vec<(PlayerId, u32)>,
    /// Stable descending order by sighting count.
    pub incite_targets: Vec<(PlayerId, u32)>,
    /// Unique private acquisitions in grant order, for dispersal Eurekas.
    pub theft_order: Vec<c6_core::TechKind>,
    pub name: TribeName,
    pub camp: PlotId,
    pub alive: bool,
    /// Owner of the first non-barbarian unit on the destroyed camp.
    #[serde(default)]
    pub rampage_target: Option<PlayerId>,
    pub defender: UnitId,
    /// Current messenger. Explore AI and the spawn counter are independent.
    pub scout: UnitId,
    pub explorers: Vec<UnitId>,
    pub scout_count: i32,
    pub boldness: i32,
    pub military_count: i32,
    pub military_turns: u16,
    pub scout_turns: u8,
    #[serde(default)]
    pub report: Option<ScoutReport>,
    /// Trigger order across all camps, including captive escorts.
    pub report_sequence: u64,
    pub returning: bool,
    pub(crate) lost_army: bool,
    pub spawn_interval: Option<u16>,
    pub expedition_sequence: u64,
    #[serde(default)]
    pub delivered: Vec<ScoutReport>,
    /// The camp examines one queued component per activation. Later combat
    /// can change boldness, but only a courier may trigger another lookup.
    pub queue_checked: Option<u32>,
    /// The scout controller is released at the next activation, not when
    /// Notify Owner delivers its report.
    pub last_delivery: Option<u32>,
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
    pub(crate) scored_this_turn: Option<u32>,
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
    pub recruited_turn: u32,
    pub recruits: Vec<UnitId>,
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
    pub fn protection(&self, player: PlayerId) -> u32 {
        self.bribes
            .iter()
            .find(|v| v.0 == player)
            .map_or(0, |v| v.1)
    }
    pub fn add_incite_target(&mut self, player: PlayerId) {
        if let Some(entry) = self.incite_targets.iter_mut().find(|v| v.0 == player) {
            entry.1 += 1;
            self.incite_targets.sort_by_key(|v| std::cmp::Reverse(v.1));
        } else {
            self.incite_targets.push((player, 1));
        }
    }

    pub fn recruitment(&self, speed: c6_rules::GameSpeed) -> (u16, [RecruitTag; 4]) {
        let kind = self.name.kind;
        let force = kind.force(
            self.muster.map(|m| m.target.difficulty).unwrap_or_default(),
            !self.muster.is_some_and(|m| m.assault),
        );
        let interval = self.spawn_interval.unwrap_or_else(|| kind.interval());
        (
            speed.adjust(i32::from(interval)) as u16,
            force.slots.map(|(tag, _)| tag),
        )
    }

    /// Protect Unit takes precedence over report delivery at 25% damage.
    pub fn vulnerable_scout(u: &crate::state::Unit) -> bool {
        u.hp <= crate::state::Unit::MAX_HP * 3 / 4
    }

    /// Protect Unit runs before the return move. A scout that just
    /// reached the reporting radius can notify its camp immediately,
    /// even when the arrival plot is threatened (Standard seed 43, 26261).
    pub fn protect_reporter(u: &crate::state::Unit, distance: u32) -> bool {
        Self::vulnerable_scout(u) && !(u.has_moved && distance <= 1)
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
                        self.raid_score >= 10 && self.scored_this_turn != Some(turn)
                            || elapsed > 10 && elapsed >= speed.adjust(10) as u32
                    }
                    _ => false,
                }
        })
    }

    /// The timeout decorator still runs the active pillage child on its last tick.
    pub fn final_pillage(&self, turn: u32, speed: c6_rules::GameSpeed) -> bool {
        self.raid_score < 10
            && self.expedition.as_ref().is_some_and(|e| {
                !e.assault
                    && matches!(e.progress,ExpeditionProgress::AtTarget{since}
                if turn.saturating_sub(since) == 11.max(speed.adjust(10) as u32))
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
    pub fn defending_member(
        &self,
        turn: u32,
        speed: c6_rules::GameSpeed,
        u: &crate::state::Unit,
    ) -> bool {
        let Some(e) = &self.expedition else {
            return false;
        };
        u.hp > 0
            && !u.movement.is_zero()
            && e.members.contains(&u.id)
            && !(self.scout == u.id && self.report.is_some())
            && (e.assault
                || matches!(e.progress, ExpeditionProgress::AtTarget { .. })
                    && !self.raid_return_due(turn, speed))
    }

    /// Ship release and healing pillage require actual damage in addition
    /// to eligibility for the defensive operation.
    pub fn protects_raider(
        &self,
        turn: u32,
        speed: c6_rules::GameSpeed,
        u: &crate::state::Unit,
    ) -> bool {
        let Some(e) = &self.expedition else {
            return false;
        };
        self.defending_member(turn, speed, u)
            && 100 * (crate::state::Unit::MAX_HP - u.hp)
                >= crate::state::Unit::MAX_HP * if e.assault { 66 } else { 33 }
    }

    /// Both XP2 start routines reject either military handle. The
    /// activation lookup, however, tests only the handle for that queue.
    /// A missing component is popped before trying to start the tree.
    pub fn queued_assault(&self) -> Option<bool> {
        let active = self
            .muster
            .map(|m| m.assault)
            .or_else(|| self.expedition.as_ref().map(|e| e.assault));
        if !self.raided.is_empty() && active != Some(true) {
            (self.boldness >= self.name.attack_boldness()).then_some(true)
        } else if !self.delivered.is_empty() && active != Some(false) {
            (self.boldness >= self.name.raid_boldness()).then_some(false)
        } else {
            None
        }
    }

    // A dispersed tribe never runs OnTurnActivate again. A tree that
    // closed since its last activation therefore retains its handle.
    fn released(&self, closed: Option<u32>, turn: u32) -> bool {
        closed.is_none_or(|last| {
            if self.alive {
                last != turn
            } else {
                self.queue_checked.is_some_and(|checked| checked > last)
            }
        })
    }

    pub fn can_launch(&self, turn: u32) -> bool {
        self.muster.is_none() && self.expedition.is_none() && self.released(self.last_recruit, turn)
    }

    pub fn can_report(&self) -> bool {
        // A finished tree still owns its slot until the tribe next checks
        // for destroyed trees, after placing all recruits.
        self.report_sequence == 0
    }

    pub fn assembling_assault(&self, _turn: u32) -> bool {
        self.muster
            .map_or_else(|| self.queued_assault() == Some(true), |m| m.assault)
    }

    pub fn raid_target(&self, turn: u32) -> Option<ScoutReport> {
        if self.lost_army || self.expedition.is_some() || self.last_recruit == Some(turn) {
            return None;
        }
        if let Some(m) = self.muster {
            return Some(m.target);
        }
        // A snapshot can be taken before the camp's activation.
        if !self.alive || self.queue_checked == Some(turn) {
            return None;
        }
        let queue = if self.queued_assault()? {
            &self.raided
        } else {
            &self.delivered
        };
        queue.last().copied().filter(|r| r.city.is_some())
    }
}
