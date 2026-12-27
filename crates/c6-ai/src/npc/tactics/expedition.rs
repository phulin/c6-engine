//! Return reports to the camp and move the operation's own roster as a team.
use super::*;
use crate::npc::RaidPhase;
use c6_rules::barbarians::RecruitTag;
use c6_view::DeploymentRegion;

#[derive(Clone, Copy)]
enum Deployment {
    Defense,
    Assault(crate::npc::AssaultStage),
    Raid(RaidPhase),
}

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
    // Simple City Defense sets Move To to the target city and AlwaysRunning.
    // A guard in position does not cancel movement by the remaining members.
    pub(super) fn deploy_defenders(
        &mut self,
        v: &PlayerView<'_>,
        home: PlotId,
        q: &mut SpatialQueries<'_>,
        reserved: &mut Vec<PlotId>,
        influence: &mut Influence,
    ) {
        for op in &self.operations {
            let crate::npc::NpcOperation::Relief {
                home_plot, units, ..
            } = op
            else {
                continue;
            };
            if *home_plot != home {
                continue;
            }
            for domain in [Domain::Land, Domain::Sea] {
                let members = units
                    .iter()
                    .copied()
                    .filter(|&id| {
                        v.own_unit(id).is_some_and(|u| {
                            v.rules().unit(u.kind).domain == domain && u.plot != *home_plot
                        })
                    })
                    .collect::<Vec<_>>();
                if !members.is_empty() {
                    self.activation.plan_expedition(
                        &mut self.routes,
                        v,
                        q,
                        reserved,
                        influence,
                        &members,
                        Deployment::Defense,
                        *home_plot,
                    );
                }
            }
        }
    }

    pub(in crate::npc) fn plan_expeditions(
        &mut self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        reserved: &mut Vec<PlotId>,
        influence: &mut Influence,
    ) {
        for (id, t) in v.own_tribes() {
            if !matches!(self.activation.active, Some(crate::npc::schedule::Job::Report(tribe,..)) if tribe==id)
            {
                continue;
            }
            if t.report.is_none() {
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
            if v.distance(u.plot, target) <= 1 {
                // A threatened messenger that couldn't shelter still has
                // its current station. Protect Unit gates notification.
                continue;
            }
            let station = q
                .reach(u.id, 1)
                .iter()
                .find(|a| {
                    a.can_stop && v.distance(a.plot, target) == 1 && !reserved.contains(&a.plot)
                })
                .map(|a| a.plot);
            // MoveUnitNode keeps the actual camp as the distant goal.
            // As with Operation Move, its 0x1000 request can project past
            // blockers on later turns. Only issue legal stops this turn.
            let mut goals = vec![station.unwrap_or(target)];
            if station.is_none() {
                let mut adjacent = v.neighbors(target);
                adjacent.sort_by_key(|&p| {
                    if p.is_none() {
                        u32::MAX
                    } else {
                        v.distance(u.plot, p)
                    }
                });
                goals.extend(
                    adjacent
                        .into_iter()
                        .filter(|&p| p.is_some() && v.is_discovered(p)),
                );
            }
            for goal in goals {
                if let Some(path) = self.routes.projected(q, u, goal, None)
                    && let Some(stop) = path
                        .iter()
                        .rposition(|a| a.turn == 0 && a.can_stop && !reserved.contains(&a.plot))
                {
                    self.activation
                        .queue_arrivals(v, u, &path[..=stop], reserved);
                    break;
                }
            }
        }
        for order in TacticalOrder::groups(v, &self.operations) {
            let (phase, goal, units) = match order {
                CityAssault(f) => {
                    if !self.activation.assaults.owns(order) {
                        continue;
                    }
                    let goal = if f.locked() {
                        f.proposal.plot
                    } else {
                        f.proposal.rally
                    };
                    for domain in [Domain::Land, Domain::Sea] {
                        let members = f
                            .units
                            .iter()
                            .copied()
                            .filter(|&id| {
                                v.own_unit(id)
                                    .is_some_and(|u| v.rules().unit(u.kind).domain == domain)
                            })
                            .collect::<Vec<_>>();
                        self.activation.plan_expedition(
                            &mut self.routes,
                            v,
                            q,
                            reserved,
                            influence,
                            &members,
                            Deployment::Assault(f.stage),
                            goal,
                        );
                    }
                    continue;
                }
                FreeCityAssault {
                    units,
                    home_city,
                    target_plot,
                    at_target,
                    ..
                } => {
                    if order.key() != self.activation.independent.active() {
                        continue;
                    }
                    // The Free Cities tree leaves Move To unset in both
                    // nodes. Update tests the target, but Execute defaults
                    // to the rally point (the independent city).
                    if units.iter().filter_map(|&id| v.own_unit(id)).any(|u| {
                        (!v.rules().unit(u.kind).flags.paradrop || at_target)
                            && v.distance(u.plot, target_plot) <= 2
                    }) {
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
                    if self.activation.active.and_then(|job| job.army()) != Some(tribe) {
                        continue;
                    }
                    let goal = if phase.rallying() {
                        v.own_tribe(tribe).unwrap().camp
                    } else {
                        target_plot
                    };
                    (phase, goal, units)
                }
                _ => continue,
            };
            self.activation.plan_expedition(
                &mut self.routes,
                v,
                q,
                reserved,
                influence,
                units,
                Deployment::Raid(phase),
                goal,
            );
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
        influence: &mut Influence,
        members: &[UnitId],
        deployment: Deployment,
        goal: PlotId,
    ) {
        let (spacing, hostile, assault, pillaging) = match deployment {
            Deployment::Assault(stage) => {
                (2, stage != crate::npc::AssaultStage::Assemble, false, false)
            }
            Deployment::Defense => (1, false, false, false),
            Deployment::Raid(phase) => (
                phase.spacing(),
                !(phase.rallying()
                    || matches!(phase, RaidPhase::FreeApproach | RaidPhase::FreeAssault)),
                phase.assault(),
                matches!(phase, RaidPhase::Pillage { .. }),
            ),
        };
        let pair = if assault {
            rendezvous(v, q, members)
        } else {
            None
        };
        let mut units = members
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .filter(|u| {
                !matches!(
                    TacticalOrder::for_unit(v, &[], u.id),
                    Some(Scout {
                        report: Some(_),
                        ..
                    })
                )
            })
            .collect::<Vec<_>>();
        // Ties preserve the roster order from GetMyUnits.
        units.sort_by_key(|u| v.distance(u.plot, goal));
        // Raid City, node 21. Once the closest unit has closed to three
        // hexes, Operation Move yields to attacks and on-site pillage.
        let in_position = units
            .iter()
            .find(|u| !v.rules().unit(u.kind).flags.paradrop)
            .is_some_and(|u| pillaging && v.distance(u.plot, goal) <= 3);
        for u in units {
            if u.movement.is_zero()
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
                    .min(spacing)
            };
            let occupied =
                hostile || reserved.contains(&goal) || q.observed_stop(u.id, goal).is_none();
            let range = range.max(u32::from(occupied));
            // Planning::CanReach includes the current plot. Our spatial
            // reach omits it, but it needs the same region check as a move.
            let can_drop = def.flags.paradrop && u.escort.is_none();
            let mut reachable = false;
            let to = if v.distance(u.plot, goal) == range {
                reachable = true;
                Some(u.plot)
            } else {
                q.reach(u.id, 2)
                    .iter()
                    .find(|a| {
                        if !a.can_stop || v.distance(a.plot, goal) != range {
                            return false;
                        }
                        reachable = true;
                        !reserved.contains(&a.plot)
                    })
                    .map(|a| a.plot)
            };
            let exact = to.filter(|&p| {
                q.observed_stop(u.id, p).is_some_and(|stop| {
                    v.deployment_region(stop) != Some(DeploymentRegion::Distinct)
                })
            });
            if exact == Some(u.plot) {
                continue;
            }
            // The two-turn planner chooses an exact ring stop. Beyond its
            // horizon, or across a region boundary, select a single station
            // from all inner rings before attempting a longer route.
            let to = if let Some(to) = exact {
                to
            } else {
                let best = (0..=range as u16)
                    .flat_map(|radius| v.ring(goal, radius))
                    .filter(|p| !reserved.contains(p) && (*p != goal || !occupied))
                    .filter_map(|p| {
                        let stop = q.observed_stop(u.id, p)?;
                        let same = if p == goal {
                            v.has_observed_region(goal)
                        } else {
                            v.deployment_region(stop) == Some(DeploymentRegion::Same)
                        };
                        Some((p, !same, v.distance(u.plot, p)))
                    })
                    .min_by_key(|&(_, outside, distance)| (outside, distance));
                // Operation Move tests two-turn reach before the region
                // correction. A failed drop never falls back to walking.
                if can_drop && !reachable {
                    self.steps().push(QueuedStep {
                        unit: u.id,
                        from: u.plot,
                        to: best.map_or(goal, |x| x.0),
                        assignment: TacticalOrder::for_unit(v, &[], u.id).and_then(|o| o.key()),
                        travel: Travel::Paradrop,
                    });
                    continue;
                }
                let Some((to, _, _)) = best else {
                    continue;
                };
                if to == u.plot {
                    continue;
                }
                to
            };
            let solo_support = def.melee == 0 && u.escort.is_none();
            let exposed_land = def.domain == Domain::Land
                && !v
                    .formation_members(u.id)
                    .into_iter()
                    .flatten()
                    .filter_map(|id| v.own_unit(id))
                    .any(|m| v.rules().unit(m.kind).formation == c6_rules::FormationClass::Naval);
            // CanReach chooses the deployment station. MoveTo then plans
            // the route independently with its exposure and occupancy flags.
            let exposure =
                (solo_support || exposed_land).then(|| (influence.get(q), !solo_support));
            let Some(path) = routes.projected(q, u, to, exposure) else {
                continue;
            };
            if let Some(i) = path
                .iter()
                .rposition(|a| a.turn == 0 && a.can_stop && !reserved.contains(&a.plot))
            {
                self.queue_arrivals(v, u, &path[..=i], reserved);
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
        danger: &mut Influence,
    ) -> Option<Command> {
        if reporters.is_empty() {
            return None;
        }
        let danger = danger.get(q);
        let result = reporters
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .find_map(|u| {
                if danger[u.plot.index()] == 0 {
                    return None;
                }
                let to = workers::safest_plot(v, u, self.activation.stops(u.id), danger, &[])?;
                let cmd = movement(v, u, q.ordered_route(u.id, to)?)?;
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
