//! Ordinary Barbarian tactical list, separate from an expedition's
//! city-scoped pillage operation. Targets enter in map-index order.
use super::*;
use c6_sim::state::RememberedPlot;

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct FieldOrders {
    pub(super) opening: usize,
    pub(super) contest: usize,
    pub(super) floor: Option<Priority>,
    pub(super) pairs: Option<Vec<(UnitId, UnitId)>>,
    pub(super) anchors: [Option<PlotId>; 3],
    pub(super) camp_moves: Vec<(PlotId, UnitId)>,
    responders: Vec<(UnitId, Vec<(UnitId, MovementOrder, bool)>)>,
    approaches: Vec<(UnitId, UnitId)>,
    coastal: Vec<(UnitId, PlotId)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Site {
    District,
    Improvement,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Objective {
    Coastal,
    District,
    Improvement,
}

fn site(v: &PlayerView<'_>, targets: &Targets, p: PlotId) -> Option<Site> {
    let tile = v.remembered_plot(p)?;
    if tile.district_kind.is_some()
        && tile.owner().is_some_and(|owner| v.is_at_war(owner))
        && tile.navigation & RememberedPlot::DISTRICT_ACTIVE != 0
        && v.rules().district(tile.district_kind).specialty
    {
        return Some(Site::District);
    }
    if !v.npc_improvement_target(p) {
        return None;
    }
    if v.is_visible(p)
        && (targets.traders.contains(&p)
            || targets.lone_foreign(v, p, c6_rules::UnitDef::PRIMARY)
            || targets.lone_foreign(v, p, c6_rules::UnitDef::RELIGIOUS)
            || v.visible_field_target(p).is_some())
    {
        return None;
    }
    Some(Site::Improvement)
}
fn eligible_unit(v: &PlayerView<'_>, u: &Unit, ops: &[NpcOperation]) -> bool {
    let def = v.rules().unit(u.kind);
    if u.movement.is_zero()
        || !def.is_combat()
        || def.domain == Domain::Air
        || u.tribe
            .and_then(|id| v.own_tribe(id))
            .is_some_and(|tribe| tribe.defender == u.id)
    {
        return false;
    }
    let allowed = match TacticalOrder::for_unit(v, ops, u.id) {
        Some(
            EscortCaptive { .. }
            | Scout { .. }
            | RaidCity { .. }
            | Garrison { .. }
            | FreeCityAssault { .. },
        ) => false,
        Some(DefendHome { home_plot, .. }) => {
            v.player().kind == PlayerKind::CityState || home_plot != u.plot
        }
        _ => true,
    };
    allowed && refuge::tactical(v, u)
}
/// A prospective order stays local to this observation. Only the winner
/// updates the actor's activation or records an arrival continuation.
struct Loot {
    key: (Objective, PlotId),
    unit: UnitId,
    command: Command,
    pending: Option<PendingStep>,
}

/// Each step changes each offset coordinate by at most one. Scan the
/// local bounding rectangle in contiguous slices, splitting rows at the
/// wrap seam. The view supplies the exact hex distance for potential sites.
fn nearby_rows(
    center: PlotId,
    radius: u32,
    width: u16,
    height: u16,
    wrap: bool,
    mut visit: impl FnMut(std::ops::Range<usize>),
) {
    let width = usize::from(width);
    let x = center.index() % width;
    let y = center.index() / width;
    let r = radius.min(u32::from(height) + width as u32) as usize;
    let mut left = x.saturating_sub(r)..(x + r + 1).min(width);
    let mut right = 0..0;
    if wrap {
        if 2 * r + 1 >= width {
            left = 0..width;
        } else if x < r {
            right = width + x - r..width;
        } else if x + r >= width {
            right = 0..x + r + 1 - width;
        }
    }
    for row in y.saturating_sub(r)..(y + r + 1).min(height as usize) {
        let base = row * width;
        visit(base + left.start..base + left.end);
        if !right.is_empty() {
            visit(base + right.start..base + right.end);
        }
    }
}

impl MinorSeat {
    pub(super) fn loot(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        if v.turn() < 1 {
            return None;
        }
        let mut best: Option<Loot> = None;
        let mut candidates = Vec::new();
        for (unit, u) in v.units_in_slot_order() {
            if !self.activation.available(unit) || !eligible_unit(v, u, &self.operations) {
                continue;
            }
            let naval =
                v.rules().unit(u.kind).domain == Domain::Sea && v.conducts_coastal_raids(unit);
            let turns = if naval { 2 } else { 1 };
            let Some(mut plan) = q.prepare_reach(unit, turns) else {
                continue;
            };
            let steps = plan.bound();
            let radius = steps.saturating_add(u32::from(naval));
            let start = v.remembered_plot(u.plot);
            candidates.clear();
            let memory = &v.player().remembered;
            nearby_rows(
                u.plot,
                radius,
                v.map_width(),
                v.map_height(),
                v.wraps_x(),
                |row| {
                    for (offset, tile) in memory[row.clone()].iter().enumerate() {
                        let p = PlotId::new((row.start + offset) as u32);
                        // site checks discovery, ownership, district class, combat
                        // occupants and the trade layer against this observation.
                        let Some(kind) = site(v, targets, p) else {
                            continue;
                        };
                        let distance = v.distance(u.plot, p);
                        if distance > radius {
                            continue;
                        }
                        if naval
                            && !tile.terrain.is_water()
                            && v.npc_raid_coast(p)
                            && !self.activation.field_orders.coastal.contains(&(unit, p))
                        {
                            candidates.push((Objective::Coastal, p));
                        }
                        if distance > steps
                            || p != u.plot
                                && start.is_some_and(|m| match kind {
                                    Site::District => m.district_kind.is_some(),
                                    Site::Improvement => m.improvement.is_some(),
                                })
                        {
                            continue;
                        }
                        let order = match kind {
                            Site::District => Objective::District,
                            Site::Improvement => Objective::Improvement,
                        };
                        candidates.push((order, p));
                    }
                },
            );
            if candidates.is_empty() {
                continue;
            }
            // Objective first, then target plot, then the original unit
            // manager order. A later source never wins an exact tie.
            candidates.sort_unstable();
            for &key @ (order, p) in &candidates {
                if best.as_ref().is_some_and(|old| old.key <= key) {
                    break;
                }
                let coastal = order == Objective::Coastal;
                let plans = &self.activation.battle.plans;
                let to = if coastal {
                    let Some(to) = plans.ring(v, u, p, 1, false, 2) else {
                        continue;
                    };
                    to
                } else {
                    if !plans.reaches(unit, p, 1) {
                        continue;
                    }
                    p
                };
                let (command, pending) = if coastal && u.plot == to {
                    if !v.iter_coastal_raid_targets(unit).any(|t| t == p) {
                        continue;
                    }
                    (
                        Command::Combat(CombatOrder::CoastalRaid { unit, plot: p }),
                        None,
                    )
                } else if !coastal && p == u.plot {
                    if v.can_pillage(unit) {
                        (
                            Command::Combat(CombatOrder::Pillage { unit }),
                            Some(PendingStep::Skip(unit)),
                        )
                    } else if v.can_skip(unit) {
                        (Command::Movement(MovementOrder::SkipUnit { unit }), None)
                    } else {
                        (Command::Movement(MovementOrder::FinishMoves { unit }), None)
                    }
                } else {
                    let q = plan.reach();
                    if !q.can_begin_path(to) {
                        continue;
                    }
                    let Some(cmd) = plan
                        .take_path_to(to)
                        .and_then(|path| super::super::movement(v, u, path))
                    else {
                        break;
                    };
                    let step = if coastal {
                        PendingStep::CoastalRaid { unit, plot: p }
                    } else {
                        PendingStep::Pillage(unit)
                    };
                    (cmd, Some(step))
                };
                best = Some(Loot {
                    key,
                    unit,
                    command,
                    pending,
                });
                break;
            }
        }
        let Loot {
            key: (order, p),
            unit,
            command,
            pending,
        } = best?;
        if let Some(step) = pending {
            self.activation.queue(step)
        }
        if order == Objective::Coastal {
            self.activation.field_orders.coastal.push((unit, p));
        } else {
            self.activation.done.push(unit);
        }
        Some(command)
    }
}

impl MinorSeat {
    /// PlotCivilianAttackMoves uses its own list. An exposed support
    /// unit instead belongs to the ordinary military assignment pass.
    pub(super) fn capture_on_entry(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        let mut unguarded = targets
            .enemies
            .iter()
            .filter(|e| {
                let d = v.rules().unit(e.kind);
                d.formation == c6_rules::FormationClass::Civilian
                    && d.on_primary_layer()
                    && !d.is_combat()
                    && targets.single_primary_target(v, e)
            })
            .collect::<Vec<_>>();
        if unguarded.is_empty() {
            return None;
        }
        unguarded.sort_unstable_by_key(|e| e.plot);
        let plans = &self.activation.battle.plans;
        for e in unguarded {
            // FindUnitsInStrikingDistance defers the last defender until
            // the first field unit qualifies. Respond in roster order.
            if !self
                .activation
                .field_orders
                .responders
                .iter()
                .any(|r| r.0 == e.id)
            {
                let mut waiting = None;
                let mut entrants = Vec::new();
                for (id, u) in v.units_in_slot_order() {
                    let def = v.rules().unit(u.kind);
                    if !self.activation.available(id)
                        || !def.can_capture_on_entry()
                        || !eligible_unit(v, u, &self.operations)
                        || self
                            .activation
                            .field_orders
                            .approaches
                            .contains(&(id, e.id))
                        || !plans.targeted(id, e)
                        || !plans.reaches(id, e.plot, 2)
                    {
                        continue;
                    }
                    let order = if v.can_step(id, e.plot) {
                        MovementOrder::MoveUnit {
                            unit: id,
                            to: e.plot,
                        }
                    } else {
                        MovementOrder::AttackMove {
                            unit: id,
                            destination: e.plot,
                        }
                    };
                    let candidate = (id, order, def.ranged == 0 && def.bombard == 0);
                    if entrants.is_empty()
                        && v.player().kind == PlayerKind::CityState
                        && self.standing.contains(id)
                    {
                        waiting = Some(candidate);
                        continue;
                    }
                    entrants.extend(waiting.take());
                    entrants.push(candidate);
                }
                entrants.reverse();
                self.activation
                    .field_orders
                    .responders
                    .push((e.id, entrants));
            }
            while let Some((id, order, melee)) = self
                .activation
                .field_orders
                .responders
                .iter_mut()
                .find(|r| r.0 == e.id)?
                .1
                .pop()
            {
                if !self.activation.available(id) || v.own_unit(id).is_none() {
                    continue;
                }
                let valid = match order {
                    MovementOrder::MoveUnit { to, .. } => v.can_step(id, to),
                    MovementOrder::AttackMove { destination, .. } => {
                        v.can_queue_move_to(id, destination)
                            && q.ordered(
                                id,
                                destination,
                                c6_sim::movement::search::MovementPolicy::PREVIEW,
                            )
                            .is_some()
                    }
                    _ => false,
                };
                if melee {
                    self.activation.done.push(id);
                    if !valid {
                        if v.can_finish_moves(id) {
                            return Some(Command::Movement(MovementOrder::FinishMoves {
                                unit: id,
                            }));
                        }
                        continue;
                    }
                    self.activation.queue(PendingStep::FinishMoves(id));
                } else {
                    self.activation.field_orders.approaches.push((id, e.id));
                    if !valid {
                        continue;
                    }
                }
                return Some(Command::Movement(order));
            }

            // A surviving civilian gets a second pass from ranged responders.
            // XP2 finishes the shooter even if RangeAttack cannot start.
            for &(id, victim) in &self.activation.field_orders.approaches {
                if victim != e.id || !self.activation.available(id) {
                    continue;
                }
                let Some(u) = v.own_unit(id) else { continue };
                let Some(mode) = [AttackMode::Ranged, AttackMode::Bombard]
                    .into_iter()
                    .find(|&m| {
                        v.attack_range(id, m)
                            .is_some_and(|r| v.distance(u.plot, e.plot) <= r)
                    })
                else {
                    continue;
                };
                if !v.can_finish_moves(id) {
                    continue;
                }
                self.activation.done.push(id);
                if v.can_attack(id, mode, e.plot) {
                    self.activation.queue(PendingStep::FinishMoves(id));
                    return Some(Command::Combat(CombatOrder::Attack {
                        attacker: id,
                        mode,
                        plot: e.plot,
                    }));
                }
                return Some(Command::Movement(MovementOrder::FinishMoves { unit: id }));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loot_rows_cover_local_hexes_once_even_across_short_wrapped_rows() {
        for (width, height) in [(2, 4), (5, 4), (12, 9), (19, 5)] {
            for wrap in [true, false] {
                let g = c6_core::HexGeometry::new(width, height, wrap);
                for i in 0..g.plot_count() {
                    let origin = PlotId::new(i as u32);
                    for radius in [0, 1, 2, 3, 5, 8, u32::MAX] {
                        let mut actual = Vec::new();
                        nearby_rows(origin, radius, width, height, wrap, |row| {
                            for j in row {
                                let plot = PlotId::new(j as u32);
                                if g.distance(origin, plot) <= radius {
                                    actual.push(plot);
                                }
                            }
                        });
                        let mut expected = g
                            .in_radius(origin, radius)
                            .map(|(p, _)| p)
                            .collect::<Vec<_>>();
                        actual.sort_unstable();
                        expected.sort_unstable();
                        assert_eq!(actual, expected);
                    }
                }
            }
        }
    }
}
