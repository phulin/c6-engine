//! XP2 PlotBarbarianRampageMoves runs before ordinary tactical attacks.
//! Survivors pursue the player that dispersed their camp, even at lethal odds.
use super::*;
use c6_sim::CombatOrder;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

fn enemy(v: &PlayerView<'_>, u: &Unit) -> Option<PlayerId> {
    let tribe = v.own_tribe(u.tribe?)?;
    let owner = tribe.rampage_target?;
    (!tribe.alive && v.is_at_war(owner) && TacticalOrder::for_unit(v, &[], u.id).is_none())
        .then_some(owner)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Objective {
    Attack,
    Capture,
    PassiveDistrict,
    Occupy(UnitId),
}

pub(super) fn act_on_tile(
    v: &PlayerView<'_>,
    targets: &Targets,
    unit: UnitId,
    target: UnitId,
) -> Option<Command> {
    let u = v.own_unit(unit)?;
    let owner = enemy(v, u)?;
    if !targets
        .enemies
        .iter()
        .any(|e| e.id == target && e.owner == owner && e.plot == u.plot)
    {
        return None;
    }
    let action = v.visible_occupation_target(target)?;
    v.can_occupy(unit, action)
        .then_some(Command::Combat(CombatOrder::Occupy(unit, action)))
}

impl MinorSeat {
    pub(in crate::npc) fn rampage(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        let mut queries = None;
        let mut command = None;
        while let Progress::Rampage(cursor) = &mut self.activation.progress {
            let Some((slot, instance)) = v.player().next_unit_instance(*cursor) else {
                break;
            };
            *cursor = slot + 1;
            let c6_sim::state::UnitInstance::Unit(id) = instance else {
                continue;
            };
            let Some(u) = v.own_unit(id) else { continue };
            if u.movement.is_zero() || !self.activation.available(id) {
                continue;
            }
            let Some(owner) = enemy(v, u) else { continue };
            let Some((mode, range)) = [AttackMode::Ranged, AttackMode::Bombard, AttackMode::Melee]
                .into_iter()
                .find_map(|m| v.attack_range(id, m).map(|r| (m, r)))
            else {
                continue;
            };
            let q = queries.get_or_insert_with(|| v.spatial_queries(std::mem::take(scratch)));
            let Some((plot, goal)) = select(v, &self.activation.battle.plans, targets, u, owner)
            else {
                if let Some(city) = u.tribe.and_then(|t| v.rampage_city(t))
                    && let Some(stop) = self.activation.battle.plans.stops(id).iter().find(|a| {
                        a.turn == 0
                            && v.distance(city, a.plot) <= range.max(1)
                            && !v.owned_units().any(|(other, x)| {
                                other != id
                                    && x.plot == a.plot
                                    && v.rules().unit(x.kind).formation
                                        == v.rules().unit(u.kind).formation
                            })
                    })
                {
                    // MoveToEmptySpaceNearTarget spends the remainder of the
                    // turn even when the first eligible station is our tile.
                    self.activation.done.push(id);
                    command = if stop.plot == u.plot {
                        (u.orders != UnitOrders::active(c6_sim::state::UnitOperation::Fortify)
                            && v.can_fortify(id))
                        .then_some(Command::Movement(MovementOrder::FortifyUnit { unit: id }))
                    } else {
                        q.ordered(id, stop.plot, MovePolicy::MOVE)
                            .and_then(|path| movement(v, u, path))
                    };
                    if command.is_some() {
                        self.activation.queue(PendingStep::FinishMoves(id));
                        break;
                    }
                    if v.can_finish_moves(id) {
                        command = Some(Command::Movement(MovementOrder::FinishMoves { unit: id }));
                        break;
                    }
                }
                continue;
            };
            if goal == Objective::Attack {
                // ExecuteAttack works through all ranged actors left over
                // from earlier rampagers, including those outside range.
                for &prev in &self.activation.rampagers {
                    let Some(a) = v.own_unit(prev).filter(|a| !a.movement.is_zero()) else {
                        continue;
                    };
                    let Some((m, reach)) = [AttackMode::Ranged, AttackMode::Bombard]
                        .into_iter()
                        .find_map(|m| v.attack_range(prev, m).map(|r| (m, r)))
                    else {
                        continue;
                    };
                    if v.can_attack(prev, m, plot) {
                        command = Some(Command::Combat(CombatOrder::Attack {
                            attacker: prev,
                            mode: m,
                            plot,
                        }));
                        self.activation.queue(PendingStep::FinishMoves(prev));
                    } else if let Some(cmd) =
                        advance(v, q, &self.activation.battle.plans, a, m, reach, plot)
                    {
                        if let Some(from) = PendingStep::destination(&cmd)
                            && let Some(target) = v.visible_target(m, plot)
                        {
                            self.activation.queue(PendingStep::RampageAttack {
                                target,
                                unit: PendingActor::for_unit(v, &self.operations, prev),
                                from,
                                plot,
                                mode: m,
                            });
                        }
                        command = Some(cmd);
                    } else {
                        continue;
                    }
                    self.activation.done.push(prev);
                    self.activation.rampagers.retain(|&i| i != prev);
                    self.activation.progress = Progress::Rampage(slot);
                    break;
                }
                if command.is_some() {
                    break;
                }
            }
            if goal == Objective::Attack && v.can_attack(id, mode, plot) {
                command = Some(Command::Combat(CombatOrder::Attack {
                    attacker: id,
                    mode,
                    plot,
                }));
            } else if goal == Objective::Attack {
                command = advance(v, q, &self.activation.battle.plans, u, mode, range, plot);
                if command.is_none() && mode != AttackMode::Melee {
                    if v.distance(u.plot, plot) <= range && v.can_finish_moves(id) {
                        command = Some(Command::Movement(MovementOrder::FinishMoves { unit: id }));
                    } else {
                        self.activation.rampagers.push(id);
                    }
                }
                if let Some(from) = command.as_ref().and_then(PendingStep::destination)
                    && let Some(target) = v.visible_target(mode, plot)
                {
                    self.activation.queue(PendingStep::RampageAttack {
                        target,
                        unit: PendingActor::for_unit(v, &self.operations, id),
                        from,
                        plot,
                        mode,
                    });
                }
            } else if plot == u.plot {
                if let Objective::Occupy(target) = goal {
                    command = act_on_tile(v, targets, id, target);
                } else if v.can_finish_moves(id) {
                    command = Some(Command::Movement(MovementOrder::FinishMoves { unit: id }));
                }
            } else {
                let path = q.ordered(id, plot, MovePolicy::MOVE);
                if let Some(path) = path {
                    command = movement(v, u, path);
                    if command.is_some()
                        && let Objective::Occupy(target) = goal
                    {
                        self.activation.queue(PendingStep::RampageOccupy {
                            unit: PendingActor::for_unit(v, &self.operations, id),
                            plot,
                            target,
                        });
                    }
                }
            }
            if command.is_some() {
                self.activation.done.push(id);
                break;
            }
        }
        if let Some(q) = queries {
            *scratch = q.into_scratch(None);
        }
        command
    }
}

// XP2 targets prefer a military defender. On unguarded tiles the trade
// layer is checked before civilians and then the religious layer.
fn objective(
    v: &PlayerView<'_>,
    targets: &Targets,
    owner: PlayerId,
    p: PlotId,
) -> Option<Objective> {
    let units = || targets.enemies.iter().filter(|e| e.plot == p);
    if !v.is_visible(p) && units().any(|e| e.owner == owner && v.rules().unit(e.kind).is_combat()) {
        return Some(Objective::Attack);
    }
    let primary = match v.visible_target(AttackMode::Melee, p) {
        Some(CombatTarget::District(_)) => {
            return (v.remembered_plot(p)?.owner() == Some(owner)).then_some(Objective::Attack);
        }
        Some(CombatTarget::Location(_)) => return None,
        Some(CombatTarget::City(id)) => {
            return v
                .iter_visible_foreign_cities()
                .any(|c| c.id == id && c.owner == owner)
                .then_some(Objective::Attack);
        }
        Some(CombatTarget::Unit(id)) => {
            let e = units().find(|e| e.id == id)?;
            if !v.rules().unit(e.kind).flags.capturable_civilian {
                return (e.owner == owner).then_some(Objective::Attack);
            }
            Some(e.owner)
        }
        None => None,
    };
    let traders = || units().filter(|e| v.rules().unit(e.kind).flags.is_trader);
    if targets.traders.contains(&p) {
        return traders()
            .find(|e| e.owner == owner && v.visible_occupation_target(e.id).is_some())
            .map(|e| Objective::Occupy(e.id));
    }
    if let Some(captor) = primary {
        return (captor == owner).then_some(Objective::Capture);
    }
    let mut religious =
        units().filter(|e| v.rules().unit(e.kind).class == c6_rules::UnitClass::Religious);
    let e = religious.next()?;
    (religious.next().is_none() && e.owner == owner && v.visible_occupation_target(e.id).is_some())
        .then_some(Objective::Occupy(e.id))
}

/// Targets::Update also records seen districts in fog. A passive
/// specialty is an undefended movement objective, never an attack
/// position. Live occupation and attacks are revalidated separately.
fn district(v: &PlayerView<'_>, owner: PlayerId, p: PlotId) -> Option<Objective> {
    let m = v.remembered_plot(p)?;
    if m.owner() != Some(owner) || m.district_kind.is_none() || !v.npc_active_district(p) {
        return None;
    }
    let d = v.rules().district(m.district_kind);
    if d.defensible && m.navigation & c6_sim::state::RememberedPlot::NO_GARRISON == 0 {
        return Some(Objective::Attack);
    }
    d.specialty.then_some(Objective::PassiveDistrict)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Target {
    owner: PlayerId,
    plot: PlotId,
    objective: Objective,
    available: bool,
}

// SetupTargets retains even targets with no attack positions. Only those
// in the original horizon participate in the closest-target fallback.
pub(super) fn collect(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    radius: u32,
    available: impl Fn(PlotId) -> bool,
) -> Vec<Target> {
    let Some(owner) = u
        .tribe
        .and_then(|t| v.own_tribe(t))
        .and_then(|t| t.rampage_target)
    else {
        return Vec::new();
    };
    let mut result = Vec::new();
    // A district may contain no visible units, including an unwalled
    // encampment. Restrict this scan to the unit's planner horizon.
    let sites = (0..=radius as u16)
        .flat_map(|r| v.ring(u.plot, r))
        .filter(|&p| district(v, owner, p).is_some());
    for p in targets
        .plots
        .iter()
        .copied()
        .chain(targets.cities.iter().map(|&(_, p)| p))
        .chain(sites)
        .chain(
            targets
                .enemies
                .iter()
                .filter(|e| !v.is_visible(e.plot))
                .map(|e| e.plot),
        )
    {
        if v.distance(u.plot, p) > radius || result.iter().any(|t: &Target| t.plot == p) {
            continue;
        }
        let Some(goal) = objective(v, targets, owner, p).or_else(|| district(v, owner, p)) else {
            continue;
        };
        result.push(Target {
            owner,
            plot: p,
            objective: goal,
            available: available(p)
                || goal == Objective::Attack
                    && [AttackMode::Melee, AttackMode::Ranged, AttackMode::Bombard]
                        .iter()
                        .any(|&mode| v.can_attack(u.id, mode, p)),
        });
    }
    result
}

fn select(
    v: &PlayerView<'_>,
    plans: &attacks::Plans,
    targets: &Targets,
    u: &Unit,
    owner: PlayerId,
) -> Option<(PlotId, Objective)> {
    plans
        .rampage(u.id)
        .iter()
        .filter(|t| {
            t.owner == owner
                && objective(v, targets, owner, t.plot).or_else(|| district(v, owner, t.plot))
                    == Some(t.objective)
        })
        .min_by_key(|t| (!t.available, v.distance(u.plot, t.plot), t.plot))
        .map(|t| (t.plot, t.objective))
}

fn advance(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    plans: &attacks::Plans,
    u: &Unit,
    mode: AttackMode,
    range: u32,
    plot: PlotId,
) -> Option<Command> {
    if mode == AttackMode::Melee {
        // MoveTo(0x10) picks the approach with the actual destination's
        // control exemption. Split off combat to revalidate after movement.
        let (_, prefix) = q.ordered(u.id, plot, MovePolicy::PREVIEW)?.split_last()?;
        return movement(v, u, prefix);
    }
    // ExecuteAttack only repositions a ranged attacker outside weapon range.
    if v.distance(u.plot, plot) <= range {
        return None;
    }
    if let Some(stop) = plans
        .stops(u.id)
        .iter()
        .find(|a| {
            a.turn == 0
                && !a.remaining.is_zero()
                && v.distance(a.plot, plot) <= range
                && !v.friendly_blocker(u.id, a.plot)
        })
        .map(|a| a.plot)
    {
        return movement(v, u, q.ordered(u.id, stop, MovePolicy::MOVE)?);
    }
    v.ring(plot, range.max(1) as u16)
        .filter(|&p| v.is_discovered(p) && !v.friendly_blocker(u.id, p))
        .find_map(|p| movement(v, u, q.ordered(u.id, p, MovePolicy::MOVE)?))
}
