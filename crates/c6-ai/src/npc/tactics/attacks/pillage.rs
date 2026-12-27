//! Ordinary Barbarian tactical list, separate from an expedition's
//! city-scoped pillage operation. Targets enter in map-index order.
use super::*;
use c6_state::RememberedPlot;

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct FieldOrders {
    pub(super) anchors: [Option<PlotId>; 3],
    approaches: Vec<(UnitId, UnitId)>,
    coastal: Vec<(UnitId, PlotId)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) enum Site {
    District,
    Improvement,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Objective {
    Coastal,
    District,
    Improvement,
}

pub(in crate::npc::tactics) fn site(
    v: &PlayerView<'_>,
    targets: &Targets,
    p: PlotId,
) -> Option<Site> {
    let tile = v.remembered_plot(p)?;
    if !tile.owner().is_some_and(|owner| v.is_at_war(owner)) {
        return None;
    }
    if tile.district_kind.is_some()
        && tile.navigation & RememberedPlot::DISTRICT_ACTIVE != 0
        && v.rules().district(tile.district_kind).specialty
    {
        return Some(Site::District);
    }
    if tile.improvement.is_none() || tile.improvement_pillaged {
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
    allowed && (v.player().kind != PlayerKind::CityState || refuge::tactical(v, u))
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
                        if (tile.improvement.is_none() || tile.improvement_pillaged)
                            && tile.navigation & RememberedPlot::DISTRICT_ACTIVE == 0
                        {
                            continue;
                        }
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
                            && !self.activation.field_orders.coastal.contains(&(unit, p))
                        {
                            candidates.push(((Objective::Coastal, p), kind));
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
                        candidates.push(((order, p), kind));
                    }
                },
            );
            if candidates.is_empty() {
                continue;
            }
            // Objective first, then target plot, then the original unit
            // manager order. A later source never wins an exact tie.
            candidates.sort_unstable_by_key(|&(key, _)| key);
            for &(key @ (order, p), kind) in &candidates {
                if best.as_ref().is_some_and(|old| old.key <= key) {
                    break;
                }
                let coastal = order == Objective::Coastal;
                let (command, pending) = if coastal && v.distance(u.plot, p) == 1 {
                    if !v.iter_coastal_raid_targets(unit).any(|t| t == p) {
                        continue;
                    }
                    (
                        Command::Combat(CombatOrder::CoastalRaid { unit, plot: p }),
                        None,
                    )
                } else if !coastal && p == u.plot {
                    if !v.can_pillage(unit) {
                        continue;
                    }
                    (Command::Combat(CombatOrder::Pillage { unit }), None)
                } else {
                    let q = plan.reach();
                    let to = if coastal {
                        // CanReach picks the first water stop in search
                        // order, independent of the direction enumeration.
                        let Some((_, to)) = v
                            .neighbors(p)
                            .into_iter()
                            .filter(|to| to.is_some())
                            .filter_map(|to| {
                                let rank = q.arrival_index(to)?;
                                v.remembered_plot(to)
                                    .is_some_and(|m| m.terrain.is_water())
                                    .then_some((rank, to))
                            })
                            .min_by_key(|&(rank, _)| rank)
                        else {
                            continue;
                        };
                        if !q.can_begin_path(to) {
                            continue;
                        }
                        to
                    } else {
                        if !q.arrival(p).is_some_and(|a| a.can_stop && a.turn == 0) {
                            continue;
                        }
                        p
                    };
                    let Some(cmd) = plan
                        .take_path_to(to)
                        .and_then(|path| super::super::movement(v, u, path))
                    else {
                        break;
                    };
                    let actor = PendingActor::for_unit(v, &self.operations, unit);
                    let step = if coastal {
                        PendingStep::CoastalRaid {
                            unit: actor,
                            from: to,
                            plot: p,
                        }
                    } else {
                        PendingStep::Pillage {
                            unit: actor,
                            plot: p,
                            site: kind,
                        }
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

pub(super) struct Capture {
    unit: UnitId,
    target: UnitId,
    finish: bool,
    command: Command,
}
impl Capture {
    pub(super) fn issue(self, activation: &mut Activation) -> Command {
        if self.finish {
            activation.done.push(self.unit)
        } else {
            activation
                .field_orders
                .approaches
                .push((self.unit, self.target));
        }
        self.command
    }
}

impl MinorSeat {
    /// PlotCivilianAttackMoves uses its own list. An exposed support
    /// unit instead belongs to the ordinary military assignment pass.
    pub(super) fn capture_on_entry(
        &self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Capture> {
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
        // FindUnitsInStrikingDistance holds only the last defender seen
        // for each civilian until a non-defender can also reach it.
        let mut waiting: Vec<Option<Capture>> = (0..unguarded.len()).map(|_| None).collect();
        let mut best = None;
        for (id, u) in v.units_in_slot_order() {
            if v.player().kind == c6_state::PlayerKind::CityState && !refuge::tactical(v, u) {
                continue;
            }
            if u.movement.is_zero() || !self.activation.available(id) {
                continue;
            }
            let def = v.rules().unit(u.kind);
            if !def.can_capture_on_entry() || !eligible_unit(v, u, &self.operations) {
                continue;
            }
            let Some(mut plan) = q.prepare_reach(id, 2) else {
                continue;
            };
            let mut bound = None;
            let mut searched = false;
            for (index, e) in unguarded.iter().enumerate() {
                if self
                    .activation
                    .field_orders
                    .approaches
                    .contains(&(id, e.id))
                {
                    continue;
                }
                if !searched {
                    let distance = v.distance(u.plot, e.plot);
                    if distance > 1 && distance > *bound.get_or_insert_with(|| plan.bound()) {
                        continue;
                    }
                    // One indexed reach answers all remaining goals, even
                    // if the first one is blocked or requires waiting.
                    searched = true;
                }
                let q = plan.reach();
                if !q.arrival(e.plot).is_some_and(|a| a.can_stop) || !q.can_begin_path(e.plot) {
                    continue;
                }
                // PlotCivilianAttackMoves requests the target with 0x10.
                // An adjacent legal capture is already a single entry step.
                let command = if v.can_step(id, e.plot) {
                    Command::Movement(MovementOrder::MoveUnit {
                        unit: id,
                        to: e.plot,
                    })
                } else {
                    Command::Movement(MovementOrder::AttackMove {
                        unit: id,
                        destination: e.plot,
                    })
                };
                let candidate = Capture {
                    unit: id,
                    target: e.id,
                    finish: def.ranged == 0 && def.bombard == 0,
                    command,
                };
                if v.player().kind == PlayerKind::CityState && self.standing.contains(id) {
                    waiting[index] = Some(candidate);
                    continue;
                }
                best = Some(waiting[index].take().unwrap_or(candidate));
                // Later responders can only improve the target plot.
                // The first responder wins ties at the same destination.
                if index == 0 {
                    return best;
                }
                unguarded.truncate(index);
                break;
            }
        }
        best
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
