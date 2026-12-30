use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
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

impl Dispatch<'_> {
    pub(in crate::engine) fn raid(
        self,
        actor: PlayerId,
        command: &RaidOrder,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let (r, s, rt) = (sim.rules(), &sim.state, &sim.runtime);
        match *command {
            RaidOrder::EndEscort { captor, civilian } => {
                if !(s
                    .players()
                    .get(actor)
                    .is_some_and(|p| p.kind == crate::state::PlayerKind::Barbarian)
                    && [captor, civilian]
                        .iter()
                        .all(|&id| s.units().get(id).is_some_and(|u| u.owner == actor))
                    && s.barbarian_captures()
                        .iter()
                        .any(|e| e.captor == captor && e.civilian == civilian)
                    && !s.escort_group(captor).members().any(|id| id == civilian))
                {
                    return Err("invalid captive escort".into());
                }
                self.edit(|_, w, _| w.release_barbarian_capture(civilian))
            }
            RaidOrder::ReleaseRaider { tribe, unit } => {
                if !crate::world::can_release_raider(r, s, actor, tribe, unit) {
                    return Err("unit cannot leave this expedition".into());
                }
                self.edit(|_, w, _| {
                    let turn = w.state().turn();
                    w.edit_tribe(tribe, |t| {
                        if let Some(e) = &mut t.expedition {
                            e.members.retain(|&u| u != unit);
                            if e.members.is_empty() {
                                t.expedition = None;
                                t.last_recruit = Some(turn);
                            }
                        }
                    })
                })
            }
            RaidOrder::ReserveFreeCityUnit { city, unit } => {
                if !crate::lifecycle::free_cities::can_mobilize(r, s, actor, city, &[unit]) {
                    return Err("invalid Free City recruit".into());
                }
                self.edit(|_, w, _| {
                    w.edit_city(city, |c| {
                        c.identity
                            .independent
                            .as_mut()
                            .unwrap()
                            .retaliation
                            .as_mut()
                            .unwrap()
                            .waiting = Some(unit)
                    })
                })
            }
            RaidOrder::MobilizeFreeCity { city, ref units } => {
                if !(units.len() >= 2
                    && crate::lifecycle::free_cities::can_mobilize(r, s, actor, city, units))
                {
                    return Err("invalid Free City retaliation".into());
                }
                self.edit(|_, w, _| {
                    let units = units.clone();
                    w.edit_city(city, |c| {
                        let raid = c
                            .identity
                            .independent
                            .as_mut()
                            .unwrap()
                            .retaliation
                            .as_mut()
                            .unwrap();
                        raid.waiting = None;
                        raid.members = Some(units);
                    })
                })
            }
            RaidOrder::AbandonScoutReport { scout } => {
                let id = movement::SpatialQueries::new(r, s, rt, actor)
                    .blocked_scout_report(scout)
                    .ok_or("scout report is not blocked")?;
                self.edit(|_, w, _| w.edit_tribe(id, |t| t.report = None))
            }
            RaidOrder::DeliverScoutReport { scout } => {
                let id = crate::world::barbarians::raids::delivery(s, actor, scout)
                    .filter(|id| {
                        let u = s.units().get(scout).expect("validated scout");
                        let mut queries = movement::SpatialQueries::new(r, s, rt, actor);
                        let camp = s.tribes()[id.index()].camp;
                        let distance = s.board().geometry().distance(u.plot, camp);
                        queries.blocked_scout_report(scout).is_none()
                            && (!crate::state::Tribe::protect_reporter(u, distance)
                                || queries.observed_influence()[u.plot.index()] == 0)
                    })
                    .ok_or("scout cannot report here")?;
                self.edit(|_, w, _| crate::world::barbarians::raids::deliver(w, id))
            }
            RaidOrder::AdvanceExpedition { tribe } => {
                let mut queries = movement::SpatialQueries::new(r, s, rt, actor);
                let progress = queries
                    .expedition_advance(tribe)
                    .ok_or("force has not reached its objective")?;
                self.edit(|_, w, _| {
                    w.edit_tribe(tribe, |t| {
                        if let Some(e) = &mut t.expedition {
                            e.progress = progress;
                        }
                    });
                })
            }
            RaidOrder::ReturnRaid { tribe } => {
                if s.tribes()
                    .get(tribe.index())
                    .is_some_and(|t| t.raid_return_due(s.turn(), s.game_speed()))
                    && crate::world::barbarians::raids::rallied(r, s, actor, tribe)
                {
                    self.edit(|_, w, _| crate::world::barbarians::raids::return_raid(w, tribe))
                } else {
                    Err("raid force has not returned".into())
                }
            }
            RaidOrder::MusterRaid {
                tribe,
                ref recruits,
            } => {
                let (needed, members) =
                    crate::world::barbarians::raids::muster(r, s, actor, tribe, recruits)
                        .ok_or("invalid raid recruitment")?;
                self.edit(|_, w, _| {
                    crate::world::barbarians::raids::recruit(w, tribe, needed, members)
                })
            }
        }
    }
}
