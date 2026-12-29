//! Standard barbarian reports and raid recruitment. Only the driver assigns
//! controllers. The simulator validates deliveries and reinforcement orders.
use super::{MinorSeat, TacticalOrder};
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
        self.schedule
            .sync(v, &mut targets.jobs, &mut self.activation.active);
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
            self.activation.marched.clear();
            self.activation.pending_march = None;
            self.activation.active = None;
            self.activation.recruit_detach.clear();
            self.activation.replan();
        }
        // On a field change check exposed couriers before notification.
        // A locked assault retains its priority over those reports.
        if matches!(self.activation.active, Some(Job::Report(..))) {
            for &job in &targets.jobs {
                if let Job::Report(id, uid, ..) = job
                    && let Some(t) = v.own_tribe(id)
                    && v.own_unit(uid).is_some_and(|u| {
                        u.escort.is_none()
                            && Tribe::protect_reporter(u, v.distance(u.plot, t.camp))
                            && !u.movement.is_zero()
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
            // A continuing operation keeps even its idle members. A
            // finished or destroyed operation instead leaves the unused
            // units free for subsequent controllers.
            if let Some(id) = job.army()
                && let Some(e) = v.own_tribe(id).and_then(|t| t.expedition.as_ref())
            {
                for &unit in &e.members {
                    if self.activation.available(unit) && assigned(v, id, unit) {
                        self.activation.done.push(unit);
                    }
                }
            }
            self.activation.recruit_detach.clear();
            self.activation.completed.push(job);
            self.activation.marched.clear();
            self.activation.pending_march = None;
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
            Job::Report(id, scout, ..) => {
                let t = v.own_tribe(id)?;
                let u = v.own_unit(scout)?;
                if u.escort.is_some() {
                    return Some(Command::Movement(MovementOrder::BreakEscort {
                        unit: scout,
                    }));
                }
                if q.blocked_scout_report(scout).is_some() {
                    // A sighting during Homeland creates a tree. Move Unit
                    // first tests its destination on the next tribe pass.
                    return running
                        .then_some(Command::Raid(RaidOrder::AbandonScoutReport { scout }));
                }
                let vulnerable = Tribe::protect_reporter(u, v.distance(u.plot, t.camp));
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
            Job::Expedition(id, _, assault, _) => {
                let t = v.own_tribe(id)?;
                let Some(e) = t.expedition.as_ref() else {
                    let target = t.raid_target(v.turn())?;
                    let p = v.player();
                    let force = t.name.kind.force(target.difficulty, !assault).available(
                        v.rules(),
                        p.techs,
                        p.civics,
                    );
                    let recruits = self.recruits(v, id, force, assault);
                    // RecruitUnits assigns the winners in evaluator order,
                    // before GetMyUnits gathers the team in local slot order.
                    // A partial bid has no controller and breaks no links.
                    if recruits.len() == force.slots.iter().map(|s| usize::from(s.1)).sum::<usize>()
                    {
                        self.activation.recruit_detach = recruits
                            .iter()
                            .rev()
                            .copied()
                            .filter(|&unit| v.own_unit(unit).is_some_and(|u| u.escort.is_some()))
                            .collect();
                    }
                    self.activation.replan();
                    return Some(Command::Raid(RaidOrder::MusterRaid {
                        tribe: id,
                        recruits,
                    }));
                };
                while let Some(unit) = self.activation.recruit_detach.pop() {
                    if !assigned(v, id, unit) {
                        continue;
                    }
                    if v.formation_members(unit)
                        .into_iter()
                        .flatten()
                        .any(|other| {
                            other != unit
                                && !self.activation.recruit_detach.contains(&other)
                                && matches!(
                                    TacticalOrder::for_unit(v, &self.operations, other),
                                    Some(
                                        TacticalOrder::RaidCity { .. }
                                            | TacticalOrder::EscortCaptive { .. }
                                            | TacticalOrder::Scout {
                                                report: Some(_),
                                                ..
                                            }
                                    )
                                )
                        })
                    {
                        return Some(Command::Movement(MovementOrder::BreakEscort { unit }));
                    }
                }
                // Resolve the previous node before the newly unlocked
                // attack or return pass can consume the team's movement.
                if self.activation.pending_march.is_some() {
                    if let Some(cmd) = self.continue_march(v, q, targets) {
                        return Some(cmd);
                    }
                    self.activation.marched.clear();
                    self.activation.pending_march = None;
                    self.activation.replan();
                }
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
                let phase = RaidPhase::current(t, e, v);
                let mut ready = true;
                // Nodes 15 and 19-21 precede the march and siege
                // rendezvous. The assembly node has no attack pass.
                if running
                    && matches!(phase, RaidPhase::Assault | RaidPhase::Siege)
                    && let Some(cmd) = self.assault_attacks(v, targets, q, id)
                {
                    return Some(cmd);
                }
                if assault {
                    let (formed, cmd) = self.raid_formation(v, q, id);
                    if cmd.is_some() {
                        return cmd;
                    }
                    ready = formed;
                }
                // Raid City visits Attack Units before Operation Move
                // on both the outbound (10,11) and return (23,24) legs.
                // An entry can transfer the last member to an escort,
                // so even an already rallied army must finish this pass.
                if running && let Some(cmd) = self.team_action(v, targets, q, assault) {
                    return Some(cmd);
                }
                if ready && let Some(cmd) = expedition_event(v, id, t, e) {
                    if let Some(cancel) = clear_orders(v, id, e) {
                        return Some(cancel);
                    }
                    self.activation.replan();
                    return Some(cmd);
                }
                if !running {
                    return None;
                }
                if self.activation.movement().orders.is_none()
                    && let Some(cancel) = clear_orders(v, id, e)
                {
                    return Some(cancel);
                }
                if ready
                    && self.activation.movement().orders.is_none()
                    && (matches!(phase, RaidPhase::Approach | RaidPhase::Assault)
                        || t.can_finish_pillage(v.turn(), v.game_speed()))
                    && q.expedition_advance(id).is_some()
                {
                    self.activation.replan();
                    // Update succeeds on projected reach, but Execute
                    // only skips travel for an army already in position.
                    // Preserve this node across the progress command.
                    self.activation.pending_march = Some(phase);
                    return Some(Command::Raid(RaidOrder::AdvanceExpedition { tribe: id }));
                }
                if matches!(phase, RaidPhase::Approach | RaidPhase::Assault) {
                    return self.continue_march(v, q, targets);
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

    fn continue_march(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        targets: &mut Targets,
    ) -> Option<Command> {
        loop {
            if let Some(cmd) = self.next_move(v) {
                return Some(cmd);
            }
            self.activation.movement().orders = Some(Vec::new());
            self.plan_expeditions(v, q, &mut Vec::new(), &mut targets.influence);
            self.finish_batch();
            if self.activation.movement().orders.as_ref()?.is_empty() {
                return None;
            }
        }
    }

    fn recruits(
        &self,
        v: &PlayerView<'_>,
        id: TribeId,
        force: AttackForce,
        assault: bool,
    ) -> Vec<UnitId> {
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
                    .any(|event| event.blocks_recruitment(uid, assault))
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
    if v.expedition_at_objective(id) {
        return Some(Command::Raid(RaidOrder::AdvanceExpedition { tribe: id }));
    }

    None
}

fn assigned(v: &PlayerView<'_>, id: TribeId, unit: UnitId) -> bool {
    matches!(TacticalOrder::for_unit(v, &[], unit), Some(TacticalOrder::RaidCity { tribe, .. }) if tribe == id)
}

// Operation Move clears old requests even on a successful position
// test. A sighting may have reassigned a scout in the meantime.
fn clear_orders(v: &PlayerView<'_>, id: TribeId, e: &Expedition) -> Option<Command> {
    e.members
        .iter()
        .copied()
        .find(|&unit| v.can_cancel(unit) && assigned(v, id, unit))
        .map(|unit| Command::Movement(MovementOrder::Cancel { unit }))
}
