use crate::engine::{CommandError, Simulator};
use crate::movement;
use c6_core::{PlayerId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RaidOrder {
    DeliverScoutReport {
        scout: UnitId,
    },
    AdvanceExpedition {
        tribe: c6_core::TribeId,
    },
    ReturnRaid {
        tribe: c6_core::TribeId,
    },
    MusterRaid {
        tribe: c6_core::TribeId,
        recruits: Vec<UnitId>,
    },
}

pub(in crate::engine) enum Plan {
    DeliverScoutReport(c6_core::TribeId),
    AdvanceExpedition(c6_core::TribeId, c6_state::ExpeditionProgress),
    ReturnRaid(c6_core::TribeId),
    MusterRaid(c6_core::TribeId, [u8; 4], Vec<UnitId>),
}

impl Simulator {
    pub(in crate::engine) fn prepare_raid(
        &self,
        actor: PlayerId,
        command: &RaidOrder,
    ) -> Result<Plan, CommandError> {
        match command {
            RaidOrder::DeliverScoutReport { scout } => {
                crate::world::barbarians::raids::delivery(&self.state, actor, *scout)
                    .map(Plan::DeliverScoutReport)
                    .ok_or_else(|| CommandError::Rule("scout cannot report here".into()))
            }
            RaidOrder::AdvanceExpedition { tribe } => {
                let mut queries =
                    movement::SpatialQueries::new(&self.rules, &self.state, &self.runtime, actor);
                queries
                    .expedition_advance(*tribe)
                    .map(|progress| Plan::AdvanceExpedition(*tribe, progress))
                    .ok_or_else(|| CommandError::Rule("force has not reached its objective".into()))
            }
            RaidOrder::ReturnRaid { tribe } => {
                if self
                    .state
                    .tribes()
                    .get(tribe.index())
                    .is_some_and(|t| t.raid_return_due(self.state.turn()))
                    && crate::world::barbarians::raids::rallied(&self.state, actor, *tribe)
                {
                    Ok(Plan::ReturnRaid(*tribe))
                } else {
                    Err(CommandError::Rule("raid force has not returned".into()))
                }
            }
            RaidOrder::MusterRaid { tribe, recruits } => crate::world::barbarians::raids::deficits(
                &self.rules,
                &self.state,
                actor,
                *tribe,
                recruits,
            )
            .map(|needed| {
                Plan::MusterRaid(
                    *tribe,
                    needed,
                    if needed == [0; 4] {
                        recruits.clone()
                    } else {
                        Vec::new()
                    },
                )
            })
            .ok_or_else(|| CommandError::Rule("invalid raid recruitment".into())),
        }
    }

    pub(in crate::engine) fn apply_raid(&mut self, plan: Plan) {
        match plan {
            Plan::DeliverScoutReport(id) => crate::world::barbarians::raids::deliver(
                &mut self.state.world_mut(&mut self.deltas),
                id,
            ),
            Plan::AdvanceExpedition(id, progress) => {
                self.state.world_mut(&mut self.deltas).edit_tribe(id, |t| {
                    if let Some(e) = &mut t.expedition {
                        e.progress = progress;
                    }
                });
            }
            Plan::ReturnRaid(id) => crate::world::barbarians::raids::return_raid(
                &mut self.state.world_mut(&mut self.deltas),
                id,
            ),
            Plan::MusterRaid(id, needed, members) => crate::world::barbarians::raids::recruit(
                &mut self.state.world_mut(&mut self.deltas),
                id,
                needed,
                members,
            ),
        }
    }
}
