use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::movement;
use c6_core::{CityId, UnitId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RaidOrder {
    ReleaseShip {
        unit: UnitId,
    },
    ReturnScout {
        scout: UnitId,
    },
    DeliverScoutReport {
        scout: UnitId,
    },
    GroupAssault {
        tribe: c6_core::TribeId,
    },
    EndRetaliation {
        city: CityId,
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
    MobilizeFreeCity {
        city: CityId,
        units: Vec<UnitId>,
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
    pub(in crate::engine) fn raid(self, command: &RaidOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        let s = self.state();

        match *command {
            RaidOrder::ReleaseShip { unit } => {
                let u = s
                    .units()
                    .get(unit)
                    .filter(|u| {
                        u.owner == actor && s.rules().unit(u.kind).domain == c6_rules::Domain::Sea
                    })
                    .ok_or("not an owned ship")?;
                let tribe = u
                    .tribe
                    .filter(|id| {
                        s.tribes().get(id.index()).is_some_and(|t| {
                            t.expedition
                                .as_ref()
                                .is_some_and(|e| !e.assault && e.members.contains(&unit))
                                && t.protects_raider(s.turn(), s.game_speed(), u)
                        })
                    })
                    .ok_or("ship is not recovering from a raid")?;
                let turn = s.turn();
                if let Some(w) = &mut self.world() {
                    w.remove_tribe_expedition_member(tribe, unit, turn);
                }
                Ok(())
            }

            RaidOrder::EndEscort { captor, civilian } => {
                if !(s
                    .players()
                    .get(actor)
                    .is_some_and(|p| p.kind == crate::state::PlayerKind::Barbarian)
                    && [captor, civilian]
                        .iter()
                        .all(|&id| s.units().get(id).is_some_and(|u| u.owner == actor))
                    && s.barbarian_captures().iter().any(|e| {
                        e.captor == captor
                            && e.civilian == civilian
                            && e.destination.is_none_or(|p| {
                                !s.board().has_camp(p) || s.units().get(civilian).unwrap().plot == p
                            })
                    })
                    && !s.escort_group(captor).members().any(|id| id == civilian))
                {
                    return Err("invalid captive escort".into());
                }
                if let Some(w) = &mut self.world() {
                    w.release_barbarian_capture(civilian);
                }
                Ok(())
            }
            RaidOrder::MobilizeFreeCity { city, ref units } => {
                if !crate::lifecycle::free_cities::can_mobilize(s, actor, city, units) {
                    return Err("invalid Free City retaliation".into());
                }
                if let Some(w) = &mut self.world() {
                    w.set_city_independent_retaliation_members(city, units.clone());
                }
                Ok(())
            }
            RaidOrder::ReturnScout { scout } => {
                let id = s
                    .units()
                    .get(scout)
                    .filter(|u| u.owner == actor)
                    .and_then(|u| u.tribe)
                    .filter(|id| {
                        let t = &s.tribes()[id.index()];
                        t.scout == scout && t.report.is_some() && !t.returning
                    })
                    .ok_or("no pending scout return")?;
                if let Some(w) = &mut self.world() {
                    w.start_scout_return(id);
                }
                Ok(())
            }
            RaidOrder::AbandonScoutReport { scout } => {
                let id = movement::SpatialQueries::new(s, actor)
                    .blocked_scout_report(scout)
                    .ok_or("scout report is not blocked")?;
                if let Some(w) = &mut self.world() {
                    w.set_tribe_report(id, None);
                }
                Ok(())
            }
            RaidOrder::DeliverScoutReport { scout } => {
                let id = crate::world::barbarians::raids::delivery(s, actor, scout)
                    .filter(|id| {
                        let u = s.units().get(scout).expect("validated scout");
                        let mut queries = movement::SpatialQueries::new(s, actor);
                        let camp = s.tribes()[id.index()].camp;
                        let distance = s.board().geometry().distance(u.plot, camp);
                        queries.blocked_scout_report(scout).is_none()
                            && (!crate::state::Tribe::protect_reporter(u, distance)
                                || queries.observed_influence()[u.plot.index()] == 0)
                    })
                    .ok_or("scout cannot report here")?;
                if let Some(w) = &mut self.world() {
                    crate::world::barbarians::raids::deliver(w, id);
                }
                Ok(())
            }
            RaidOrder::EndRetaliation { city } => {
                if !s
                    .cities()
                    .get(city)
                    .filter(|c| c.owner == actor)
                    .and_then(|c| c.identity.independent.as_ref()?.retaliation.as_ref())
                    .is_some_and(|r| r.deployed && !r.cancelled)
                {
                    return Err("no deployed retaliation".into());
                }
                if let Some(w) = &mut self.world() {
                    w.clear_city_independent_retaliation(city);
                }
                Ok(())
            }
            RaidOrder::GroupAssault { tribe } => {
                if !s
                    .players()
                    .get(actor)
                    .is_some_and(|p| p.kind == crate::state::PlayerKind::Barbarian)
                    || !s
                        .tribes()
                        .get(tribe.index())
                        .and_then(|t| t.expedition.as_ref())
                        .is_some_and(|e| {
                            e.progress == crate::state::ExpeditionProgress::Assembled
                                && !e.recruits.is_empty()
                        })
                {
                    return Err("no assault recruits".into());
                }
                if let Some(w) = &mut self.world() {
                    w.group_assault(tribe);
                }
                Ok(())
            }
            RaidOrder::AdvanceExpedition { tribe } => {
                let mut queries = movement::SpatialQueries::new(s, actor);
                let progress = queries
                    .expedition_advance(tribe)
                    .ok_or("force has not reached its objective")?;
                if let Some(w) = &mut self.world() {
                    w.set_tribe_expedition_progress(tribe, progress);
                }
                Ok(())
            }
            RaidOrder::ReturnRaid { tribe } => {
                if s.tribes()
                    .get(tribe.index())
                    .is_some_and(|t| t.raid_return_due(s.turn(), s.game_speed()))
                    && crate::world::barbarians::raids::rallied(s, actor, tribe)
                {
                    if let Some(w) = &mut self.world() {
                        crate::world::barbarians::raids::return_raid(w, tribe);
                    }
                    Ok(())
                } else {
                    Err("raid force has not returned".into())
                }
            }
            RaidOrder::MusterRaid {
                tribe,
                ref recruits,
            } => {
                let (needed, members) =
                    crate::world::barbarians::raids::muster(s, actor, tribe, recruits)
                        .ok_or("invalid raid recruitment")?;
                if let Some(w) = &mut self.world() {
                    crate::world::barbarians::raids::recruit(w, tribe, needed, members);
                }
                Ok(())
            }
        }
    }
}
