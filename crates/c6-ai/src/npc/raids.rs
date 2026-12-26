//! Standard barbarian reports and raid recruitment. Only the driver assigns
//! controllers. The simulator validates deliveries and reinforcement orders.
use super::MinorSeat;
use c6_core::{TribeId, UnitId};
use c6_rules::barbarians::AttackForce;
use c6_sim::{
    Command,
    movement::{SpatialQueries, SpatialScratch},
};
use c6_sim::{MovementOrder, RaidOrder};
use c6_state::{Expedition, ExpeditionProgress, Tribe};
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

    pub(super) fn current(t: &Tribe, e: &Expedition, turn: u32) -> Self {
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

impl MinorSeat {
    pub(super) fn tribe_command(
        &mut self,
        v: &PlayerView<'_>,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if let Some(cmd) = self.protect_report(v, scratch) {
            return Some(cmd);
        }
        if let Some(cmd) = self.escort_captives(v, scratch) {
            return Some(cmd);
        }
        if v.own_tribes()
            .any(|(_, t)| t.expedition.as_ref().is_some_and(|e| e.assault))
        {
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            let cmd = self.protect_expedition(v, true, &mut q);
            *scratch = q.into_scratch(None);
            if let Some(cmd) = cmd {
                return Some(cmd);
            }
        }
        for (id, t) in v.own_tribes() {
            if let Some(u) = v.own_unit(t.scout).filter(|u| u.tribe == Some(id)) {
                if t.report.is_some() && v.distance(u.plot, t.camp) <= 1 {
                    self.activation.replan();
                    return Some(Command::Raid(RaidOrder::DeliverScoutReport { scout: u.id }));
                }
            }
            if let Some(e) = &t.expedition {
                let phase = RaidPhase::current(t, e, v.turn());
                if phase == RaidPhase::Return && v.tribe_rallied(id) {
                    self.activation.replan();
                    return Some(Command::Raid(RaidOrder::ReturnRaid { tribe: id }));
                }
                // Make Formation runs at the rally, on the march and
                // under siege. Its stock melee partner joins the ram.
                if e.assault {
                    use c6_rules::barbarians::RecruitTag;
                    let candidates = |tag| {
                        e.members
                            .iter()
                            .filter_map(|&uid| v.own_unit(uid))
                            .filter(move |u| {
                                u.escort.is_none()
                                    && v.rules().unit(u.kind).recruit_tags.contains(tag)
                            })
                    };
                    if let Some(charge) = candidates(RecruitTag::BatteringRam).next()
                        && let Some(guard) =
                            candidates(RecruitTag::Melee).find(|g| v.can_escort(g.id, charge.id))
                    {
                        self.activation.replan();
                        return Some(Command::Movement(MovementOrder::Escort {
                            guard: guard.id,
                            charge: charge.id,
                        }));
                    }
                }
                if v.expedition_at_objective(id) {
                    self.activation.replan();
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
            let recruits = self.recruits(v, id, force);
            self.activation.replan();
            return Some(Command::Raid(RaidOrder::MusterRaid {
                tribe: id,
                recruits,
            }));
        }
        None
    }

    /// Only probe one-turn reach when a new movement batch is needed.
    pub(super) fn arrival_command(
        &self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        for (tribe, t) in v.own_tribes() {
            if let Some(e) = t.expedition.as_ref()
                && matches!(
                    RaidPhase::current(t, e, v.turn()),
                    RaidPhase::Approach | RaidPhase::Assault
                )
                && q.expedition_advance(tribe).is_some()
            {
                return Some(Command::Raid(RaidOrder::AdvanceExpedition { tribe }));
            }
        }
        None
    }

    fn recruits(&self, v: &PlayerView<'_>, id: TribeId, force: AttackForce) -> Vec<UnitId> {
        let mut slots: [Vec<(UnitId, i16)>; 4] = Default::default();
        // A reporting scout is reserved even when it also matches a naval slot.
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
            // XP2 replaces the first weaker member, not necessarily the
            // most damaged one. Equal health preserves roster order.
            let row = &mut slots[i];
            if row.len() < usize::from(force.slots[i].1) {
                row.push((uid, u.hp));
            } else if let Some(old) = row.iter_mut().find(|(_, hp)| *hp < u.hp) {
                *old = (uid, u.hp);
            }
        }
        slots.into_iter().flatten().map(|(uid, _)| uid).collect()
    }
}
