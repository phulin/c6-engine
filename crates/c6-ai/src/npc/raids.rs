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

/// Reuse storage across decisions, but never retain an answer between views.
/// Only the priority tiers above immediate orders need a work list.
#[derive(Debug, Default)]
pub(super) struct Interrupts {
    couriers: Vec<UnitId>,
    assaults: Vec<TribeId>,
}

enum Event {
    Issue(Command),
    Muster(TribeId, AttackForce),
}

impl MinorSeat {
    /// The initial tribal phase and in-flight reactions share one selector.
    /// A step can uncover an enemy or remove support for another team, so
    /// testing only the mover would miss legitimate interruptions.
    pub(super) fn tribe_command(
        &mut self,
        v: &PlayerView<'_>,
        scratch: &mut SpatialScratch,
        targets: &mut super::tactics::Targets,
    ) -> Option<Command> {
        let work = &mut targets.interrupts;
        work.couriers.clear();
        work.assaults.clear();
        let mut order = None;
        let mut assault = None;
        let mut queries = None;
        let danger = &mut targets.influence;
        for (id, t) in v.own_tribes() {
            if t.report.is_some()
                && let Some(u) = v.own_unit(t.scout).filter(|u| u.tribe == Some(id))
            {
                // Decode Trigger releases a reporting unit from a formation
                // before Protect Unit and Move Unit see it.
                if u.escort.is_some() {
                    order.get_or_insert(Event::Issue(Command::Movement(
                        MovementOrder::BreakEscort { unit: u.id },
                    )));
                } else if Tribe::vulnerable_scout(u)
                    && !u.movement.is_zero()
                    && self.activation.available(u.id)
                {
                    work.couriers.push(u.id);
                }
                if order.is_none()
                    && t.last_delivery != Some(v.turn())
                    && v.distance(u.plot, t.camp) <= 1
                    && (!Tribe::vulnerable_scout(u)
                        || danger.get(queries.get_or_insert_with(|| {
                            v.spatial_queries_with_scratch(std::mem::take(scratch))
                        }))[u.plot.index()]
                            == 0)
                {
                    order = Some(Event::Issue(Command::Raid(RaidOrder::DeliverScoutReport {
                        scout: u.id,
                    })));
                }
            }
            if let Some(e) = &t.expedition {
                if e.assault {
                    work.assaults.push(id);
                    if assault.is_none() {
                        assault = expedition_event(v, id, t, e).map(Event::Issue);
                    }
                } else if order.is_none() {
                    order = expedition_event(v, id, t, e).map(Event::Issue);
                    if order.is_none()
                        && t.can_finish_pillage(v.turn(), v.game_speed())
                        && queries
                            .get_or_insert_with(|| {
                                v.spatial_queries_with_scratch(std::mem::take(scratch))
                            })
                            .expedition_advance(id)
                            .is_some()
                    {
                        order = Some(Event::Issue(Command::Raid(RaidOrder::AdvanceExpedition {
                            tribe: id,
                        })));
                    }
                }
            } else if let Some(target) = t.raid_target(v.turn()) {
                let slot = if t.assembling_assault() {
                    &mut assault
                } else {
                    &mut order
                };
                if slot.is_some() {
                    continue;
                }
                let p = v.player();
                let force = t
                    .name
                    .kind
                    .force(target.difficulty, !t.assembling_assault())
                    .available(v.rules(), p.techs, p.civics);
                *slot = Some(Event::Muster(id, force));
            }
        }
        let captives = !self.captives.is_empty() || v.own_barbarian_captures().next().is_some();
        if queries.is_some() || captives || !work.couriers.is_empty() || !work.assaults.is_empty() {
            let mut q =
                queries.unwrap_or_else(|| v.spatial_queries_with_scratch(std::mem::take(scratch)));
            // Operation definitions give city assaults priority 4. Scout
            // reports, raids and capture teams all execute at priority 3.
            let teams = work.assaults.iter().filter_map(|&id| {
                let t = v.own_tribe(id)?;
                Some((id, t, t.expedition.as_ref()?))
            });
            let response = self.protect_teams(v, teams, &mut q, danger).or_else(|| {
                if assault.is_some() {
                    return None;
                }
                self.protect_report(v, &work.couriers, &mut q, danger)
                    .or_else(|| {
                        captives
                            .then(|| self.escort_captives(v, &mut q, danger))
                            .flatten()
                    })
            });
            *scratch = q.into_scratch(None);
            if response.is_some() {
                return response;
            }
        }
        // Escorted captives can consume a recruit before muster.
        let cmd = match assault.or(order)? {
            Event::Issue(cmd) => cmd,
            Event::Muster(tribe, force) => Command::Raid(RaidOrder::MusterRaid {
                tribe,
                recruits: self.recruits(v, tribe, force),
            }),
        };
        self.activation.replan();
        Some(cmd)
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
                    RaidPhase::current(t, e, v),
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
