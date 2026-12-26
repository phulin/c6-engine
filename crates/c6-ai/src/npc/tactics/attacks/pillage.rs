//! Ordinary Barbarian tactical list, separate from an expedition's
//! city-scoped pillage operation. Targets enter in map-index order.
use super::*;
use c6_state::RememberedPlot;

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct FieldOrders {
    approaches: Vec<(UnitId, UnitId)>,
    coastal: Vec<(UnitId, PlotId)>,
    on_arrival: Option<(UnitId, PlotId, Site)>,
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
        && targets.enemies.iter().any(|other| {
            other.plot == p && {
                let d = v.rules().unit(other.kind);
                d.on_primary_layer()
                    || d.flags.is_trader
                    || d.class == c6_rules::UnitClass::Religious
            }
        })
    {
        return None;
    }
    Some(Site::Improvement)
}
fn eligible_unit(v: &PlayerView<'_>, u: &Unit, order: Option<&NpcOperation>) -> bool {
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
impl NpcAiState {
    pub(super) fn after_approach(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
    ) -> Option<Command> {
        let (unit, to, kind) = self.activation.field_orders.on_arrival.take()?;
        (v.own_unit(unit)?.plot == to && site(v, targets, to) == Some(kind) && v.can_pillage(unit))
            .then_some(Command::Combat(CombatOrder::Pillage { unit }))
    }
    pub(super) fn loot(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        tier: Priority,
    ) -> Option<Command> {
        if v.player().kind != PlayerKind::Barbarian || v.turn() < 1 || tier <= Priority::Plunder {
            return None;
        }
        let units = v
            .owned_units()
            .filter(|(id, u)| {
                self.activation.available(*id)
                    && eligible_unit(
                        v,
                        u,
                        targets
                            .orders
                            .get(id.index())
                            .and_then(|&i| self.operations.get(i)),
                    )
            })
            .collect::<Vec<_>>();
        if units.is_empty() {
            return None;
        }
        let sites = v
            .player()
            .discovered
            .iter_ones()
            .filter_map(|i| {
                let p = PlotId::new(i as u32);
                Some((p, site(v, targets, p)?))
            })
            .collect::<Vec<_>>();
        if sites.is_empty() {
            return None;
        }
        // A source contributes one reach result for the entire target list.
        // Keep target order first, then the unit manager's order for ties.
        let mut candidates = Vec::new();
        for (unit, u) in units {
            let naval =
                v.rules().unit(u.kind).domain == Domain::Sea && v.conducts_coastal_raids(unit);
            let turns = if naval { 2 } else { 1 };
            let reach = q.reach(unit, turns);
            let start = v.remembered_plot(u.plot);
            for &(p, kind) in &sites {
                if naval
                    && v.remembered_plot(p).is_some_and(|m| !m.terrain.is_water())
                    && !self.activation.field_orders.coastal.contains(&(unit, p))
                {
                    // CanReach uses exactly one tile of range and accepts
                    // an approach even if it exhausts this turn's movement.
                    let position = if v.distance(u.plot, p) == 1 {
                        v.iter_coastal_raid_targets(unit)
                            .any(|t| t == p)
                            .then_some(u.plot)
                    } else {
                        reach
                            .iter()
                            .find(|a| {
                                a.can_stop
                                    && v.distance(a.plot, p) == 1
                                    && v.remembered_plot(a.plot)
                                        .is_some_and(|m| m.terrain.is_water())
                            })
                            .map(|a| a.plot)
                    };
                    if let Some(to) = position {
                        candidates.push((Objective::Coastal, p, unit, u, to, turns, kind));
                    }
                }
                let order = match kind {
                    Site::District => Objective::District,
                    Site::Improvement => Objective::Improvement,
                };
                if p == u.plot {
                    if v.can_pillage(unit) {
                        candidates.push((order, p, unit, u, p, turns, kind));
                    }
                } else if !start.is_some_and(|m| match kind {
                    Site::District => m.district_kind.is_some(),
                    Site::Improvement => m.improvement.is_some(),
                }) && reach
                    .iter()
                    .any(|a| a.turn == 0 && a.can_stop && a.plot == p)
                {
                    candidates.push((order, p, unit, u, p, turns, kind));
                }
            }
        }
        candidates.sort_by_key(|(order, p, ..)| (*order, p.index()));
        for (order, p, unit, u, to, turns, kind) in candidates {
            let cmd = if u.plot != to {
                q.reach(unit, turns);
                let Some(path) = q.take_path_to(unit, to) else {
                    continue;
                };
                let Some(cmd) = super::super::movement(v, u, path) else {
                    continue;
                };
                if order == Objective::Coastal {
                    self.activation.coastal_follow_up = Some((unit, p));
                } else {
                    self.activation.field_orders.on_arrival = Some((unit, p, kind));
                }
                cmd
            } else if order == Objective::Coastal {
                Command::Combat(CombatOrder::CoastalRaid { unit, plot: p })
            } else {
                Command::Combat(CombatOrder::Pillage { unit })
            };
            if order == Objective::Coastal {
                // A raider with movement remaining may retreat at the
                // Move To Safety row. Do not process the same pair again.
                self.activation.field_orders.coastal.push((unit, p));
            } else {
                self.activation.done.push(unit);
            }
            return Some(cmd);
        }
        None
    }
}

impl NpcAiState {
    // ExecuteCivilianAttack requests movement onto the target. Units
    // with ranged weapons can still act after a successful capture.
    pub(super) fn capture_on_entry(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        support: bool,
    ) -> Option<Command> {
        use c6_rules::FormationClass;
        let formation = if support {
            FormationClass::Support
        } else {
            FormationClass::Civilian
        };
        let mut unguarded = targets
            .enemies
            .iter()
            .filter(|e| {
                let def = v.rules().unit(e.kind);
                def.formation == formation
                    && def.on_primary_layer()
                    && !def.is_combat()
                    && !occupation::trade_layer(v, targets, e.plot)
                    && v.visible_target(AttackMode::Melee, e.plot) == Some(CombatTarget::Unit(e.id))
                    && v.iter_visible_foreign_units()
                        .filter(|other| {
                            other.plot == e.plot && v.rules().unit(other.kind).on_primary_layer()
                        })
                        .count()
                        == 1
            })
            .collect::<Vec<_>>();
        unguarded.sort_by_key(|e| e.plot.index());
        for e in unguarded {
            for (id, u) in v.owned_units() {
                let def = v.rules().unit(u.kind);
                if !self.activation.available(id)
                    || !eligible_unit(
                        v,
                        u,
                        targets
                            .orders
                            .get(id.index())
                            .and_then(|&i| self.operations.get(i)),
                    )
                    || !def.can_capture_on_entry()
                    || self
                        .activation
                        .field_orders
                        .approaches
                        .contains(&(id, e.id))
                    || support && def.range == 0 && v.in_defensible_district(id)
                {
                    continue;
                }
                if !q
                    .reach(id, 2)
                    .iter()
                    .any(|a| a.plot == e.plot && a.can_stop)
                {
                    continue;
                }
                let Some(cmd) = q
                    .take_path_to(id, e.plot)
                    .and_then(|path| super::super::movement(v, u, path))
                else {
                    continue;
                };
                if def.ranged == 0 && def.bombard == 0 {
                    self.activation.done.push(id);
                } else {
                    self.activation.field_orders.approaches.push((id, e.id));
                }
                return Some(cmd);
            }
        }
        None
    }
}
