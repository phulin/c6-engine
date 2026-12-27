//! Ordinary Barbarian tactical list, separate from an expedition's
//! city-scoped pillage operation. Targets enter in map-index order.
use super::*;
use c6_state::RememberedPlot;

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct FieldOrders {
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
            || targets.enemies.iter().any(|other| {
                other.plot == p && {
                    let d = v.rules().unit(other.kind);
                    d.on_primary_layer() || d.class == c6_rules::UnitClass::Religious
                }
            }))
    {
        return None;
    }
    Some(Site::Improvement)
}
fn eligible_unit(v: &PlayerView<'_>, u: &Unit, order: Option<&TacticalOrder<'_>>) -> bool {
    let def = v.rules().unit(u.kind);
    def.is_combat()
        && def.domain != Domain::Air
        && !u.movement.is_zero()
        && !matches!(
            order,
            Some(Scout { .. } | RaidCity { .. } | Garrison { .. } | FreeCityAssault { .. })
        )
        && !matches!(order,Some(DefendHome{home_plot,..}) if *home_plot==u.plot)
        && !u
            .tribe
            .and_then(|t| v.own_tribe(t))
            .is_some_and(|t| t.defender == u.id)
}
/// A prospective order stays local to this observation. Only the winner
/// updates the actor's activation or records an arrival continuation.
struct Loot {
    key: (Objective, PlotId),
    unit: UnitId,
    command: Command,
    pending: Option<PendingStep>,
}

impl MinorSeat {
    pub(super) fn loot(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        tier: Priority,
    ) -> Option<Command> {
        if v.player().kind != PlayerKind::Barbarian || v.turn() < 1 || tier <= Priority::Plunder {
            return None;
        }
        let sites = q.remembered_sites()?;
        sites.iter_ones().next()?;
        targets.exclusions.sites.observe(v, sites);
        let mut best: Option<Loot> = None;
        let mut candidates = Vec::new();
        for (unit, u) in v.owned_units() {
            if !self.activation.available(unit)
                || !eligible_unit(
                    v,
                    u,
                    TacticalOrder::for_unit(v, &self.operations, unit).as_ref(),
                )
            {
                continue;
            }
            let naval =
                v.rules().unit(u.kind).domain == Domain::Sea && v.conducts_coastal_raids(unit);
            let turns = if naval { 2 } else { 1 };
            let steps = q.step_bound(unit, turns);
            let radius = steps.saturating_add(u32::from(naval));
            if targets.exclusions.sites.excludes(u.plot, radius) {
                continue;
            }
            let mut empty = true;
            let start = v.remembered_plot(u.plot);
            candidates.clear();
            for (p, distance) in v.plots_within(u.plot, radius) {
                if !targets.exclusions.sites.contains(p) {
                    continue;
                }
                // Keep occupied, friendly and unreachable sites in the
                // exclusion proof even when they yield no current order.
                empty = false;
                let Some(kind) = site(v, targets, p) else {
                    continue;
                };
                if naval
                    && v.remembered_plot(p).is_some_and(|m| !m.terrain.is_water())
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
            if empty {
                targets.exclusions.sites.record(u.plot, radius);
            }
            if candidates.is_empty() {
                continue;
            }
            // Objective first, then target plot, then the original unit
            // manager order. A later source never wins an exact tie.
            candidates.sort_unstable_by_key(|&(key, _)| key);
            let mut searched = false;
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
                    if !searched {
                        q.reach(unit, turns);
                        searched = true;
                    }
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
                    let Some(cmd) = q
                        .take_path_to(unit, to)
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
    pub(super) support: bool,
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
    /// Prefer civilians to support, then plot index, then unit manager order.
    /// A barbarian support order can still lose to plunder, loot or safety.
    pub(super) fn capture_on_entry(
        &self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        civilians: bool,
        support: bool,
    ) -> Option<Capture> {
        use c6_rules::FormationClass;
        if !civilians && !support {
            return None;
        }
        let mut unguarded = targets
            .enemies
            .iter()
            .filter_map(|e| {
                let def = v.rules().unit(e.kind);
                let is_support = match def.formation {
                    FormationClass::Civilian if civilians => false,
                    FormationClass::Support if support => true,
                    _ => return None,
                };
                (def.on_primary_layer()
                    && !def.is_combat()
                    && !targets.traders.contains(&e.plot)
                    && v.visible_target(AttackMode::Melee, e.plot)
                        == Some(CombatTarget::Unit(e.id))
                    && v.iter_visible_foreign_units()
                        .filter(|other| {
                            other.plot == e.plot && v.rules().unit(other.kind).on_primary_layer()
                        })
                        .take(2)
                        .count()
                        == 1)
                    .then_some((is_support, e))
            })
            .collect::<Vec<_>>();
        unguarded.sort_by_key(|(s, e)| (*s, e.plot.index()));
        if unguarded.is_empty() {
            return None;
        }
        targets
            .exclusions
            .capture_targets(v, unguarded.iter().map(|(_, e)| e.plot));
        let mut end = unguarded.len();
        let mut best = None;
        for (id, u) in v.owned_units() {
            if end == 0 {
                break;
            }
            let def = v.rules().unit(u.kind);
            if !self.activation.available(id)
                || !def.can_capture_on_entry()
                || !eligible_unit(
                    v,
                    u,
                    TacticalOrder::for_unit(v, &self.operations, id).as_ref(),
                )
            {
                continue;
            }
            let steps = q.step_bound(id, 2);
            if targets.exclusions.captures.excludes(u.plot, steps) {
                continue;
            }
            let blocks_support = support && def.range == 0 && v.in_defensible_district(id);
            let mut empty = true;
            let mut nearby = unguarded
                .iter()
                .enumerate()
                .filter(|(_, (s, e))| {
                    if v.distance(u.plot, e.plot) > steps {
                        return false;
                    }
                    empty = false;
                    !(*s && blocks_support)
                        && !self
                            .activation
                            .field_orders
                            .approaches
                            .contains(&(id, e.id))
                })
                .peekable();
            let Some(&(first, _)) = nearby.peek() else {
                if empty {
                    targets.exclusions.captures.record(u.plot, steps);
                }
                continue;
            };
            if first >= end {
                continue;
            }
            q.reach(id, 2);
            for (index, &(is_support, e)) in nearby.take_while(|(i, _)| *i < end) {
                if !q.arrival(e.plot).is_some_and(|a| a.can_stop) || !q.can_begin_path(e.plot) {
                    continue;
                }
                let Some(command) = q
                    .take_path_to(id, e.plot)
                    .and_then(|p| super::super::movement(v, u, p))
                else {
                    break;
                };
                end = index;
                best = Some(Capture {
                    unit: id,
                    target: e.id,
                    support: is_support,
                    finish: def.ranged == 0 && def.bombard == 0,
                    command,
                });
                break;
            }
        }
        best
    }
}
