//! XP2 PlotBarbarianRampageMoves runs before ordinary tactical attacks.
//! Survivors pursue the player that dispersed their camp, even at lethal odds.
use super::*;
use c6_sim::movement::Arrival;

fn enemy(v: &PlayerView<'_>, u: &Unit) -> Option<PlayerId> {
    let tribe = v.own_tribe(u.tribe?)?;
    let owner = tribe.rampage_target?;
    (!tribe.alive && v.is_at_war(owner)).then_some(owner)
}

impl Activation {
    pub(super) fn rampage(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        // Re-resolve the defender after moving. Visibility and the attacking
        // unit may have changed before this command, including on restore.
        if let Some((attacker, plot, mode)) = self.follow_up.take()
            && let Some(owner) = v.own_unit(attacker).and_then(|u| enemy(v, u))
            && defended(v, targets, owner, plot) == Some(true)
            && v.can_attack(attacker, mode, plot)
        {
            return Some(Command::Attack {
                attacker,
                mode,
                plot,
            });
        }
        let mut queries = None;
        let mut command = None;
        for (id, u) in v.owned_units() {
            if u.movement.is_zero() || !self.available(id) {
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
            let Some((plot, combat)) = select(v, q, targets, u, owner, mode, range) else {
                continue;
            };
            if combat && v.can_attack(id, mode, plot) {
                command = Some(Command::Attack {
                    attacker: id,
                    mode,
                    plot,
                });
            } else if combat {
                command = advance(v, q, u, mode, range, plot);
                if command.is_some() {
                    self.follow_up = Some((id, plot, mode));
                }
            } else if let Some(path) = q.route(id, plot) {
                command = movement(v, u, path);
            }
            if command.is_some() {
                self.done.push(id);
                break;
            }
        }
        if let Some(q) = queries {
            *scratch = q.into_scratch(None);
        }
        self.rampage_complete = command.is_none();
        command
    }
}

// Resolve a stack once per candidate, giving the city or military defender
// precedence over any capturable civilian occupying the same hex.
fn defended(v: &PlayerView<'_>, targets: &Targets, owner: PlayerId, p: PlotId) -> Option<bool> {
    match v.visible_target(AttackMode::Melee, p)? {
        CombatTarget::City(id) => v
            .iter_visible_foreign_cities()
            .any(|c| c.id == id && c.owner == owner)
            .then_some(true),
        CombatTarget::Unit(id) => targets
            .enemies
            .iter()
            .find(|e| e.id == id && e.owner == owner)
            .map(|e| !v.rules().unit(e.kind).flags.capturable_civilian),
    }
}

fn select(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    targets: &Targets,
    u: &Unit,
    owner: PlayerId,
    mode: AttackMode,
    range: u32,
) -> Option<(PlotId, bool)> {
    // SetupTargets uses unit range (zero for melee) and two movement allowances.
    let radius = 2 * (v.movement_allowance(u.id)?.q8() / c6_core::MovementPoints::ONE.q8())
        + if mode == AttackMode::Melee { 0 } else { range };
    let mut best: Option<((bool, u32, PlotId), bool)> = None;
    for &p in &targets.plots {
        let d = v.distance(u.plot, p);
        if d > radius
            || best.is_some_and(|((blocked, dist, plot), _)| !blocked && (dist, plot) <= (d, p))
        {
            continue;
        }
        let Some(combat) = defended(v, targets, owner, p) else {
            continue;
        };
        // SpatialQueries reuses the two-turn labels across target checks.
        let available = if combat {
            (d <= range && v.can_attack(u.id, mode, p))
                || !q.attack_origins(u.id, mode, p, 2).is_empty()
        } else {
            q.reach(u.id, 2).iter().any(|a| a.plot == p && a.can_stop)
        };
        let key = (!available, d, p);
        if best.is_none_or(|(old, _)| key < old) {
            best = Some((key, combat));
        }
    }
    best.map(|((_, _, p), combat)| (p, combat))
}

fn advance(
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
            .or_else(|| approach(v, q, u, plot, &[]))?;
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
        if let Some(path) = q.route(u.id, p) {
            return movement(v, u, path);
        }
    }
    None
}

fn movement(v: &PlayerView<'_>, u: &Unit, path: &[Arrival]) -> Option<Command> {
    let last = path.iter().rposition(|a| a.turn == 0 && a.can_stop)?;
    let to = path[last].plot;
    let unit = u.id;
    if last == 0 && v.can_step(unit, to) {
        return Some(Command::MoveUnit { unit, to });
    }
    Some(Command::MoveVia {
        unit,
        via: path[..last].iter().map(|a| a.plot).collect(),
        destination: to,
    })
}
