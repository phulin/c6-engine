//! XP2 Operation Defend Units and Operation Pillage.
//! Only pillage is city-scoped. Protection checks threats before wounds.
use super::*;
use crate::npc::RaidPhase;
use c6_core::MovementPoints;
use c6_sim::RaidOrder;
use c6_state::RememberedPlot;

impl NpcAiState {
    // Assault defense is concurrent with the entire operation. Raid
    // defense follows the attack and pillage nodes at the objective.
    pub(in crate::npc) fn protect_expedition(
        &mut self,
        v: &PlayerView<'_>,
        assault: bool,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        if v.player().kind != c6_state::PlayerKind::Barbarian {
            return None;
        }
        let mut danger = None;
        for (tribe, t) in v.own_tribes() {
            let Some(e) = t.expedition.as_ref().filter(|e| e.assault == assault) else {
                continue;
            };
            if let Some(cmd) = self.evacuate(v, t, e, q, &mut danger) {
                return Some(cmd);
            }
            for &unit in &e.members {
                let Some(u) = v.own_unit(unit) else { continue };
                if !self.activation.available(unit) || !t.protects_raider(v.turn(), u) {
                    continue;
                }
                let def = v.rules().unit(u.kind);
                // Stock barbarians do not earn promotions or embark.
                if def.bombard > 0 {
                    continue;
                }
                if def.domain == Domain::Sea && v.can_release_raider(tribe, unit) {
                    self.activation.replan();
                    return Some(Command::Raid(RaidOrder::ReleaseRaider { tribe, unit }));
                }
                if v.pillage_amount(unit).is_some_and(|amount| amount > 0) {
                    // The protection node doesn't finish a barbarian's
                    // moves after plunder. A subsequent order may still fit.
                    return Some(Command::Combat(CombatOrder::Pillage { unit }));
                }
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
        for op in &self.operations {
            let (city, units) = match op {
                RaidCity {
                    owner,
                    target_city,
                    phase,
                    units,
                    ..
                } if *owner == v.actor()
                    && phase.pillages()
                    && matches!(phase, RaidPhase::Siege) == siege =>
                {
                    (*target_city, units)
                }
                FreeCityAssault {
                    owner,
                    target_city,
                    units,
                    ..
                } if *owner == v.actor() && !siege => (*target_city, units),
                _ => continue,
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
                    || !self.activation.available(unit)
                    || best.is_some_and(|(p, _, _)| p <= u.plot)
                    || matches!(
                        targets
                            .orders
                            .get(unit.index())
                            .and_then(|&i| self.operations.get(i)),
                        Some(Scout { .. })
                    )
                    || v.visible_owning_city(u.plot) != Some(city)
                    || !pillage_target(v, targets, u)
                    || !v.can_pillage(unit)
                {
                    continue;
                }
                // A sea raider must first leave its current tile, and
                // then attempt a coastal raid against the original plot.
                let shift = if v.conducts_coastal_raids(unit) {
                    let Some(a) = q.reach(unit, 2).iter().find(|a| {
                        a.can_stop && !a.remaining.is_zero() && v.distance(u.plot, a.plot) == 1
                    }) else {
                        continue;
                    };
                    Some(a.plot)
                } else {
                    None
                };
                best = Some((u.plot, unit, shift));
            }
            if let Some((plot, unit, shift)) = best {
                if let Some(to) = shift {
                    if !v.can_step(unit, to) {
                        continue;
                    }
                    self.activation.coastal_follow_up = Some((unit, plot));
                    return Some(Command::Movement(MovementOrder::MoveUnit { unit, to }));
                }
                self.activation.done.push(unit);
                return Some(Command::Combat(CombatOrder::Pillage { unit }));
            }
        }
        None
    }
}

fn pillage_target(v: &PlayerView<'_>, targets: &Targets, u: &Unit) -> bool {
    let Some(m) = v.remembered_plot(u.plot) else {
        return false;
    };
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
        && !targets.enemies.iter().any(|e| {
            e.plot == u.plot && {
                let d = v.rules().unit(e.kind);
                d.flags.is_trader || d.class == c6_rules::UnitClass::Religious
            }
        })
}
