//! Ordinary Barbarian tactical list, separate from an expedition's
//! city-scoped pillage operation. Targets enter in map-index order.
use super::*;

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct FieldOrders {
    pub(super) opening: usize,
    pub(super) contest: usize,
    pub(super) floor: Option<Priority>,
    pub(super) pairs: Option<Vec<(UnitId, UnitId)>>,
    pub(super) anchors: [Option<PlotId>; 3],
    pub(super) camp_moves: Vec<(PlotId, UnitId)>,
    responders: Vec<(UnitId, Vec<UnitId>)>,
    approaches: Vec<(UnitId, UnitId)>,
    coastal: Option<Vec<(UnitId, PlotId, PlotId)>>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Site {
    District,
    Improvement,
}

fn site(v: &PlayerView<'_>, targets: &Targets, p: PlotId) -> Option<Site> {
    let tile = v.remembered_plot(p)?;
    if tile.district_kind.is_some()
        && tile.owner().is_some_and(|owner| v.is_at_war(owner))
        && v.npc_active_district(p)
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
    if u.movement.is_zero() || !def.is_combat() || def.domain == Domain::Air {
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
        _ => true,
    };
    allowed && refuge::tactical(v, u)
}
/// A prospective order stays local to this observation. Only the winner
/// updates the actor's activation or records an arrival continuation.
struct Loot {
    key: (Site, PlotId),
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
        // PlotCoastalRaids queues every target/ship pair before ExecuteCoastalRaids
        // starts moving ships. A vacated station cannot change the next approach.
        if self.activation.field_orders.coastal.is_none() {
            let ships: Vec<_> = v
                .units_in_slot_order()
                .filter(|&(id, u)| {
                    v.rules().unit(u.kind).domain == Domain::Sea
                        && self.activation.available(id)
                        && eligible_unit(v, u, &self.operations)
                        && v.conducts_coastal_raids(id)
                })
                .collect();
            let mut raids = Vec::new();
            if !ships.is_empty() {
                for (i, tile) in v.player().remembered.iter().enumerate() {
                    let p = PlotId::new(i as u32);
                    if tile.terrain.is_water()
                        || site(v, targets, p).is_none()
                        || !v.npc_raid_coast(p)
                    {
                        continue;
                    }
                    for &(unit, u) in &ships {
                        if let Some(station) =
                            self.activation.battle.plans.ring(v, u, p, 1, false, 2)
                        {
                            raids.push((unit, p, station));
                        }
                    }
                }
            }
            raids.reverse();
            self.activation.field_orders.coastal = Some(raids);
        }
        while let Some((unit, plot, station)) = self.activation.field_orders.coastal.as_mut()?.pop()
        {
            let Some(u) = v.own_unit(unit).filter(|u| !u.movement.is_zero()) else {
                continue;
            };
            if station != u.plot
                && let Some(mut plan) = q.prepare_reach(unit, 2)
                && plan.reach().can_begin_path(station)
                && let Some(cmd) = plan
                    .take_path_to(station)
                    .and_then(|path| super::super::movement(v, u, path))
            {
                self.activation
                    .queue(PendingStep::CoastalRaid { unit, plot });
                return Some(cmd);
            }
            if v.iter_coastal_raid_targets(unit).any(|t| t == plot) {
                return Some(Command::Combat(CombatOrder::CoastalRaid { unit, plot }));
            }
        }
        let mut best: Option<Loot> = None;
        let mut candidates = Vec::new();
        for (unit, u) in v.units_in_slot_order() {
            if !self.activation.available(unit) || !eligible_unit(v, u, &self.operations) {
                continue;
            }
            let Some(mut plan) = q.prepare_reach(unit, 1) else {
                continue;
            };
            let radius = plan.bound();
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
                    for (offset, _) in memory[row.clone()].iter().enumerate() {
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
                        if p != u.plot
                            && start.is_some_and(|m| match kind {
                                Site::District => m.district_kind.is_some(),
                                Site::Improvement => m.improvement.is_some(),
                            })
                        {
                            continue;
                        }
                        candidates.push((kind, p));
                    }
                },
            );
            if candidates.is_empty() {
                continue;
            }
            // Objective first, then target plot, then the original unit
            // manager order. A later source never wins an exact tie.
            candidates.sort_unstable();
            for &key @ (_, p) in &candidates {
                if best.as_ref().is_some_and(|old| old.key <= key) {
                    break;
                }
                let plans = &self.activation.battle.plans;
                if !plans.reaches(unit, p, 1) {
                    continue;
                }
                let defender = |id, a: &Unit| {
                    v.player().kind == PlayerKind::CityState && self.standing.contains(id)
                        || a.tribe
                            .and_then(|t| v.own_tribe(t))
                            .is_some_and(|t| t.defender == id)
                };
                if defender(unit, u) {
                    // Before the first field unit there is a single waiting
                    // slot. Each new eligible defender replaces its predecessor.
                    let mut seen = false;
                    let mut waiting = None;
                    let mut admitted = false;
                    for (id, a) in v.units_in_slot_order() {
                        if !self.activation.available(id)
                            || !eligible_unit(v, a, &self.operations)
                            || !plans.reaches(id, p, 1)
                        {
                            continue;
                        }
                        if !defender(id, a) {
                            admitted = !seen || waiting == Some(unit);
                            break;
                        }
                        seen |= id == unit;
                        waiting = Some(id);
                    }
                    if !admitted {
                        continue;
                    }
                }
                let (command, pending) = if p == u.plot {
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
                    if !q.can_begin_path(p) {
                        continue;
                    }
                    let Some(cmd) = plan
                        .take_path_to(p)
                        .and_then(|path| super::super::movement(v, u, path))
                    else {
                        break;
                    };
                    (cmd, Some(PendingStep::Pillage(unit)))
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
            key: _,
            unit,
            command,
            pending,
        } = best?;
        if let Some(step) = pending {
            self.activation.queue(step)
        }
        self.activation.done.push(unit);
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
    ) -> Option<Command> {
        let mut unguarded = targets
            .enemies
            .iter()
            .filter(|e| {
                let d = v.rules().unit(e.kind);
                (d.formation == c6_rules::FormationClass::Civilian
                    || !v.is_visible(e.plot) && support::is_support(v, e.kind))
                    && d.on_primary_layer()
                    && !d.is_combat()
                    && targets.single_primary_target(v, e)
            })
            .collect::<Vec<_>>();
        if unguarded.is_empty() {
            return None;
        }
        unguarded.sort_by_key(|e| !v.is_visible(e.plot));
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
                    if entrants.is_empty()
                        && (v.player().kind == PlayerKind::CityState && self.standing.contains(id)
                            || u.tribe
                                .and_then(|id| v.own_tribe(id))
                                .is_some_and(|t| t.defender == id))
                    {
                        waiting = Some(id);
                        continue;
                    }
                    entrants.extend(waiting.take());
                    entrants.push(id);
                }
                entrants.reverse();
                self.activation
                    .field_orders
                    .responders
                    .push((e.id, entrants));
            }
            while let Some(id) = self
                .activation
                .field_orders
                .responders
                .iter_mut()
                .find(|r| r.0 == e.id)?
                .1
                .pop()
            {
                let Some(u) = v.own_unit(id) else { continue };
                if !self.activation.available(id) || u.movement.is_zero() {
                    continue;
                }
                // ExecuteCivilianAttack submits the request even if a
                // previous responder has blocked the planned approach.
                let def = v.rules().unit(u.kind);
                if def.ranged == 0 && def.bombard == 0 {
                    self.activation.done.push(id);
                    self.activation.queue(PendingStep::FinishMoves(id));
                } else {
                    self.activation.field_orders.approaches.push((id, e.id));
                }
                let order = if !u.has_pending_operation() && v.can_step(id, e.plot) {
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
