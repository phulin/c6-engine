//! The trade and religious layers permit occupation rather than an attack
//! order. Re-resolve the named target after movement, including on resume.
use super::*;
use c6_sim::combat::occupation::Action;

pub(super) fn exposed(v: &PlayerView<'_>, targets: &Targets, plot: PlotId, action: Action) -> bool {
    if v.is_visible_camp(plot) || v.is_visible_village(plot) {
        return false;
    }
    match v.visible_target(AttackMode::Melee, plot) {
        Some(CombatTarget::Unit(id))
            if action == Action::Plunder
                && targets
                    .enemies
                    .iter()
                    .any(|e| e.id == id && !v.rules().unit(e.kind).is_combat()) => {}
        Some(_) => return false,
        None => {}
    }
    if action == Action::Plunder {
        return true;
    }
    if targets.traders.contains(&plot)
        || targets
            .foreign_primary
            .iter()
            .filter(|&&p| p == plot)
            .take(2)
            .count()
            == 1
    {
        return false;
    }
    let religious = |k| v.rules().unit(k).class == c6_rules::UnitClass::Religious;
    !v.owned_units()
        .any(|(_, u)| u.plot == plot && religious(u.kind))
        && targets
            .foreign_religious
            .iter()
            .filter(|&&p| p == plot)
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
    occupant: Option<UnitId>,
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

pub(super) fn weapon_range(v: &PlayerView<'_>, u: &Unit) -> u32 {
    v.attack_range(u.id, AttackMode::Ranged)
        .or_else(|| v.attack_range(u.id, AttackMode::Bombard))
        .unwrap_or(0)
}

// FindUnitsInStrikingDistance first filters responders against a single
// target. Ranged responders need a reachable plot at their weapon range
// with movement left, even though condemnation requires entering the tile.
pub(super) fn in_range(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    plot: PlotId,
    plunder: bool,
) -> bool {
    let def = v.rules().unit(u.kind);
    let range = if plunder { 0 } else { weapon_range(v, u) };
    let gap = v.distance(u.plot, plot).abs_diff(range);
    let turns = if plunder { 1 } else { 2 };
    gap == 0
        || gap <= q.step_bound(u.id, turns)
            && q.reach(u.id, turns).iter().any(|a| {
                a.can_stop
                    && v.distance(a.plot, plot) == range
                    && (plunder || def.ranged == 0 || !a.remaining.is_zero())
            })
}

fn offers(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    ops: &[NpcOperation],
    (u, mission): (&Unit, Option<Mission>),
    e: &c6_view::VisibleUnit,
    plunder: bool,
    choices: &mut Vec<OptionAtPlot>,
) {
    let def = v.rules().unit(u.kind);
    let mut add = |destination, occupant, next_turn| {
        choices.push(OptionAtPlot {
            order: Order {
                unit: u.id,
                mission,
                start: u.plot,
                target: e.id,
                plot: e.plot,
                destination,
                occupant,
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
    };
    if plunder {
        let embarked = if u.plot == e.plot {
            u.embarked
        } else {
            let Some(a) = q.arrival(e.plot) else { return };
            a.embarked
        };
        if !embarked || def.flags.fights_embarked {
            add(e.plot, None, false)
        }
        return;
    }
    for p in q.occupation_positions(u.id, e.plot) {
        if p.plot != u.plot && (guard(v, u) || !p.next_turn && u.has_moved)
            || p.occupant
                .is_some_and(|id| !volley::same_controller(v, ops, u.id, id))
        {
            continue;
        }
        add(p.plot, p.occupant, p.next_turn);
    }
}

// Store spans in the current decision's offer list. Even an empty span
// admits a field responder: its presence can release a waiting defender.
#[derive(Default)]
struct Group {
    waiting: Option<std::ops::Range<usize>>,
    sources: Vec<std::ops::Range<usize>>,
}
impl Group {
    fn admit(&mut self, span: std::ops::Range<usize>, guard: bool) {
        if guard && self.sources.is_empty() {
            self.waiting = Some(span);
        } else {
            self.sources.extend(self.waiting.take());
            self.sources.push(span);
        }
    }
}

impl MinorSeat {
    // Complete a unit's entire recruitment and offer pass before changing
    // sources. Only the current source's reach survives in SpatialQueries.
    fn occupation_groups(
        &self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        candidates: &[&c6_view::VisibleUnit],
        count: usize,
        plunder: bool,
    ) -> (Vec<Group>, Vec<OptionAtPlot>) {
        let mut groups: Vec<_> = (0..count).map(|_| Group::default()).collect();
        let mut options = Vec::new();
        let mut joined = Vec::new();
        let turns = if plunder { 1 } else { 2 };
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
            let guard = guard(v, u);
            let home = match role {
                Some(Scout { .. } | Garrison { .. } | RaidCity { .. } | FreeCityAssault { .. }) => {
                    continue;
                }
                Some(DefendHome { home_plot, .. } | Relief { home_plot, .. }) => Some(home_plot),
                None => None,
            };
            if home == Some(u.plot) && !guard
                || !plunder && def.range == 0 && def.bombard == 0 && v.in_defensible_district(id)
            {
                continue;
            }
            let allowed = |plot| home.is_none_or(|p| v.distance(p, plot) <= 4);
            let range = if plunder { 0 } else { weapon_range(v, u) };
            let mut bound = None;
            joined.clear();
            let mut searched = false;
            for (i, e) in candidates[..count].iter().enumerate() {
                let gap = v.distance(u.plot, e.plot).abs_diff(range);
                if !allowed(e.plot) {
                    continue;
                }
                if gap != 0 {
                    if gap > *bound.get_or_insert_with(|| q.step_bound(id, turns)) {
                        continue;
                    }
                    if !searched {
                        q.reach(id, turns);
                        searched = true;
                    }
                    if !support::reachable(v, q, e.plot, range, !plunder && def.ranged != 0) {
                        continue;
                    }
                }
                joined.push(i);
            }
            if joined.is_empty() {
                continue;
            }
            // Finish probing arrivals before positions close the index.
            // The weapon ring can admit a responder to a different target.
            let start = options.len();
            let pair = (u, role.and_then(|o| o.key()));
            if plunder {
                for &i in &joined {
                    offers(
                        v,
                        q,
                        &self.operations,
                        pair,
                        candidates[i],
                        true,
                        &mut options,
                    );
                }
            } else {
                let bound = bound.unwrap_or_else(|| q.step_bound(id, turns));
                for e in candidates {
                    if allowed(e.plot)
                        && v.distance(u.plot, e.plot) <= bound
                        && joined
                            .iter()
                            .any(|&i| v.distance(candidates[i].plot, e.plot) < 6)
                    {
                        offers(v, q, &self.operations, pair, e, false, &mut options);
                    }
                }
            }
            for &i in &joined {
                groups[i].admit(start..options.len(), guard);
            }
        }
        (groups, options)
    }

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
            let (cmd, can_act) = if let Some(other) = order.occupant.filter(|&other| {
                v.own_unit(other)
                    .is_some_and(|ally| ally.plot == order.destination)
            }) {
                if !volley::same_controller(v, &self.operations, id, other)
                    || !v.can_swap_units(id, other)
                {
                    continue;
                }
                (
                    Command::Movement(MovementOrder::SwapUnits {
                        first: id,
                        second: other,
                    }),
                    true,
                )
            } else {
                let Some(path) = q.route(id, order.destination) else {
                    continue;
                };
                let Some(stop) = path.last() else { continue };
                if order.finish
                    && (stop.turn > 0
                        || stop.embarked && !v.rules().unit(u.kind).flags.fights_embarked)
                {
                    continue;
                }
                let Some(cmd) = super::super::movement(v, u, path) else {
                    continue;
                };
                (cmd, !stop.remaining.is_zero())
            };
            if order.finish {
                self.activation.done.push(id);
                if can_act {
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
        let count =
            candidates.partition_point(|e| anchor.is_none_or(|limit| e.plot.index() <= limit));
        if count == 0 {
            return None;
        }
        let (groups, options) = self.occupation_groups(v, q, &candidates, count, plunder);
        for (first, group) in candidates.iter().zip(groups) {
            let mut choices = Vec::new();
            for span in group.sources {
                choices.extend(options[span].iter().copied().filter(|c| {
                    if plunder {
                        c.order.target == first.id
                    } else {
                        v.distance(c.order.plot, first.plot) < 6
                    }
                }));
                if plunder && !choices.is_empty() {
                    break;
                }
            }
            if choices.is_empty() {
                continue;
            }
            // Restore target-first assignment order, preserving the
            // responder and parent order inside every plot.
            choices.sort_by_key(|c| c.order.plot.index());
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
            let mut selected =
                volley::vacate_first(selected, |s| s.order.unit, |s| s.order.occupant);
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
                    o.occupant = None;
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

#[cfg(test)]
mod tests {
    use super::Group;

    #[test]
    fn admission_releases_only_the_last_waiting_guard_even_when_the_field_unit_has_no_offer() {
        let mut group = Group::default();
        group.admit(0..1, true);
        group.admit(1..2, true);
        assert!(group.sources.is_empty());
        group.admit(2..2, false);
        group.admit(2..4, true);
        assert_eq!(group.sources, [1..2, 2..2, 2..4]);
    }
}
