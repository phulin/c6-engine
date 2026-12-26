//! Standard barbarian reports and raid recruitment. Only the driver assigns
//! controllers. The simulator validates deliveries and reinforcement orders.
use super::{NpcAiState, NpcOperation::*};
use c6_core::{TribeId, UnitId};
use c6_rules::barbarians::AttackForce;
use c6_sim::RaidOrder;
use c6_sim::{Command, movement::SpatialQueries};
use c6_state::{Expedition, ExpeditionProgress, ScoutReport, Tribe};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RaidPhase {
    #[default]
    Approach,
    Pillage {
        since: u32,
    },
    Return,
    Assemble,
    Assault,
    Siege,
}

impl RaidPhase {
    pub(super) fn pillages(self) -> bool {
        matches!(self, Self::Pillage { .. } | Self::Siege)
    }

    pub(super) fn attacks_city(self, t: Option<&Tribe>) -> bool {
        matches!(self, Self::Siege)
            || matches!(self, Self::Pillage { .. })
                && t.and_then(|t| t.expedition.as_ref()).is_some_and(|e| {
                    matches!(
                        e.target.difficulty,
                        c6_rules::Difficulty::Immortal | c6_rules::Difficulty::Deity
                    )
                })
    }

    pub(super) fn rallying(self) -> bool {
        matches!(self, Self::Return | Self::Assemble)
    }

    fn current(t: &Tribe, e: &Expedition, turn: u32) -> Self {
        match e.progress {
            ExpeditionProgress::Recruited if e.assault => Self::Assemble,
            ExpeditionProgress::Recruited => Self::Approach,
            ExpeditionProgress::Assembled => Self::Assault,
            ExpeditionProgress::AtTarget { .. } if e.assault => Self::Siege,
            ExpeditionProgress::AtTarget { .. } if t.raid_return_due(turn) => Self::Return,
            ExpeditionProgress::AtTarget { since } => Self::Pillage { since },
        }
    }
}

impl NpcAiState {
    pub(super) fn tribe_command(&mut self, v: &PlayerView<'_>) -> Option<Command> {
        for (id, t) in v.own_tribes() {
            if let Some(u) = v.own_unit(t.scout)
                && let Some(Scout { report, .. }) = self
                    .operations
                    .iter_mut()
                    .find(|op| matches!(op, Scout { unit, .. } if *unit == u.id))
            {
                let live = t.report.map(|r| (r.city, r.plot));
                if live != *report {
                    *report = live;
                    self.activation.replan();
                }
                if live.is_some() && v.distance(u.plot, t.camp) <= 1 {
                    return Some(Command::Raid(RaidOrder::DeliverScoutReport { scout: u.id }));
                }
            }
            if let Some(e) = &t.expedition {
                let phase = RaidPhase::current(t, e, v.turn());
                let current = self.operations.iter().position(|op| {
                    matches!(op,
                    RaidCity { target_city, units, .. } if *target_city == e.target.city
                    && units.iter().any(|u| e.members.contains(u)))
                });
                if phase == RaidPhase::Return && v.tribe_rallied(id) {
                    if let Some(i) = current {
                        self.operations.remove(i);
                    }
                    self.activation.replan();
                    return Some(Command::Raid(RaidOrder::ReturnRaid { tribe: id }));
                }
                if let Some(i) = current {
                    if let RaidCity { phase: old, .. } = &mut self.operations[i]
                        && *old != phase
                    {
                        *old = phase;
                        self.activation.replan();
                    }
                } else {
                    self.assign(v, e.target, &e.members, phase);
                }
                if v.expedition_at_objective(id) {
                    return Some(Command::Raid(RaidOrder::AdvanceExpedition { tribe: id }));
                }
                continue;
            }
            let Some(target) = t.raid_target(v.turn()) else {
                continue;
            };
            let assault = t.assembling_assault();
            let p = v.player();
            let force = t.name.kind.force(target.difficulty, !assault).available(
                v.rules(),
                p.techs,
                p.civics,
            );
            let (recruits, complete) = self.recruits(v, id, force);
            if complete && !recruits.is_empty() {
                self.assign(
                    v,
                    target,
                    &recruits,
                    if assault {
                        RaidPhase::Assemble
                    } else {
                        RaidPhase::Approach
                    },
                );
            }
            return Some(Command::Raid(RaidOrder::MusterRaid {
                tribe: id,
                recruits,
            }));
        }
        None
    }

    fn assign(
        &mut self,
        v: &PlayerView<'_>,
        target: ScoutReport,
        recruits: &[UnitId],
        phase: RaidPhase,
    ) {
        for op in &mut self.operations {
            if let DefendHome { units, .. } = op {
                units.retain(|id| !recruits.contains(id));
            }
        }
        self.operations
            .retain(|op| !matches!(op, Scout { unit, .. } if recruits.contains(unit)));
        self.operations.push(RaidCity {
            owner: v.actor(),
            target_city: target.city,
            target_plot: target.plot,
            phase,
            units: recruits.to_vec(),
        });
        self.activation.replan();
    }

    /// Only probe one-turn reach when a new movement batch is needed.
    pub(super) fn arrival_command(
        &self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        for op in &self.operations {
            if let RaidCity {
                units,
                phase: RaidPhase::Approach | RaidPhase::Assault,
                ..
            } = op
                && let Some(tribe) = units.iter().find_map(|&uid| v.own_unit(uid)?.tribe)
                && q.expedition_advance(tribe).is_some()
            {
                return Some(Command::Raid(RaidOrder::AdvanceExpedition { tribe }));
            }
        }
        None
    }

    fn recruits(&self, v: &PlayerView<'_>, id: TribeId, force: AttackForce) -> (Vec<UnitId>, bool) {
        let mut slots: [Vec<(UnitId, i16)>; 4] = Default::default();
        // A scout carrying a report is reserved even if its local Scout
        // operation has been replaced. Match the simulator's muster check.
        let messenger = v.own_tribe(id).and_then(|t| t.report.map(|_| t.scout));
        for (uid, u) in v.owned_units() {
            if Some(uid) == messenger
                || u.tribe != Some(id)
                || u.hp <= 0
                || !self.activation.available(uid)
                || u.acted_this_turn
            {
                continue;
            }
            let Some(i) = force.slot(v.rules().unit(u.kind).recruit_tags) else {
                continue;
            };
            if matches!(
                self.order(uid),
                Some(
                    RaidCity { .. }
                        | Scout {
                            report: Some(_),
                            ..
                        }
                )
            ) {
                continue;
            }
            // XP2 replaces the first weaker member, not necessarily the
            // most damaged one. Equal health preserves roster order.
            let row = &mut slots[i];
            if row.len() < usize::from(force.slots[i].1) {
                row.push((uid, u.hp));
            } else if let Some(old) = row.iter_mut().find(|(_, hp)| *hp < u.hp) {
                *old = (uid, u.hp);
            }
        }
        let full = slots
            .iter()
            .zip(force.slots)
            .all(|(row, (_, count))| row.len() == usize::from(count));
        (
            slots.into_iter().flatten().map(|(uid, _)| uid).collect(),
            full,
        )
    }
}
