use crate::engine::{CommandError, Simulator};
use crate::movement;
use c6_core::{CityId, PlayerId, UnitId};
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
    ReserveFreeCityUnit {
        city: CityId,
        unit: UnitId,
    },
    MobilizeFreeCity {
        city: CityId,
        units: Vec<UnitId>,
    },
    ReleaseRaider {
        tribe: c6_core::TribeId,
        unit: UnitId,
    },
    /// Close a completed or abandoned escort without changing ownership.
    EndEscort {
        captor: UnitId,
        civilian: UnitId,
    },
    /// Release the messenger if the camp cannot be selected as its destination.
    AbandonScoutReport {
        scout: UnitId,
    },
}

pub(in crate::engine) enum Plan {
    EndEscort(UnitId),
    ReleaseRaider(c6_core::TribeId, UnitId),
    DeliverScoutReport(c6_core::TribeId),
    AbandonScoutReport(c6_core::TribeId),
    AdvanceExpedition(c6_core::TribeId, c6_state::ExpeditionProgress),
    ReturnRaid(c6_core::TribeId),
    MusterRaid(c6_core::TribeId, [u8; 4], Vec<UnitId>),
    Mobilize(CityId, Vec<UnitId>),
}

impl Simulator {
    pub(in crate::engine) fn prepare_raid(
        &self,
        actor: PlayerId,
        command: &RaidOrder,
    ) -> Result<Plan, CommandError> {
        match command {
            RaidOrder::EndEscort { captor, civilian } => {
                let s = &self.state;
                (s.players()
                    .get(actor)
                    .is_some_and(|p| p.kind == c6_state::PlayerKind::Barbarian)
                    && [captor, civilian]
                        .iter()
                        .all(|&&id| s.units().get(id).is_some_and(|u| u.owner == actor))
                    && s.barbarian_captures()
                        .iter()
                        .any(|e| e.captor == *captor && e.civilian == *civilian)
                    && !s.escort_group(*captor).members().any(|id| id == *civilian))
                .then_some(Plan::EndEscort(*civilian))
                .ok_or_else(|| CommandError::Rule("invalid captive escort".into()))
            }
            RaidOrder::ReleaseRaider { tribe, unit } => {
                crate::world::can_release_raider(&self.rules, &self.state, actor, *tribe, *unit)
                    .then_some(Plan::ReleaseRaider(*tribe, *unit))
                    .ok_or_else(|| CommandError::Rule("unit cannot leave this expedition".into()))
            }
            RaidOrder::ReserveFreeCityUnit { city, unit } => {
                crate::lifecycle::free_cities::can_mobilize(
                    &self.rules,
                    &self.state,
                    actor,
                    *city,
                    &[*unit],
                )
                .then(|| Plan::Mobilize(*city, vec![*unit]))
                .ok_or_else(|| CommandError::Rule("invalid Free City recruit".into()))
            }
            RaidOrder::MobilizeFreeCity { city, units } => (units.len() >= 2
                && crate::lifecycle::free_cities::can_mobilize(
                    &self.rules,
                    &self.state,
                    actor,
                    *city,
                    units,
                ))
            .then(|| Plan::Mobilize(*city, units.clone()))
            .ok_or_else(|| CommandError::Rule("invalid Free City retaliation".into())),
            RaidOrder::AbandonScoutReport { scout } => {
                movement::SpatialQueries::new(&self.rules, &self.state, &self.runtime, actor)
                    .blocked_scout_report(*scout)
                    .map(Plan::AbandonScoutReport)
                    .ok_or_else(|| CommandError::Rule("scout report is not blocked".into()))
            }
            RaidOrder::DeliverScoutReport { scout } => {
                crate::world::barbarians::raids::delivery(&self.state, actor, *scout)
                    .filter(|id| {
                        let u = self.state.units().get(*scout).expect("validated scout");
                        let mut queries = movement::SpatialQueries::new(
                            &self.rules,
                            &self.state,
                            &self.runtime,
                            actor,
                        );
                        let camp = self.state.tribes()[id.index()].camp;
                        let distance = self.state.board().geometry().distance(u.plot, camp);
                        queries.blocked_scout_report(*scout).is_none()
                            && (!c6_state::Tribe::protect_reporter(u, distance)
                                || queries.observed_influence()[u.plot.index()] == 0)
                    })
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
                    .is_some_and(|t| t.raid_return_due(self.state.turn(), self.state.game_speed()))
                    && crate::world::barbarians::raids::rallied(
                        &self.rules,
                        &self.state,
                        actor,
                        *tribe,
                    )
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
                        // BarbarianRecruiter chooses by role and damage. GetMyUnits
                        // then enumerates the winners in the player's unit order.
                        self.state
                            .players()
                            .get(actor)
                            .unwrap()
                            .units_in_slot_order()
                            .filter(|id| recruits.contains(id))
                            .collect()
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
            Plan::EndEscort(civilian) => self
                .state
                .world_mut(&mut self.deltas)
                .release_barbarian_capture(civilian),
            Plan::ReleaseRaider(id, unit) => {
                let turn = self.state.turn();
                self.state.world_mut(&mut self.deltas).edit_tribe(id, |t| {
                    if let Some(e) = &mut t.expedition {
                        e.members.retain(|&u| u != unit);
                        if e.members.is_empty() {
                            t.expedition = None;
                            t.last_recruit = Some(turn);
                        }
                    }
                })
            }
            Plan::Mobilize(city, units) => {
                self.state.world_mut(&mut self.deltas).edit_city(city, |c| {
                    let raid = c
                        .identity
                        .independent
                        .as_mut()
                        .unwrap()
                        .retaliation
                        .as_mut()
                        .unwrap();
                    if let [unit] = units[..] {
                        raid.waiting = Some(unit);
                    } else {
                        raid.waiting = None;
                        raid.members = Some(units);
                    }
                })
            }
            Plan::AbandonScoutReport(id) => self
                .state
                .world_mut(&mut self.deltas)
                .edit_tribe(id, |t| t.report = None),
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
