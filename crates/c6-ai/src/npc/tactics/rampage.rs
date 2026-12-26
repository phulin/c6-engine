//! XP2 PlotBarbarianRampageMoves runs before ordinary tactical attacks.
//! Survivors pursue the player that dispersed their camp, even at lethal odds.
use super::*;
use c6_sim::CombatOrder;

fn enemy(v: &PlayerView<'_>, u: &Unit) -> Option<PlayerId> {
    let tribe = v.own_tribe(u.tribe?)?;
    let owner = tribe.rampage_target?;
    (!tribe.alive && v.is_at_war(owner)).then_some(owner)
}

#[derive(Clone, Copy, PartialEq, Eq)]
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
    use c6_sim::combat::occupation::Action;
    let u = v.own_unit(unit)?;
    let owner = enemy(v, u)?;
    if !targets
        .enemies
        .iter()
        .any(|e| e.id == target && e.owner == owner && e.plot == u.plot)
    {
        return None;
    }
    match v.visible_occupation_target(target)? {
        Action::Plunder if v.can_plunder_trade_route(unit) => {
            Some(Command::Combat(CombatOrder::PlunderTradeRoute { unit }))
        }
        Action::Condemn if v.can_condemn_heretic(unit) => {
            Some(Command::Combat(CombatOrder::CondemnHeretic { unit }))
        }
        _ => None,
    }
}

pub(super) fn attack(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    mode: AttackMode,
    plot: PlotId,
) -> Option<Command> {
    let owner = enemy(v, u)?;
    (objective(v, targets, owner, plot) == Some(Objective::Attack)
        && v.can_attack(u.id, mode, plot))
    .then_some(Command::Combat(CombatOrder::Attack {
        attacker: u.id,
        mode,
        plot,
    }))
}

impl MinorSeat {
    pub(super) fn rampage(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        let mut queries = None;
        let mut command = None;
        for (id, u) in v.owned_units() {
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
            let q = queries
                .get_or_insert_with(|| v.spatial_queries_with_scratch(std::mem::take(scratch)));
            let Some((plot, goal)) = select(v, q, targets, u, owner, mode, range) else {
                continue;
            };
            if goal == Objective::Attack && v.can_attack(id, mode, plot) {
                command = Some(Command::Combat(CombatOrder::Attack {
                    attacker: id,
                    mode,
                    plot,
                }));
            } else if goal == Objective::Attack {
                command = advance(&mut self.routes, v, q, u, mode, range, plot);
                if let Some(from) = command.as_ref().and_then(PendingStep::destination) {
                    self.activation.queue(PendingStep::RampageAttack {
                        unit: PendingActor::for_unit(v, &self.operations, id),
                        from,
                        plot,
                        mode,
                    });
                }
            } else if plot == u.plot {
                if let Objective::Occupy(target) = goal {
                    command = act_on_tile(v, targets, id, target);
                }
            } else {
                let in_reach = q.reach(id, 2).iter().any(|a| a.plot == plot && a.can_stop);
                let path = if in_reach {
                    q.take_path_to(id, plot)
                } else {
                    self.routes.path(q, u, Some(plot))
                };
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
        self.activation.rampage_complete = command.is_none();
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
    if traders().next().is_some() {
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
    if m.owner() != Some(owner)
        || m.district_kind.is_none()
        || m.navigation & c6_state::RememberedPlot::DISTRICT_ACTIVE == 0
    {
        return None;
    }
    let d = v.rules().district(m.district_kind);
    if d.defensible && m.navigation & c6_state::RememberedPlot::NO_GARRISON == 0 {
        return Some(Objective::Attack);
    }
    d.specialty.then_some(Objective::PassiveDistrict)
}

fn select(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    targets: &Targets,
    u: &Unit,
    owner: PlayerId,
    mode: AttackMode,
    range: u32,
) -> Option<(PlotId, Objective)> {
    // SetupTargets uses unit range (zero for melee) and two movement allowances.
    let radius = 2 * (v.movement_allowance(u.id)?.q8() / c6_core::MovementPoints::ONE.q8())
        + if mode == AttackMode::Melee { 0 } else { range };
    let mut best: Option<((bool, u32, PlotId), Objective)> = None;
    // A district may contain no visible units, including an unwalled
    // encampment. Restrict this scan to the unit's planner horizon.
    let sites = (0..=radius as u16)
        .flat_map(|r| v.ring(u.plot, r))
        .filter(|&p| district(v, owner, p).is_some());
    for p in targets.plots.iter().copied().chain(sites) {
        let d = v.distance(u.plot, p);
        if d > radius
            || best.is_some_and(|((blocked, dist, plot), _)| !blocked && (dist, plot) <= (d, p))
        {
            continue;
        }
        let Some(goal) = objective(v, targets, owner, p).or_else(|| district(v, owner, p)) else {
            continue;
        };
        // SpatialQueries reuses the two-turn labels across target checks.
        let available = match goal {
            Objective::Attack => {
                (d <= range && v.can_attack(u.id, mode, p))
                    || !q.attack_origins(u.id, mode, p, 2).is_empty()
            }
            Objective::PassiveDistrict => false,
            Objective::Capture | Objective::Occupy(_) => {
                d == 0 || q.reach(u.id, 2).iter().any(|a| a.plot == p && a.can_stop)
            }
        };
        let key = (!available, d, p);
        if best.is_none_or(|(old, _)| key < old) {
            best = Some((key, goal));
        }
    }
    best.map(|((_, _, p), goal)| (p, goal))
}

fn advance(
    routes: &mut routes::Routes,
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    mode: AttackMode,
    range: u32,
    plot: PlotId,
) -> Option<Command> {
    if mode == AttackMode::Melee {
        let origins = q.attack_origins(u.id, mode, plot, 2);
        let mut candidates = [PlotId::NONE; 6];
        candidates[..origins.len()].copy_from_slice(origins);
        let stop = q
            .reach(u.id, 2)
            .iter()
            .filter(|a| a.can_stop && candidates.contains(&a.plot))
            .min_by_key(|a| {
                (
                    a.turn,
                    std::cmp::Reverse(a.remaining),
                    v.distance(u.plot, a.plot),
                )
            })
            .map(|a| a.plot)
            .or_else(|| approach(routes, v, q, u, plot, &[]))?;
        return movement(v, u, q.take_path_to(u.id, stop)?);
    }
    // ExecuteAttack only repositions a ranged attacker outside weapon range.
    if v.distance(u.plot, plot) <= range {
        return None;
    }
    if let Some(stop) = q
        .reach(u.id, 1)
        .iter()
        .find(|a| a.can_stop && !a.remaining.is_zero() && v.distance(a.plot, plot) <= range)
        .map(|a| a.plot)
    {
        return movement(v, u, q.take_path_to(u.id, stop)?);
    }
    for p in v.ring(plot, range.max(1) as u16) {
        if v.is_discovered(p)
            && let Some(path) = q.route(u.id, p)
        {
            return movement(v, u, path);
        }
    }
    None
}
