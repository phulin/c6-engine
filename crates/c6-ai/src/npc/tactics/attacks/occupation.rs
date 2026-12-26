//! The trade and religious layers permit occupation rather than an attack
//! order. Re-resolve the named target after movement, including on resume.
use super::*;
use c6_sim::combat::occupation::Action;

pub(super) fn trade_layer(v: &PlayerView<'_>, targets: &Targets, plot: PlotId) -> bool {
    targets
        .enemies
        .iter()
        .any(|e| e.plot == plot && v.rules().unit(e.kind).flags.is_trader)
}

fn exposed(v: &PlayerView<'_>, targets: &Targets, plot: PlotId, action: Action) -> bool {
    match v.visible_target(AttackMode::Melee, plot) {
        Some(CombatTarget::Unit(id))
            if action == Action::Plunder
                && targets
                    .enemies
                    .iter()
                    .any(|e| e.id == id && v.rules().unit(e.kind).flags.capturable_civilian) => {}
        Some(_) => return false,
        None => {}
    }
    if action == Action::Plunder {
        return true;
    }
    if trade_layer(v, targets, plot) {
        return false;
    }
    let religious = |k| v.rules().unit(k).class == c6_rules::UnitClass::Religious;
    !v.owned_units()
        .any(|(_, u)| u.plot == plot && religious(u.kind))
        && v.iter_visible_foreign_units()
            .filter(|e| e.plot == plot && religious(e.kind))
            .count()
            == 1
}

pub(in crate::npc::tactics) fn act(
    v: &PlayerView<'_>,
    targets: &Targets,
    unit: UnitId,
    target: UnitId,
) -> Option<Command> {
    let u = v.own_unit(unit)?;
    if !targets
        .enemies
        .iter()
        .any(|e| e.id == target && e.plot == u.plot)
    {
        return None;
    }
    let action = v.visible_occupation_target(target)?;
    if !exposed(v, targets, u.plot, action) {
        return None;
    }
    Some(Command::Combat(match action {
        Action::Plunder if v.can_plunder_trade_route(unit) => {
            CombatOrder::PlunderTradeRoute { unit }
        }
        Action::Condemn if v.can_condemn_heretic(unit) => CombatOrder::CondemnHeretic { unit },
        _ => return None,
    }))
}

impl MinorSeat {
    pub(super) fn occupy_target(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        tier: Priority,
        anchor: Option<usize>,
    ) -> Option<Command> {
        // Plunder Trader is in the ordinary Barbarian list only. At war,
        // Attack Low Priority also considers religious units for all NPCs.
        let mut candidates = Vec::new();
        for e in &targets.enemies {
            let def = v.rules().unit(e.kind);
            if !def.flags.is_trader && def.class != c6_rules::UnitClass::Religious {
                continue;
            }
            let Some(action) = v.visible_occupation_target(e.id) else {
                continue;
            };
            let priority = match action {
                Action::Plunder if v.player().kind == PlayerKind::Barbarian => Priority::Plunder,
                Action::Plunder => continue,
                Action::Condemn => Priority::Low,
            };
            if priority != tier
                || anchor.is_some_and(|i| i < e.plot.index())
                || !exposed(v, targets, e.plot, action)
            {
                continue;
            }
            candidates.push((priority, e));
        }
        candidates.sort_by_key(|(priority, e)| (*priority, e.plot.index()));
        for (priority, e) in candidates {
            let turns = if priority == Priority::Plunder { 1 } else { 2 };
            let mut best = None;
            for (id, u) in v.owned_units() {
                let def = v.rules().unit(u.kind);
                if u.movement.is_zero()
                    || !self.activation.available(id)
                    || !def.is_combat()
                    || def.domain == Domain::Air
                {
                    continue;
                }
                let role = TacticalOrder::for_unit(v, &self.operations, id);
                let order = role.as_ref();
                if matches!(
                    order,
                    Some(Scout { .. } | Garrison { .. } | RaidCity { .. } | FreeCityAssault { .. })
                ) || matches!(order,Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if *home_plot==u.plot||v.distance(*home_plot,e.plot)>4)
                    || u.tribe
                        .and_then(|t| v.own_tribe(t))
                        .is_some_and(|t| t.defender == id)
                    || priority == Priority::Low && def.range == 0 && v.in_defensible_district(id)
                {
                    continue;
                }
                if u.plot == e.plot {
                    if let Some(cmd) = act(v, targets, id, e.id) {
                        best = Some((false, id, cmd));
                        break;
                    }
                    continue;
                }
                let Some(a) = q
                    .reach(id, turns)
                    .iter()
                    .find(|a| a.plot == e.plot && a.can_stop)
                    .copied()
                else {
                    continue;
                };
                if a.embarked && !def.flags.fights_embarked {
                    continue;
                }
                let delayed = a.turn > 0 || a.remaining.is_zero();
                if priority == Priority::Low
                    && (!delayed && u.has_moved || a.turn > 0 && a.remaining.is_zero())
                {
                    continue;
                }
                if let Some(path) = q.take_path_to(id, e.plot)
                    && let Some(cmd) = super::super::movement(v, u, path)
                {
                    if best.is_none() || !delayed {
                        best = Some((delayed, id, cmd));
                    }
                    if !delayed || priority == Priority::Plunder {
                        break;
                    }
                }
            }
            if let Some((delayed, id, cmd)) = best {
                self.activation.done.push(id);
                if !delayed && matches!(cmd, Command::Movement(_)) {
                    self.activation.queue(PendingStep::Occupy {
                        unit: PendingActor::for_unit(v, &self.operations, id),
                        plot: e.plot,
                        target: e.id,
                    });
                }
                return Some(cmd);
            }
        }
        None
    }
}
