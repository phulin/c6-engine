//! XP2 Operation Defend Units and Operation Pillage.
//! Only pillage is city-scoped. Protection checks threats before wounds.
use super::*;
use crate::npc::RaidPhase;
use c6_core::{MovementPoints, TribeId};
use c6_sim::state::RememberedPlot;
use c6_sim::state::{Expedition, Tribe};

impl MinorSeat {
    // Assault defense is concurrent with the entire operation. Raid
    // defense follows the attack and pillage nodes at the objective.
    pub(super) fn protect_raiders(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        danger: &mut Influence,
    ) -> Option<Command> {
        if v.player().kind != c6_sim::state::PlayerKind::Barbarian {
            return None;
        }
        let id = self.activation.active?.army()?;
        let teams = v
            .own_tribes()
            .filter(|(tribe, _)| *tribe == id)
            .filter_map(|(id, t)| Some((id, t, t.expedition.as_ref().filter(|e| !e.assault)?)));
        self.protect_teams(v, teams, q, danger)
    }

    pub(in crate::npc) fn protect_teams<'a>(
        &mut self,
        v: &PlayerView<'_>,
        teams: impl Iterator<Item = (TribeId, &'a Tribe, &'a Expedition)>,
        q: &mut SpatialQueries<'_>,
        danger: &mut Influence,
    ) -> Option<Command> {
        for (tribe, t, e) in teams {
            let mut recovery = None;
            for &unit in &e.members {
                let Some(u) = v.own_unit(unit) else { continue };
                if self.activation.done.contains(&unit)
                    || !t.defending_member(v.turn(), v.game_speed(), u)
                {
                    continue;
                }
                let def = v.rules().unit(u.kind);
                // Stock barbarians do not earn promotions or embark.
                if def.bombard > 0 {
                    continue;
                }
                // A later endangered unit outranks an earlier recovery.
                if self.activation.battle.endangered(tribe, unit)
                    && let Some(cmd) =
                        self.activation
                            .evacuate(v, u, e.target.plot, &self.operations, q, danger)
                {
                    return Some(cmd);
                }
                if recovery.is_some() || !t.protects_raider(v.turn(), v.game_speed(), u) {
                    continue;
                }
                if def.domain == Domain::Sea {
                    if !self.activation.done.contains(&unit)
                        && let Some(cmd) = self.activation.evacuate(
                            v,
                            u,
                            e.target.plot,
                            &self.operations,
                            q,
                            danger,
                        )
                    {
                        return Some(cmd);
                    }
                } else if v.pillage_amount(unit).is_some_and(|amount| amount > 0) {
                    // The protection node doesn't finish a barbarian's
                    // moves after plunder. A subsequent order may still fit.
                    recovery = Some(Command::Combat(CombatOrder::Pillage { unit }));
                }
            }
            if let Some(cmd) = recovery {
                return Some(cmd);
            }
        }
        None
    }

    pub(super) fn operation_pillage(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        siege: bool,
    ) -> Option<Command> {
        for op in TacticalOrder::groups(v, &self.operations) {
            if matches!(op, RaidCity { tribe, .. } if self.activation.active.and_then(|job| job.army()) != Some(tribe))
            {
                continue;
            }
            let free = matches!(op, FreeCityAssault { .. });
            if free && op.key() != self.activation.independent.active() {
                continue;
            }
            let (city, units) = match op {
                RaidCity {
                    target_city,
                    phase,
                    units,
                    ..
                } if (phase.pillages() || phase==RaidPhase::Return && units.first().and_then(|&id|v.own_unit(id)?.tribe).and_then(|id|v.own_tribe(id)).is_some_and(|t|t.raid_score<10 && t.expedition.as_ref().is_some_and(|e|matches!(e.progress,c6_sim::state::ExpeditionProgress::AtTarget{since} if v.turn()-since==11.max(v.game_speed().adjust(10) as u32))))) && matches!(phase, RaidPhase::Siege) == siege => {
                    (target_city, units)
                }
                CityAssault(f) if self.activation.assaults.owns(op) && f.locked() => {
                    (f.proposal.target, f.units.as_slice())
                }
                FreeCityAssault {
                    target_city,
                    units,
                    at_target: true,
                    ..
                } => (target_city, units),
                _ => continue,
            };
            // Only the first attack-branch pillage explicitly disables
            // improvements. The march and final nodes use both defaults.
            let district_only = if free {
                Some(!siege)
            } else {
                self.activation.assaults.district_only().then_some(true)
            };
            // Targets are recorded in ascending plot order. Only team
            // members standing on that plot can qualify. No map scan.
            let mut best = None;
            for &unit in units {
                let Some(u) = v.own_unit(unit) else { continue };
                let def = v.rules().unit(u.kind);
                if u.movement < MovementPoints::ONE
                    || def.bombard > 0
                    || u.escort.is_some()
                    || self.activation.done.contains(&unit)
                        && v.player().kind != c6_sim::state::PlayerKind::Barbarian
                    || best.as_ref().is_some_and(|(p, _, _)| *p <= u.plot)
                    || matches!(
                        TacticalOrder::for_unit(v, &self.operations, unit),
                        Some(Scout { .. })
                    )
                    || city.is_some() && !v.npc_local_city_match(city, u.plot)
                    || !pillage_target(v, targets, u, district_only)
                    || !v.can_pillage(unit)
                {
                    continue;
                }
                // A sea raider must first leave its current tile, and
                // then attempt a coastal raid against the original plot.
                let coastal = v.conducts_coastal_raids(unit);
                let Some(to) =
                    self.activation
                        .battle
                        .plans
                        .ring(v, u, u.plot, u32::from(coastal), true, 2)
                else {
                    continue;
                };
                if q.observed_stop(unit, to).is_none() || !v.tactical_stop(unit, to, false) {
                    continue;
                }
                let shift = if coastal {
                    let Some(cmd) = q
                        .ordered(unit, to, c6_sim::movement::search::MovementPolicy::MOVE)
                        .and_then(|path| movement(v, u, path))
                    else {
                        continue;
                    };
                    Some(cmd)
                } else {
                    None
                };
                best = Some((u.plot, unit, shift));
            }
            if let Some((plot, unit, shift)) = best {
                // OperationPillageCity processes its actor before the move,
                // even if the raid itself subsequently fails.
                self.activation.done.push(unit);
                if let Some(cmd) = shift {
                    self.activation
                        .queue(PendingStep::CoastalRaid { unit, plot });
                    return Some(cmd);
                }
                // OperationPillageCity ends movement on the target even
                // when a fast unit paid less than its remaining balance.
                self.activation.queue(PendingStep::FinishAt {
                    unit: PendingActor::for_unit(v, &self.operations, unit),
                    to: plot,
                });
                return Some(Command::Combat(CombatOrder::Pillage { unit }));
            }
        }
        None
    }
}

fn pillage_target(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    district_only: Option<bool>,
) -> bool {
    let Some(m) = v.remembered_plot(u.plot) else {
        return false;
    };
    // Free Cities Assault nodes 10 and 14 bracket the unit and city
    // attacks. The earlier pass is exclusively for districts.
    if district_only.is_some_and(|district| district != m.district_kind.is_some()) {
        return false;
    }
    if m.terrain.is_water() && v.rules().unit(u.kind).domain == Domain::Land {
        return false;
    }
    if m.district_kind.is_some() {
        let def = v.rules().district(m.district_kind);
        return def.specialty
            && m.navigation & RememberedPlot::DISTRICT_ACTIVE != 0
            && m.wonder.is_none();
    }
    // A trade or religious target suppresses the ordinary improvement
    // target at this location in the XP2 target list.
    m.improvement.is_some()
        && !m.improvement_pillaged
        && !targets.traders.contains(&u.plot)
        && !targets.enemies.iter().any(|e| {
            e.plot == u.plot && {
                let d = v.rules().unit(e.kind);
                d.class == c6_rules::UnitClass::Religious
            }
        })
}
