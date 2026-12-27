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
    FreeApproach,
    FreeAssault,
}

impl RaidPhase {
    pub(super) fn pillages(self) -> bool {
        matches!(self, Self::Pillage { .. } | Self::Siege)
    }

    pub(super) fn attacks_city(self, t: Option<&Tribe>) -> bool {
        matches!(self, Self::Siege)
            || matches!(self, Self::Pillage { .. })
                && t.and_then(|t| t.expedition.as_ref())
                    .is_some_and(Expedition::attacks_city)
    }

    pub(super) fn rallying(self) -> bool {
        matches!(self, Self::Return | Self::Assemble)
    }

    pub(super) fn current(t: &Tribe, e: &Expedition, v: &PlayerView<'_>) -> Self {
        match e.progress {
            ExpeditionProgress::Recruited if e.assault => Self::Assemble,
            ExpeditionProgress::Recruited => Self::Approach,
            ExpeditionProgress::Assembled => Self::Assault,
            ExpeditionProgress::AtTarget { .. } if e.assault => Self::Siege,
            ExpeditionProgress::Returning => Self::Return,
            ExpeditionProgress::AtTarget { .. } if t.raid_return_due(v.turn(), v.game_speed()) => {
                Self::Return
            }
            ExpeditionProgress::AtTarget { since } => Self::Pillage { since },
        }
    }
}

use super::{
    schedule::Job,
    tactics::{Progress, Targets},
};

impl MinorSeat {
    pub(super) fn tribe_command(
        &mut self,
        v: &PlayerView<'_>,
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Option<Command> {
        self.schedule.sync(v, &mut targets.jobs);
        self.captives
            .retain(|c| targets.jobs.contains(&Job::Escort(c.event)));
        // A destination can disappear after the pair has marched. Its
        // release is still needed even when both actors are processed.
        self.activation.completed.retain(|job| match job {
            Job::Escort(event) => self
                .captives
                .iter()
                .any(|c| c.event == *event && c.destination(v).is_some()),
            _ => targets.jobs.contains(job),
        });
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let cmd = self.run_jobs(v, &mut q, targets);
        *scratch = q.into_scratch(None);
        cmd
    }

    fn run_jobs(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        targets: &mut Targets,
    ) -> Option<Command> {
        let running = matches!(self.activation.progress, Progress::Tribe);
        if let Some(active) = self.activation.active
            && !targets.jobs.contains(&active)
        {
            self.activation.active = None;
            self.activation.replan();
        }
        // On a field change check exposed couriers before notification.
        // A locked assault retains its priority over those reports.
        if matches!(self.activation.active, Some(Job::Report(..))) {
            for &job in &targets.jobs {
                if let Job::Report(_, uid, _) = job
                    && v.own_unit(uid).is_some_and(|u| {
                        u.escort.is_none() && Tribe::vulnerable_scout(u) && !u.movement.is_zero()
                    })
                    && self.activation.available(uid)
                    && let Some(cmd) = self.protect_report(v, &[uid], q, &mut targets.influence)
                {
                    return Some(cmd);
                }
            }
        }
        loop {
            let job = self.activation.active.or_else(|| {
                targets
                    .jobs
                    .iter()
                    .copied()
                    .find(|job| !self.activation.completed.contains(job))
            });
            if job.is_none_or(|job| !job.assault()) {
                self.schedule.finish(&targets.jobs, true);
            }
            let Some(job) = job else {
                self.schedule.finish(&targets.jobs, false);
                return None;
            };
            self.activation.active = Some(job);
            if let Some(cmd) = self.job_command(v, q, targets, job, running) {
                return Some(cmd);
            }
            self.activation.completed.push(job);
            self.activation.active = None;
            if running {
                self.activation.replan();
            }
        }
    }

    fn job_command(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        targets: &mut Targets,
        job: Job,
        running: bool,
    ) -> Option<Command> {
        match job {
            Job::Escort(event) => return self.escort_captive(event, v, q, &mut targets.influence),
            Job::Report(id, scout, _) => {
                let t = v.own_tribe(id)?;
                let u = v.own_unit(scout)?;
                if u.escort.is_some() {
                    return Some(Command::Movement(MovementOrder::BreakEscort {
                        unit: scout,
                    }));
                }
                let vulnerable = Tribe::vulnerable_scout(u);
                if vulnerable
                    && !u.movement.is_zero()
                    && self.activation.available(scout)
                    && let Some(cmd) = self.protect_report(v, &[scout], q, &mut targets.influence)
                {
                    return Some(cmd);
                }
                if t.last_delivery != Some(v.turn())
                    && v.distance(u.plot, t.camp) <= 1
                    && (!vulnerable || targets.influence.get(q)[u.plot.index()] == 0)
                {
                    self.activation.replan();
                    return Some(Command::Raid(RaidOrder::DeliverScoutReport { scout }));
                }
                // During a courier's journey new sightings can enable a
                // field action. Only check it after higher teams have run.
                if running
                    && self.activation.movement().orders.is_some()
                    && !targets
                        .jobs
                        .iter()
                        .any(|job| job.army().is_some() && !self.activation.completed.contains(job))
                {
                    targets.observe(v);
                    if let Some(cmd) = self.next_shot(v, targets, q) {
                        return Some(cmd);
                    }
                }
            }
            Job::Expedition(id, _, assault) => {
                let t = v.own_tribe(id)?;
                let Some(e) = t.expedition.as_ref() else {
                    let target = t.raid_target(v.turn())?;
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
                };
                // An approach may itself satisfy the next movement
                // objective. Finish this node before advancing the tree.
                if running {
                    targets.observe(v);
                    if let Some(cmd) = self.fire(v, targets, q) {
                        return Some(cmd);
                    }
                }
                if assault
                    && let Some(cmd) = self.protect_teams(
                        v,
                        std::iter::once((id, t, e)),
                        q,
                        &mut targets.influence,
                    )
                {
                    return Some(cmd);
                }
                if let Some(cmd) = expedition_event(v, id, t, e) {
                    self.activation.replan();
                    return Some(cmd);
                }
                if !running {
                    return None;
                }
                if let Some(cmd) = self.team_action(v, targets, q, id, assault) {
                    return Some(cmd);
                }
                let phase = RaidPhase::current(t, e, v);
                if self.activation.movement().orders.is_none()
                    && (matches!(phase, RaidPhase::Approach | RaidPhase::Assault)
                        || t.can_finish_pillage(v.turn(), v.game_speed()))
                    && q.expedition_advance(id).is_some()
                {
                    self.activation.replan();
                    return Some(Command::Raid(RaidOrder::AdvanceExpedition { tribe: id }));
                }
            }
        }
        if !running {
            return None;
        }
        if self.activation.movement().orders.is_none() {
            self.activation.movement().orders = Some(Vec::new());
            self.plan_expeditions(v, q, &mut Vec::new(), &mut targets.influence);
            self.finish_batch();
        }
        self.next_move(v)
    }

    fn recruits(&self, v: &PlayerView<'_>, id: TribeId, force: AttackForce) -> Vec<UnitId> {
        let mut slots: [Vec<(UnitId, i16)>; 4] = Default::default();
        // A reporting scout is reserved even when it also matches a naval slot.
        let messenger = v
            .own_tribe(id)
            .filter(|t| t.report.is_some() || t.last_delivery == Some(v.turn()))
            .map(|t| t.scout);
        for (uid, u) in v.units_in_slot_order() {
            if Some(uid) == messenger
                || u.tribe != Some(id)
                || u.hp <= 0
                || !self.activation.available(uid)
                || u.acted_this_turn
                || v.own_barbarian_captures()
                    .any(|event| event.captor == uid || event.civilian == uid)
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

/// First eligible formation, rally or objective order for this expedition.
fn expedition_event(v: &PlayerView<'_>, id: TribeId, t: &Tribe, e: &Expedition) -> Option<Command> {
    let phase = RaidPhase::current(t, e, v);
    if phase == RaidPhase::Return && v.tribe_rallied(id) {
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
                        && !(t.scout == u.id && t.report.is_some())
                        && v.rules().unit(u.kind).recruit_tags.contains(tag)
                })
        };
        if let Some(charge) = candidates(RecruitTag::BatteringRam).next()
            && let Some(guard) =
                candidates(RecruitTag::Melee).find(|g| v.can_escort(g.id, charge.id))
        {
            return Some(Command::Movement(MovementOrder::Escort {
                guard: guard.id,
                charge: charge.id,
            }));
        }
    }
    if v.expedition_at_objective(id) {
        return Some(Command::Raid(RaidOrder::AdvanceExpedition { tribe: id }));
    }

    None
}
