//! The trade and religious layers permit occupation rather than an attack
//! order. Re-resolve the named target after movement, including on resume.
use super::*;
use c6_sim::combat::occupation::Action;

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
    if targets.traders.contains(&plot) {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Order {
    unit: UnitId,
    mission: Option<Mission>,
    start: PlotId,
    target: UnitId,
    plot: PlotId,
    destination: PlotId,
    finish: bool,
}

#[derive(Clone, Copy)]
struct OptionAtPlot {
    order: Order,
    hp: i16,
    damage: i32,
    target_hp: i16,
    next_turn: bool,
    pass: u8,
}

impl OptionAtPlot {
    fn gain(&self, assigned: &[Self]) -> i32 {
        let mut damage = 0;
        let mut already = false;
        for other in assigned
            .iter()
            .filter(|o| o.order.target == self.order.target)
        {
            if !other.next_turn {
                damage += other.damage;
            }
            already |= other.order.unit == self.order.unit;
        }
        let over = damage - i32::from(self.target_hp) - i32::from(Unit::MAX_HP) * 25 / 256;
        let value = if self.next_turn {
            self.damage / 2
        } else {
            self.damage
        };
        if already {
            value + if over >= 0 { 100 } else { 0 }
        } else if over >= 0 {
            100 - over
        } else {
            value
        }
    }
}

fn guard(v: &PlayerView<'_>, u: &Unit) -> bool {
    u.tribe
        .and_then(|id| v.own_tribe(id))
        .is_some_and(|t| t.defender == u.id)
}

// FindUnitsInStrikingDistance first filters responders against a single
// target. Ranged responders need a reachable plot at their weapon range
// with movement left, even though condemnation requires entering the tile.
fn in_range(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    plot: PlotId,
    plunder: bool,
) -> bool {
    let def = v.rules().unit(u.kind);
    let range = if plunder {
        0
    } else {
        v.attack_range(u.id, AttackMode::Ranged)
            .or_else(|| v.attack_range(u.id, AttackMode::Bombard))
            .unwrap_or(0)
    };
    v.distance(u.plot, plot) == range
        || q.reach(u.id, if plunder { 1 } else { 2 }).iter().any(|a| {
            a.can_stop
                && v.distance(a.plot, plot) == range
                && (plunder || def.ranged == 0 || !a.remaining.is_zero())
        })
}

fn offer(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    mission: Option<Mission>,
    e: &c6_view::VisibleUnit,
    plunder: bool,
) -> Option<OptionAtPlot> {
    let def = v.rules().unit(u.kind);
    let ranged = def.range > 0;
    let (destination, next_turn) = if u.plot == e.plot {
        if u.embarked && !def.flags.fights_embarked {
            return None;
        }
        (u.plot, false)
    } else {
        let a = q
            .reach(u.id, if plunder { 1 } else { 2 })
            .iter()
            .find(|a| a.can_stop && a.plot == e.plot)
            .copied()?;
        if a.embarked && !def.flags.fights_embarked {
            return None;
        }
        if plunder {
            (e.plot, false)
        } else if ranged {
            let delay = a.remaining.is_zero() || !def.flags.can_attack_after_moving;
            if a.turn > 0 && delay {
                return None;
            }
            (e.plot, a.turn > 0 || delay)
        } else {
            // Melee plans reserve the parent of the target. The final
            // movement into the religious layer follows the approach pass.
            let path = q.take_path_to(u.id, e.plot)?;
            let parent = path
                .iter()
                .rev()
                .nth(1)
                .filter(|p| p.can_stop)
                .map_or(u.plot, |p| p.plot);
            if a.turn > 0 && parent == u.plot {
                return None;
            }
            (parent, a.turn > 0)
        }
    };
    if !plunder && destination != u.plot && (guard(v, u) || !next_turn && u.has_moved) {
        return None;
    }
    Some(OptionAtPlot {
        order: Order {
            unit: u.id,
            mission,
            start: u.plot,
            target: e.id,
            plot: e.plot,
            destination,
            finish: false,
        },
        hp: u.hp,
        damage: i32::from(e.hp) * 3 / 2,
        target_hp: e.hp,
        next_turn,
        pass: if def.bombard > 0 {
            0
        } else if def.ranged > 0 && def.ranged >= def.melee {
            1
        } else {
            2
        },
    })
}

impl MinorSeat {
    pub(super) fn next_occupation(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        while let Some(order) = self.activation.volley.occupations.pop() {
            let id = order.unit;
            let Some(u) = v.own_unit(id) else { continue };
            if !self.activation.available(id)
                || u.plot != order.start
                || u.movement.is_zero()
                || TacticalOrder::for_unit(v, &self.operations, id).and_then(|o| o.key())
                    != order.mission
                || !targets
                    .enemies
                    .iter()
                    .any(|e| e.id == order.target && e.plot == order.plot)
            {
                continue;
            }
            let Some(action) = v.visible_occupation_target(order.target) else {
                continue;
            };
            if !exposed(v, targets, order.plot, action) {
                continue;
            }
            if u.plot == order.plot {
                if let Some(cmd) = act(v, targets, id, order.target) {
                    self.activation.done.push(id);
                    return Some(cmd);
                }
                continue;
            }
            let Some(path) = q.route(id, order.destination) else {
                continue;
            };
            let Some(stop) = path.last() else { continue };
            if order.finish
                && (stop.turn > 0 || stop.embarked && !v.rules().unit(u.kind).flags.fights_embarked)
            {
                continue;
            }
            let Some(cmd) = super::super::movement(v, u, path) else {
                continue;
            };
            if order.finish {
                self.activation.done.push(id);
                if !stop.remaining.is_zero() {
                    self.activation.queue(PendingStep::Occupy {
                        unit: PendingActor::for_unit(v, &self.operations, id),
                        plot: order.plot,
                        target: order.target,
                    });
                }
            } else if !self
                .activation
                .volley
                .occupations
                .iter()
                .any(|o| o.unit == id)
            {
                self.activation.done.push(id);
            }
            return Some(cmd);
        }
        None
    }

    pub(super) fn occupy_target(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        tier: Priority,
        anchor: Option<usize>,
    ) -> Option<Command> {
        let plunder = tier == Priority::Plunder;
        let action = if plunder {
            Action::Plunder
        } else {
            Action::Condemn
        };
        let mut candidates = targets
            .enemies
            .iter()
            .filter(|e| {
                let d = v.rules().unit(e.kind);
                (if plunder {
                    d.flags.is_trader
                } else {
                    d.class == c6_rules::UnitClass::Religious
                }) && v.visible_occupation_target(e.id) == Some(action)
                    && exposed(v, targets, e.plot, action)
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|e| e.plot.index());
        for first in &candidates {
            if anchor.is_some_and(|i| i < first.plot.index()) {
                break;
            }
            let mut units = Vec::new();
            let mut deferred = None;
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
                if matches!(
                    role,
                    Some(Scout { .. } | Garrison { .. } | RaidCity { .. } | FreeCityAssault { .. })
                ) || matches!(role,Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if home_plot==u.plot&&!guard(v,u)||v.distance(home_plot,first.plot)>4)
                    || !plunder
                        && def.range == 0
                        && def.bombard == 0
                        && v.in_defensible_district(id)
                    || !in_range(v, q, u, first.plot, plunder)
                {
                    continue;
                }
                let pair = (u, role.and_then(|o| o.key()));
                if guard(v, u) && units.is_empty() {
                    deferred = Some(pair);
                    continue;
                }
                units.extend(deferred.take());
                units.push(pair);
            }
            if units.is_empty() {
                continue;
            }
            let mut choices = Vec::new();
            for e in candidates.iter().filter(|e| {
                if plunder {
                    e.id == first.id
                } else {
                    v.distance(e.plot, first.plot) < 6
                }
            }) {
                for &(u, mission) in &units {
                    if matches!(TacticalOrder::for_unit(v,&self.operations,u.id),Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if v.distance(home_plot,e.plot)>4)
                    {
                        continue;
                    }
                    if let Some(c) = offer(v, q, u, mission, e, plunder) {
                        choices.push(c);
                        if plunder {
                            break;
                        }
                    }
                }
            }
            let mut selected = volley::assign_positions(
                choices,
                |c| c.order.unit,
                |c| c.order.destination,
                |c| c.order.plot,
                OptionAtPlot::gain,
            );
            selected.sort_by_key(|c| {
                (
                    v.distance(c.order.start, c.order.destination),
                    std::cmp::Reverse(c.hp),
                    c.order.unit.index(),
                )
            });
            // Store a real group plan only. A lone final movement uses the
            // activation's ordinary one-shot continuation.
            let mut orders = Vec::new();
            for c in &selected {
                if c.order.start != c.order.destination
                    && (c.next_turn || c.order.destination != c.order.plot || selected.len() > 1)
                {
                    orders.push(c.order);
                }
            }
            selected.sort_by_key(|c| c.pass);
            for c in selected.iter().filter(|c| !c.next_turn) {
                let mut o = c.order;
                if orders.iter().any(|a| a.unit == o.unit) {
                    o.start = o.destination;
                }
                o.destination = o.plot;
                o.finish = true;
                orders.push(o);
            }
            self.activation
                .volley
                .occupations
                .extend(orders.into_iter().rev());
            if let Some(cmd) = self.next_occupation(v, targets, q) {
                return Some(cmd);
            }
        }
        None
    }
}
