//! Assign one firing position per attacker and one attacker per position.
//! The only persistent data are outstanding moves and attacks. Reach,
//! damage estimates and target priorities belong to one observed batch.
use super::*;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Aim {
    mission: Option<Mission>,
    unit: UnitId,
    start: PlotId,
    origin: PlotId,
    target: PlotId,
    defender: CombatTarget,
    mode: AttackMode,
    next_turn: bool,
    occupant: Option<UnitId>,
}

impl From<&Shot> for Aim {
    fn from(s: &Shot) -> Self {
        Self {
            unit: s.unit,
            mission: s.mission,
            start: s.start,
            origin: s.origin,
            target: s.attack.target_plot,
            defender: s.attack.target,
            mode: s.attack.mode,
            next_turn: s.next_turn,
            occupant: s.occupant,
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct Volley {
    pub(super) siege: assault::Deployment,
    pub(super) occupations: Vec<occupation::Order>,
    moves: Vec<Aim>,
    fire: Vec<Aim>,
}

pub(super) fn same_controller(
    v: &PlayerView<'_>,
    ops: &[NpcOperation],
    unit: UnitId,
    other: UnitId,
) -> bool {
    let Some(friend) = v.own_unit(other) else {
        return false;
    };
    let friend_order = TacticalOrder::for_unit(v, ops, other);
    if matches!(friend_order.as_ref(), Some(Scout { .. } | Garrison { .. }))
        || matches!(friend_order.as_ref(),Some(DefendHome{home_plot,..}) if *home_plot==friend.plot)
        || friend
            .tribe
            .and_then(|id| v.own_tribe(id))
            .is_some_and(|t| t.defender == other)
    {
        return false;
    }
    let expedition = |id| {
        TacticalOrder::for_unit(v, ops, id)
            .filter(|o| matches!(o, RaidCity { .. } | FreeCityAssault { .. }))
            .and_then(|o| o.key())
    };
    expedition(unit) == expedition(other)
}

pub(super) fn collect(
    v: &PlayerView<'_>,
    targets: &Targets,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    ops: &[NpcOperation],
    shots: &mut Vec<Shot>,
    tier: &mut Priority,
    units_only: bool,
) {
    let role = TacticalOrder::for_unit(v, ops, u.id);
    let order = role.as_ref();
    let objective = assault::objective(order, u, v).filter(|_| !units_only);
    let cities_only = !units_only && matches!(order, Some(FreeCityAssault { .. }));
    if targets.enemies.is_empty() && objective.is_none() {
        return;
    }
    let def = v.rules().unit(u.kind);
    let Some(moves) = v.movement_allowance(u.id) else {
        return;
    };
    for mode in [AttackMode::Bombard, AttackMode::Ranged, AttackMode::Melee] {
        if !def.supports_attack_mode(mode) {
            continue;
        }
        let Some(range) = v.attack_range(u.id, mode) else {
            continue;
        };
        // Planner target list uses two maximum moves plus weapon range.
        let radius = 2 * (moves.q8() / 256) + if mode == AttackMode::Melee { 0 } else { range };
        let sites = objective
            .into_iter()
            .flat_map(|p| (0..=3).flat_map(move |r| v.ring(p, r)))
            .filter(|&p| v.assault_site(p).is_some());
        for p in targets
            .enemies
            .iter()
            .filter(|_| !cities_only)
            .map(|e| e.plot)
            .chain(sites)
        {
            if v.distance(u.plot, p) > radius {
                continue;
            }
            let Some(target) = v.visible_target(mode, p) else {
                continue;
            };
            if units_only && !matches!(target, CombatTarget::Unit(_))
                || cities_only && matches!(target, CombatTarget::Unit(_))
                || !eligible(v, u, order, target, p)
            {
                continue;
            }
            let origins = q.attack_positions(u.id, mode, p);
            if origins.is_empty() {
                continue;
            }
            let Some(attack) = v.projected_attack(u.id, mode, p) else {
                continue;
            };
            for pos in origins {
                let origin = pos.plot;
                let Some(shot) = evaluate(v, targets, u, order, attack, origin) else {
                    continue;
                };
                if shot.priority > *tier {
                    continue;
                }
                if pos.next_turn && origin == u.plot
                    || !pos.next_turn && origin != u.plot && u.has_moved
                    || shot.guard && origin != u.plot
                    || pos
                        .occupant
                        .is_some_and(|id| !same_controller(v, ops, u.id, id))
                {
                    continue;
                }
                if matches!(order,Some(DefendHome{home_plot,..}| Relief{home_plot,..}) if v.distance(*home_plot,origin)>4)
                    || matches!(order,Some(Garrison{..}) if origin!=u.plot)
                {
                    continue;
                }
                if !shot.guard {
                    *tier = shot.priority;
                }
                shots.push(Shot {
                    origin,
                    next_turn: pos.next_turn,
                    occupant: pos.occupant,
                    ..shot
                });
            }
        }
    }
}

fn amount(shot: &Shot, selected: &[Shot]) -> i32 {
    selected
        .iter()
        .filter(|s| !s.next_turn && s.attack.target == shot.attack.target)
        .map(|s| s.damage)
        .sum()
}

fn threshold(s: &Shot) -> i32 {
    // 1.1 in Q8 multiplied by maximum HP, less existing wounds.
    i32::from(s.attack.target_hp) + i32::from(s.max_hp) * 25 / 256
}

fn value(s: &Shot, selected: &[Shot]) -> i32 {
    let damage = if s.next_turn { s.damage / 2 } else { s.damage };
    let assigned = amount(s, selected);
    let over = assigned - threshold(s);
    if selected
        .iter()
        .any(|other| other.unit == s.unit && other.attack.target == s.attack.target)
    {
        return damage + if over >= 0 { 100 } else { 0 };
    }
    let gain = if over >= 0 { 100 - over } else { damage };
    if s.barbarian { gain * 4 / 5 } else { gain }
}

// Single pass over positions, with a unit-capacity assignment at each.
// A source already assigned moves only for a strictly positive improvement.
// Its old reservation then leaves both the damage total and the assignment.
fn assign(v: &PlayerView<'_>, mut shots: Vec<Shot>, tier: Priority) -> Vec<Shot> {
    // A designated defender joins a strike only after another eligible
    // field unit has been found for that target.
    let supported = shots
        .iter()
        .filter(|s| !s.guard)
        .map(|s| s.attack.target)
        .collect::<Vec<_>>();
    shots.retain(|s| !s.guard || supported.contains(&s.attack.target));
    let Some(anchor) = shots
        .iter()
        .filter(|s| s.priority == tier)
        .map(|s| s.attack.target_plot)
        .min_by_key(|p| p.index())
    else {
        return vec![];
    };
    shots.retain(|s| s.priority == tier && v.distance(anchor, s.attack.target_plot) < 6);
    shots.sort_by_key(|s| {
        (
            s.attack.target_plot.index(),
            s.unit.index(),
            v.distance(s.start, s.origin),
        )
    });
    assign_positions(
        shots,
        |s| s.unit,
        |s| s.origin,
        |s| s.attack.target_plot,
        value,
    )
}

// Both military attacks and religious occupations allocate one unit per
// staging plot and one plot per unit, in target and source order.
pub(super) fn assign_positions<T: Copy>(
    mut shots: Vec<T>,
    unit: impl Fn(&T) -> UnitId,
    origin: impl Fn(&T) -> PlotId,
    target: impl Fn(&T) -> PlotId,
    value: impl Fn(&T, &[T]) -> i32,
) -> Vec<T> {
    let mut positions = Vec::new();
    for shot in &shots {
        if !positions.contains(&origin(shot)) {
            positions.push(origin(shot))
        }
    }
    shots.sort_by_key(|s| unit(s).index());
    let mut selected: Vec<T> = Vec::new();
    for position in positions {
        let mut best = None;
        let mut gain = 0;
        for choices in shots.chunk_by(|a, b| unit(a) == unit(b)) {
            let Some(option) = choices
                .iter()
                .filter(|s| origin(s) == position)
                .max_by_key(|s| (value(s, &selected), Reverse(target(s).index())))
            else {
                continue;
            };
            let old = selected
                .iter()
                .find(|s| unit(s) == unit(option))
                .map_or(0, |s| value(s, &selected));
            let change = value(option, &selected) - old;
            if change > gain {
                best = Some(*option);
                gain = change;
            }
        }
        if let Some(shot) = best {
            selected.retain(|s| unit(s) != unit(&shot));
            selected.push(shot);
        }
    }
    selected
}

pub(super) fn vacate_first<T>(
    mut selected: Vec<T>,
    unit: impl Fn(&T) -> UnitId,
    occupant: impl Fn(&T) -> Option<UnitId>,
) -> Vec<T> {
    // Vacate occupied positions first, retaining distance/wounds/ID
    // order among ready units. A reciprocal exchange requires one swap.
    let mut ordered = Vec::new();
    while !selected.is_empty() {
        let i = selected
            .iter()
            .position(|s| !selected.iter().any(|a| Some(unit(a)) == occupant(s)))
            .unwrap_or(0);
        ordered.push(selected.remove(i));
    }
    ordered
}

impl Volley {
    pub(super) fn plan(&mut self, v: &PlayerView<'_>, shots: Vec<Shot>, tier: Priority) {
        let mut selected = assign(v, shots, tier);
        selected.sort_by_key(|s| (v.distance(s.start, s.origin), Reverse(s.hp), s.unit.index()));
        let mut selected = vacate_first(selected, |s| s.unit, |s| s.occupant);
        self.moves.extend(
            selected
                .iter()
                .rev()
                .filter(|s| s.start != s.origin)
                .map(Aim::from),
        );
        selected.sort_by_key(|s| match s.attack.mode {
            AttackMode::Bombard => 0,
            AttackMode::Ranged => 1,
            _ => 2,
        });
        self.fire.extend(
            selected
                .iter()
                .rev()
                .filter(|s| !s.next_turn)
                .map(Aim::from),
        );
    }

    pub(super) fn next(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        ops: &[NpcOperation],
        q: &mut SpatialQueries<'_>,
        done: &mut Vec<UnitId>,
    ) -> Option<Command> {
        while let Some(aim) = self.moves.pop() {
            let Some(u) = v.own_unit(aim.unit) else {
                continue;
            };
            if u.plot != aim.start
                || (u.has_moved && !aim.next_turn)
                || !aim.live(v, targets, ops, u)
            {
                continue;
            }
            let Some(pos) = q
                .attack_positions(aim.unit, aim.mode, aim.target)
                .iter()
                .find(|p| p.plot == aim.origin && (aim.next_turn || !p.next_turn))
            else {
                continue;
            };
            let cmd = if let Some(other) = pos.occupant {
                if Some(other) != aim.occupant
                    || !same_controller(v, ops, aim.unit, other)
                    || !v.can_swap_units(aim.unit, other)
                {
                    continue;
                }
                if self
                    .moves
                    .iter()
                    .any(|a| a.unit == other && a.origin == aim.start && a.next_turn)
                {
                    done.push(other);
                }
                Command::Movement(MovementOrder::SwapUnits {
                    first: aim.unit,
                    second: other,
                })
            } else if let Some(path) = q.take_path_to(aim.unit, aim.origin)
                && let Some(cmd) = super::super::movement(v, u, path)
            {
                cmd
            } else {
                continue;
            };
            if aim.next_turn {
                done.push(aim.unit);
            }
            return Some(cmd);
        }
        // ExecuteAttack checks melee reach after all approaches. An
        // adjacent dual-mode unit that can now close waits for the melee
        // pass, even if its original assignment was a ranged attack.
        for aim in &mut self.fire {
            if aim.mode == AttackMode::Ranged
                && let Some(u) = v.own_unit(aim.unit)
                && u.plot == aim.origin
            {
                let def = v.rules().unit(u.kind);
                if def.melee > def.ranged
                    && v.can_attack(u.id, AttackMode::Melee, aim.target)
                    && v.visible_target(AttackMode::Melee, aim.target) == Some(aim.defender)
                {
                    aim.mode = AttackMode::Melee;
                }
            }
        }
        self.fire.sort_by_key(|a| match a.mode {
            AttackMode::Bombard => 2,
            AttackMode::Ranged => 1,
            _ => 0,
        });
        while let Some(aim) = self.fire.pop() {
            let Some(u) = v.own_unit(aim.unit) else {
                continue;
            };
            if u.plot == aim.origin
                && aim.live(v, targets, ops, u)
                && v.can_attack(aim.unit, aim.mode, aim.target)
            {
                done.push(aim.unit);
                return Some(Command::Combat(CombatOrder::Attack {
                    attacker: aim.unit,
                    mode: aim.mode,
                    plot: aim.target,
                }));
            }
        }
        None
    }
}

impl Aim {
    fn live(self, v: &PlayerView<'_>, targets: &Targets, ops: &[NpcOperation], u: &Unit) -> bool {
        let role = TacticalOrder::for_unit(v, ops, self.unit);
        let order = role.as_ref();
        if order.and_then(TacticalOrder::key) != self.mission {
            return false;
        }
        let Some(target) = v.visible_target(self.mode, self.target) else {
            return false;
        };
        if !eligible(v, u, order, target, self.target) || target != self.defender {
            return false;
        }
        if v.rules().unit(u.kind).domain == Domain::Air {
            return true;
        }
        v.projected_attack(self.unit, self.mode, self.target)
            .is_some_and(|a| evaluate(v, targets, u, order, a, self.origin).is_some())
    }
}
