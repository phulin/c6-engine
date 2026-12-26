//! Standard barbarian reports and raid recruitment. Only the driver assigns
//! controllers. The simulator validates deliveries and reinforcement orders.
use super::{NpcAiState, NpcOperation::*};
use c6_core::{TribeId, UnitId};
use c6_rules::barbarians::AttackForce;
use c6_sim::{Command, movement::SpatialQueries};
use c6_state::{ScoutReport, Tribe};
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

    fn arrive(&mut self, t: &Tribe, turn: u32) {
        *self = match *self {
            Self::Approach if t.raid_score >= 10 => Self::Return,
            Self::Approach => Self::Pillage { since: turn },
            Self::Assault => Self::Siege,
            phase => phase,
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
                    return Some(Command::DeliverScoutReport { scout: u.id });
                }
            }
            if let Some(e) = &t.expedition {
                let current = self.operations.iter_mut().enumerate().find_map(|(i, op)| {
                    let RaidCity {
                        target_city,
                        units,
                        phase,
                        ..
                    } = op
                    else {
                        return None;
                    };
                    (*target_city == e.target.city && units.iter().any(|u| e.members.contains(u)))
                        .then_some((i, phase))
                });
                let Some((i, phase)) = current else {
                    // A fresh driver can attach to a force from a game save.
                    self.assign(v, e.target, &e.members, e.assault);
                    continue;
                };
                let previous = *phase;
                if *phase == RaidPhase::Assemble && v.tribe_rallied(id) {
                    *phase = RaidPhase::Assault;
                }
                if matches!(phase, RaidPhase::Approach | RaidPhase::Assault)
                    && e.members
                        .iter()
                        .filter_map(|&u| v.own_unit(u))
                        .any(|u| v.distance(u.plot, e.target.plot) <= 2)
                {
                    phase.arrive(t, v.turn());
                }
                if let RaidPhase::Pillage { since } = *phase
                    && (t.raid_score >= 10 || v.turn().saturating_sub(since) > 10)
                {
                    *phase = RaidPhase::Return;
                }
                if *phase == RaidPhase::Return && v.tribe_rallied(id) {
                    self.operations.remove(i);
                    self.activation.replan();
                    return Some(Command::ReturnRaid { tribe: id });
                }
                if *phase != previous {
                    self.activation.replan();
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
                self.assign(v, target, &recruits, assault);
            }
            return Some(Command::MusterRaid {
                tribe: id,
                recruits,
            });
        }
        None
    }

    fn assign(
        &mut self,
        v: &PlayerView<'_>,
        target: ScoutReport,
        recruits: &[UnitId],
        assault: bool,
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
            phase: if assault {
                RaidPhase::Assemble
            } else {
                RaidPhase::Approach
            },
            units: recruits.to_vec(),
        });
        self.activation.replan();
    }

    /// Operation Move accepts the nearest unit's one-turn reach when
    /// approaching the objective. Rallies instead require the actual group.
    pub(super) fn check_arrivals(&mut self, v: &PlayerView<'_>, q: &mut SpatialQueries<'_>) {
        for op in &mut self.operations {
            let RaidCity {
                phase,
                units,
                target_plot,
                ..
            } = op
            else {
                continue;
            };
            if !matches!(phase, RaidPhase::Approach | RaidPhase::Assault) {
                continue;
            }
            let Some(lead) = units
                .iter()
                .filter_map(|&id| v.own_unit(id))
                .min_by_key(|u| v.distance(u.plot, *target_plot))
            else {
                continue;
            };
            if let Some(t) = lead.tribe.and_then(|id| v.own_tribe(id))
                && q.reach(lead.id, 1)
                    .iter()
                    .any(|a| a.can_stop && v.distance(a.plot, *target_plot) <= 2)
            {
                phase.arrive(t, v.turn());
            }
        }
    }

    fn recruits(&self, v: &PlayerView<'_>, id: TribeId, force: AttackForce) -> (Vec<UnitId>, bool) {
        let mut slots: [Vec<(UnitId, i16)>; 4] = Default::default();
        for (uid, u) in v.owned_units() {
            if u.tribe != Some(id)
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
