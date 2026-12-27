//! Return reports to the camp and move the operation's own roster as a team.
use super::*;
use crate::npc::RaidPhase;
use c6_rules::barbarians::RecruitTag;

impl RaidPhase {
    /// Operation Move's InterUnitDistance clamps a solo unit's weapon range.
    fn spacing(self) -> u32 {
        match self {
            Self::Approach => 0,
            Self::Pillage { .. } | Self::FreeAssault => 1,
            Self::Return => 4,
            Self::Assemble | Self::Assault | Self::Siege | Self::FreeApproach => 2,
        }
    }
    fn assault(self) -> bool {
        matches!(self, Self::Assemble | Self::Assault | Self::Siege)
    }
}

fn available(v: &PlayerView<'_>, u: &Unit, tag: RecruitTag) -> bool {
    u.escort.is_none() && v.rules().unit(u.kind).recruit_tags.contains(tag)
}

/// Only the stock melee tribe's assault has a siege support slot. The
/// formation meets on the support's tile. Equal arrival times prefer
/// fewer moves left on the escort (OperationTeam::MatchUnitsForFormation).
fn rendezvous(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    members: &[UnitId],
) -> Option<(UnitId, UnitId)> {
    let support = members
        .iter()
        .filter_map(|&id| v.own_unit(id))
        .find(|u| available(v, u, RecruitTag::BatteringRam))?;
    let escort = members
        .iter()
        .filter_map(|&id| v.own_unit(id))
        .filter(|u| available(v, u, RecruitTag::Melee))
        .filter_map(|u| {
            if u.plot == support.plot {
                return Some((0, 0, u.id));
            }
            let a = q
                .reach(u.id, 2)
                .iter()
                .find(|a| a.plot == support.plot && a.can_stop)?;
            Some((a.turn + 1, a.remaining.q8(), u.id))
        })
        .min_by_key(|&(turn, moves, _)| (turn, moves))?;
    Some((escort.2, support.id))
}

impl MinorSeat {
    pub(super) fn plan_expeditions(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        reserved: &mut Vec<PlotId>,
    ) {
        for (id, t) in v.own_tribes() {
            if t.report.is_none() || !t.alive {
                continue;
            }
            let Some(u) = v.own_unit(t.scout).filter(|u| u.tribe == Some(id)) else {
                continue;
            };
            if u.movement.is_zero() || !self.activation.available(u.id) {
                continue;
            }
            // Barbarian Found City allows danger and requests the
            // first reachable location on the exact one-hex ring.
            let target = t.camp;
            let goal = q
                .reach(u.id, 1)
                .iter()
                .find(|a| {
                    a.can_stop && v.distance(a.plot, target) == 1 && !reserved.contains(&a.plot)
                })
                .map(|a| a.plot)
                .or_else(|| approach(&mut self.routes, v, q, u, target, reserved));
            if let Some(to) = goal {
                self.activation.queue_path(v, q, u, to, reserved);
            }
        }
        for order in TacticalOrder::groups(v, &self.operations) {
            let (phase, goal, units) = match order {
                FreeCityAssault {
                    units,
                    home_city,
                    target_plot,
                    at_target,
                    ..
                } => {
                    // The Free Cities tree leaves Move To unset in both
                    // nodes. Update tests the target, but Execute defaults
                    // to the rally point (the independent city).
                    if units
                        .iter()
                        .filter_map(|&id| v.own_unit(id))
                        .any(|u| v.distance(u.plot, target_plot) <= 2)
                    {
                        continue;
                    }
                    let Some(home) = v.own_city(home_city) else {
                        continue;
                    };
                    (
                        if at_target {
                            RaidPhase::FreeAssault
                        } else {
                            RaidPhase::FreeApproach
                        },
                        home.plot,
                        units,
                    )
                }
                RaidCity {
                    units,
                    tribe,
                    target_plot,
                    phase,
                    ..
                } => {
                    let goal = if phase.rallying() {
                        v.own_tribe(tribe).unwrap().camp
                    } else {
                        target_plot
                    };
                    (phase, goal, units)
                }
                _ => continue,
            };
            self.activation
                .plan_expedition(&mut self.routes, v, q, reserved, units, phase, goal);
        }
    }
}

impl Activation {
    fn plan_expedition(
        &mut self,
        routes: &mut routes::Routes,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        reserved: &mut Vec<PlotId>,
        members: &[UnitId],
        phase: RaidPhase,
        goal: PlotId,
    ) {
        let pair = if phase.assault() {
            rendezvous(v, q, members)
        } else {
            None
        };
        let mut units = members
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .collect::<Vec<_>>();
        // Ties preserve the recruiter's melee, ranged, siege, support order.
        units.sort_by_key(|u| v.distance(u.plot, goal));
        // Raid City, node 21. Once the closest unit has closed to three
        // hexes, Operation Move yields to attacks and on-site pillage.
        let in_position = units.first().is_some_and(|u| match phase {
            RaidPhase::Pillage { .. } => v.distance(u.plot, goal) <= 3,
            _ => false,
        });
        for u in units {
            if matches!(
                TacticalOrder::for_unit(v, &[], u.id),
                Some(Scout {
                    report: Some(_),
                    ..
                })
            ) || u.movement.is_zero()
                || !self.available(u.id)
                || u.escort.is_some() && !v.rules().unit(u.kind).is_combat()
            {
                continue;
            }
            if let Some((guard, charge)) = pair {
                if u.id == charge {
                    continue;
                }
                if u.id == guard {
                    let to = v.own_unit(charge).unwrap().plot;
                    if to != u.plot && routes.path(q, u, Some(to)).is_some() {
                        self.queue_path(v, q, u, to, reserved);
                    }
                    continue;
                }
            }
            let def = v.rules().unit(u.kind);
            if in_position {
                continue;
            }
            let range = if u.escort.is_some() {
                0
            } else {
                [AttackMode::Ranged, AttackMode::Bombard]
                    .into_iter()
                    .find_map(|mode| v.attack_range(u.id, mode))
                    .unwrap_or(0)
                    .min(phase.spacing())
            };
            let occupied = !(phase.rallying()
                || matches!(phase, RaidPhase::FreeApproach | RaidPhase::FreeAssault))
                || reserved.contains(&goal)
                || v.owned_units().any(|(id, other)| {
                    id != u.id
                        && other.plot == goal
                        && v.rules().unit(other.kind).formation == def.formation
                })
                || v.iter_visible_foreign_units()
                    .any(|other| other.plot == goal)
                || match def.domain {
                    Domain::Sea => !q.observed_naval_terrain(goal),
                    _ => v
                        .remembered_plot(goal)
                        .is_some_and(|m| m.terrain.is_water()),
                };
            let range = range.max(u32::from(occupied));
            if u.plot == goal || v.distance(u.plot, goal) == range {
                continue;
            }
            let to = q
                .reach(u.id, 2)
                .iter()
                .find(|a| {
                    a.can_stop && !reserved.contains(&a.plot) && v.distance(a.plot, goal) == range
                })
                .map(|a| a.plot);
            if let Some(to) = to {
                self.queue_path(v, q, u, to, reserved);
                continue;
            }
            // Outside the two-turn planner horizon, choose the closest
            // valid known approach point. Do not reveal unknown terrain.
            // IterateNeighbors includes the inner rings during fallback.
            // Naval units can thus sail to a known coast in the inner
            // ring even when every hex on the exact ring is inland.
            let mut options = (0..=range as u16)
                .flat_map(|radius| v.ring(goal, radius))
                .filter(|p| v.is_discovered(*p) && !reserved.contains(p))
                .filter(|&p| p != goal || !occupied)
                .filter(|&p| def.domain != Domain::Sea || q.observed_naval_terrain(p))
                .collect::<Vec<_>>();
            options.sort_by_key(|&p| v.distance(u.plot, p));
            for to in options {
                // The fallback's closest-valid-location check includes
                // the unit itself, even inside the requested ring.
                if to == u.plot {
                    break;
                }
                if let Some(stop) = routes
                    .path(q, u, Some(to))
                    .and_then(|path| {
                        path.iter()
                            .rev()
                            .find(|a| a.turn == 0 && a.can_stop && !reserved.contains(&a.plot))
                    })
                    .map(|a| a.plot)
                {
                    self.queue_path(v, q, u, stop, reserved);
                    break;
                }
            }
        }
    }
}

impl MinorSeat {
    /// Barbarian Found City runs Protect Unit alongside the return move.
    /// A threatened messenger at 25% damage or more shelters first. Save
    /// the pending finish so a checkpoint after the move cannot repeat it.
    pub(in crate::npc) fn protect_report(
        &mut self,
        v: &PlayerView<'_>,
        reporters: &[UnitId],
        q: &mut SpatialQueries<'_>,
        danger: &mut Option<Vec<u16>>,
    ) -> Option<Command> {
        if reporters.is_empty() {
            return None;
        }
        let danger = danger.get_or_insert_with(|| q.take_observed_influence());
        let result = reporters
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .find_map(|u| {
                if danger[u.plot.index()] == 0 {
                    return None;
                }
                let to = workers::safest_plot(v, u, q, danger, &[])?;
                let cmd = movement(v, u, q.take_path_to(u.id, to)?)?;
                Some((u.id, to, cmd))
            });

        let (unit, to, cmd) = result?;
        self.activation.replan();
        self.activation.done.push(unit);
        self.activation.queue(PendingStep::ScoutShelter {
            unit: PendingActor::for_unit(v, &self.operations, unit),
            to,
        });
        Some(cmd)
    }
}
