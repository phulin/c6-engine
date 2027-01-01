//! Assign one firing position per attacker and one attacker per position.
//! Use the activation forecasts to bid, then execute the assigned orders
//! against the current occupants of the assigned plots.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Aim {
    unit: UnitId,
    origin: PlotId,
    target: PlotId,
    mode: AttackMode,
    next_turn: bool,
    entry: Option<UnitId>,
}

impl From<&Shot> for Aim {
    fn from(s: &Shot) -> Self {
        Self {
            unit: s.unit,
            origin: s.origin,
            target: s.target_plot,
            mode: s.mode,
            next_turn: s.attack_turn > 1,
            entry: match s.target {
                CombatTarget::Unit(id) if s.enter => Some(id),
                _ => None,
            },
        }
    }
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct Volley {
    pub(super) siege: assault::Deployment,
    pub(super) occupations: Vec<occupation::Order>,
    moves: Vec<Aim>,
    fire: Vec<Aim>,
    advance: Vec<Aim>,
    finish: Option<UnitId>,
    occupy: Option<UnitId>,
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
    if matches!(
        friend_order.as_ref(),
        Some(
            EscortCaptive { .. }
                | Scout {
                    report: Some(_),
                    ..
                }
                | Garrison { .. }
        )
    ) || matches!(friend_order, Some(Scout { .. })) && !refuge::tactical(v, friend)
    {
        return false;
    }
    let controller = |id| {
        TacticalOrder::for_unit(v, ops, id)
            .filter(|o| {
                matches!(
                    o,
                    RaidCity { .. }
                        | FreeCityAssault { .. }
                        | CityAssault(_)
                        | Relief { .. }
                        | Garrison { .. }
                )
            })
            .and_then(|o| o.key())
    };
    controller(unit) == controller(other)
}

pub(super) enum Scope<'a> {
    Field,
    Nearby,
    March(crate::npc::staging::Hex),
    Defense(&'a [UnitId]),
    Assault(&'a [UnitId]),
    Districts,
    DefendCity(PlotId),
    Patrol(CombatTarget, &'a [UnitId]),
    Camp(&'a [UnitId]),
}

pub(super) fn collect(
    v: &PlayerView<'_>,
    battle: &team::BattleLines,
    targets: &Targets,
    u: &Unit,
    ops: &[NpcOperation],
    shots: &mut Vec<Shot>,
    tier: &mut Priority,
    scope: Scope<'_>,
) {
    let defense = matches!(
        scope,
        Scope::Defense(_) | Scope::Patrol(..) | Scope::DefendCity(_)
    );
    let units_only = matches!(
        scope,
        Scope::Camp(_) | Scope::Nearby | Scope::March(_) | Scope::Defense(_) | Scope::Assault(_)
    );
    let role = TacticalOrder::for_unit(v, ops, u.id);
    let order = role.as_ref();
    let objective = assault::objective(order, u, v).filter(|_| !units_only);
    let raid = matches!(order, Some(RaidCity { .. }));
    let camp = matches!(scope, Scope::Camp(_));
    let full_team = camp || raid || matches!(order, Some(CityAssault(_) | FreeCityAssault { .. }));
    let patrol = matches!(scope, Scope::Patrol(..) | Scope::DefendCity(_));
    let cities_only = !patrol
        && (matches!(scope, Scope::Districts)
            || !units_only
                && (order.and_then(nearby_group).is_some()
                    || order.is_some_and(|o| !battle.engaged(o))));
    if cities_only && objective.is_none() {
        return;
    }
    for &attack in battle.plans.attacks(u.id) {
        let p = attack.target_plot;
        let origin = attack.origin;
        let target = attack.target;
        let unit = matches!(target, CombatTarget::Unit(_));
        if matches!(scope,Scope::DefendCity(home) if unit || v.distance(home,p)>3)
            || matches!(scope, Scope::Patrol(t,_) if t!=target)
            || unit && cities_only
            || !patrol
                && !unit
                && (units_only || objective.is_none_or(|site| v.distance(site, p) > 3))
            || !camp
                && attack.priority == Some(Priority::Capture)
                && !matches!(order, Some(CityAssault(_)))
            || attack.turn == 1 && origin != u.plot && u.has_moved
            || !v.rules().unit(u.kind).supports_attack_mode(attack.mode)
        {
            continue;
        }
        if let Scope::Camp(team) | Scope::Defense(team) | Scope::Assault(team) = &scope
            && !super::defense_nearby(v, team, p)
        {
            continue;
        }
        if attack.tracked_hp.is_none()
            && v.visible_target(attack.mode, p) != Some(target)
            && !targets
                .support
                .iter()
                .any(|e| e.plot == p && target == CombatTarget::Unit(e.id))
        {
            continue;
        }
        if let Scope::March(center) = scope {
            let Some(CityAssault(f)) = order else {
                continue;
            };
            if !battle.collected(v, target, p)
                || !team::ahead(v.map_width(), center, f.proposal.plot, p)
            {
                continue;
            }
        } else if !patrol && !eligible(v, battle, u, order, target, p) {
            continue;
        }
        let hp = if let Some(hp) = attack.tracked_hp {
            hp
        } else if let CombatTarget::Unit(id) = target {
            let Some(t) = v.visible_threat(id) else {
                continue;
            };
            if t.unit.plot != p
                || v.rules().unit(t.unit.kind).is_combat()
                    && v.visible_field_target(p) != Some(target)
            {
                continue;
            }
            t.unit.hp
        } else {
            let Some(hp) = v.assault_health(p, target) else {
                continue;
            };
            hp
        };
        let Some(shot) = evaluate(v, targets, u, order, attack, hp, defense, camp) else {
            continue;
        };
        if !full_team && shot.priority > *tier
            || shot.guard && origin != u.plot
            || !defense
                && v.player().kind != PlayerKind::CityState
                && v.rules().unit(u.kind).domain != Domain::Sea
                && matches!(order,Some(Relief{home_plot,..}) if v.distance(*home_plot,origin)>4)
            || matches!(order,Some(Garrison{..}) if origin!=u.plot)
        {
            continue;
        }
        let Some(occupant) = occupant(v, targets, u, origin) else {
            continue;
        };
        if occupant.is_some_and(|id| match scope {
            Scope::Patrol(_, members) | Scope::Camp(members) => !members.contains(&id),
            _ => !same_controller(v, ops, u.id, id),
        }) {
            continue;
        }
        shots.push(shot);
    }
}

// Controller ownership and movement points are tested at assignment,
// after any earlier moves, removals or recruitments on the same plot.
pub(super) fn occupant(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    plot: PlotId,
) -> Option<Option<UnitId>> {
    let class = v.rules().unit(u.kind).formation;
    if targets.foreign_primary.contains(&plot)
        && v.iter_visible_foreign_units()
            .any(|m| m.plot == plot && v.rules().unit(m.kind).formation == class)
    {
        return None;
    }
    if let Some((id, other)) = v
        .owned_units()
        .find(|(id, m)| *id != u.id && m.plot == plot && v.rules().unit(m.kind).formation == class)
    {
        return (!other.movement.is_zero()).then_some(Some(id));
    }
    Some(None)
}

fn amount(shot: &Shot, selected: &[Shot]) -> i32 {
    selected
        .iter()
        .filter(|s| s.attack_turn == 1 && s.target == shot.target)
        .map(|s| s.damage)
        .sum()
}

fn threshold(s: &Shot) -> i32 {
    // 1.1 in Q8 multiplied by maximum HP, less existing wounds.
    i32::from(s.target_hp) + i32::from(s.max_hp) * 25 / 256
}

fn value(s: &Shot, selected: &[Shot]) -> i32 {
    let damage = s.damage / s.attack_turn as i32;
    let assigned = amount(s, selected);
    let over = assigned - threshold(s);
    if selected
        .iter()
        .any(|other| other.unit == s.unit && other.target == s.target)
    {
        return damage + if over >= 0 { 100 } else { 0 };
    }
    let gain = if over >= 0 { 100 - over } else { damage };
    if s.barbarian { gain * 4 / 5 } else { gain }
}

// FindUnitsInStrikingDistance recruits against one plot before the
// assignment considers other targets in its cluster. Keep eligibility
// separate from profitable shots: neither implies the other.
#[derive(Default)]
pub(super) struct Recruitment {
    pub(super) admitted: Vec<(UnitId, PlotId)>,
    waiting: Vec<(UnitId, PlotId)>,
}

impl Recruitment {
    pub(super) fn admits(&self, plot: PlotId) -> bool {
        self.admitted.iter().any(|&(_, p)| p == plot)
    }

    // FindUnitsInStrikingDistance defers leading defenders even when they
    // have a profitable shot. The first field responder releases only the
    // last one. Admission is per plot and independent of combat odds.
    pub(super) fn recruit(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        plans: &Plans,
        u: &Unit,
        guard: bool,
    ) {
        let d = v.rules().unit(u.kind);
        if d.domain == Domain::Air {
            return;
        }
        let garrison = d.range == 0 && d.bombard == 0 && v.in_defensible_district(u.id);
        for e in &targets.enemies {
            let enemy = v.rules().unit(e.kind);
            if !enemy.on_primary_layer()
                || !enemy.is_combat() && !support::is_support(v, e.kind)
                || garrison && plans.tier(e) != Some(Priority::High)
                || !plans.recruits(v, u, e)
            {
                continue;
            }
            if let Some(i) = self.waiting.iter().position(|&(_, p)| p == e.plot) {
                if guard {
                    self.waiting[i].0 = u.id;
                    continue;
                }
                self.admitted.push(self.waiting.swap_remove(i));
            } else if guard && !self.admits(e.plot) {
                self.waiting.push((u.id, e.plot));
                continue;
            }
            self.admitted.push((u.id, e.plot));
        }
    }
}

fn assign(
    v: &PlayerView<'_>,
    recruits: Option<&Recruitment>,
    mut shots: Vec<Shot>,
    tier: Priority,
    anchor: Option<PlotId>,
) -> Vec<Shot> {
    let Some(anchor) = anchor else {
        return vec![];
    };
    shots.retain(|s| s.priority == tier && v.distance(anchor, s.target_plot) < 6);
    if let Some(r) = recruits
        && matches!(tier, Priority::High | Priority::Medium | Priority::Low)
    {
        shots.retain(|s| r.admitted.contains(&(s.unit, anchor)));
    }
    assign_positions(shots, |s| s.unit, |s| s.origin, |s| s.target_plot, value)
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
    // The first maximum is the first member of the submitted team,
    // which can differ from unit ID order after recruitment.
    let mut roster = Vec::new();
    for shot in &shots {
        if !roster.contains(&unit(shot)) {
            roster.push(unit(shot));
        }
    }
    // Target collection is already ordered, with remembered units last.
    let mut positions = Vec::new();
    for shot in &shots {
        if !positions.contains(&origin(shot)) {
            positions.push(origin(shot))
        }
    }
    shots.sort_by_key(|s| roster.iter().position(|id| *id == unit(s)).unwrap());
    let mut selected: Vec<T> = Vec::new();
    for position in positions {
        let mut best = None;
        let mut gain = 0;
        for choices in shots.chunk_by(|a, b| unit(a) == unit(b)) {
            let previous = selected.iter().find(|s| unit(s) == unit(&choices[0]));
            let mut option = None;
            let mut bid = 0;
            for candidate in choices.iter().filter(|s| origin(s) == position) {
                let score = value(candidate, &selected);
                // XP2 returns immediately on the already allocated goal.
                // A later position cannot win on another target in that case.
                if previous.is_some_and(|old| target(old) == target(candidate)) {
                    option.get_or_insert(candidate);
                    bid = score;
                    break;
                }
                if score > bid {
                    option = Some(candidate);
                    bid = score;
                }
            }
            let Some(option) = option else { continue };
            let old = previous.map_or(0, |s| value(s, &selected));
            let change = bid - old;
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
    selected.sort_by_key(|s| roster.iter().position(|id| *id == unit(s)).unwrap());
    selected
}

// XP2 compares each pair directly. Vacating a plot takes precedence
// over the ordinary distance, damage and unit ID tie breaks. A reciprocal
// swap keeps recruitment order. This relation can cycle, so use stable
// insertion here instead of passing it to a total-order sort.
pub(super) fn order_moves<T>(
    v: &PlayerView<'_>,
    orders: &mut [T],
    facts: impl Fn(&T) -> (PlotId, PlotId, i16, UnitId),
) {
    for i in 1..orders.len() {
        let (from, to, hp, unit) = facts(&orders[i]);
        let mut j = i;
        while j > 0 {
            let (other_from, other_to, other_hp, other) = facts(&orders[j - 1]);
            if to == other_from
                || from != other_to
                    && (v.distance(from, to), Reverse(hp), unit.index())
                        >= (
                            v.distance(other_from, other_to),
                            Reverse(other_hp),
                            other.index(),
                        )
            {
                break;
            }
            j -= 1;
        }
        orders[j..=i].rotate_right(1);
    }
}

impl Volley {
    pub(super) fn plan(
        &mut self,
        v: &PlayerView<'_>,
        recruits: Option<&Recruitment>,
        shots: Vec<Shot>,
        tier: Priority,
        anchor: Option<PlotId>,
    ) {
        let selected = assign(v, recruits, shots, tier, anchor);
        self.enqueue(v, selected);
    }

    // Each operation passes one team's full target list to PlanCombatMoves.
    // The field's priority pass and six-hex cluster do not apply here.
    pub(super) fn plan_raid(&mut self, v: &PlayerView<'_>, shots: Vec<Shot>) {
        let selected = assign_positions(shots, |s| s.unit, |s| s.origin, |s| s.target_plot, value);
        self.enqueue(v, selected);
    }

    fn enqueue(&mut self, v: &PlayerView<'_>, mut selected: Vec<Shot>) {
        order_moves(v, &mut selected, |s| (s.start, s.origin, s.hp, s.unit));
        for shot in selected.iter().rev() {
            let aim = Aim::from(shot);
            self.moves.push(aim);
            self.advance.push(aim);
            if !aim.next_turn && aim.mode != AttackMode::Melee && aim.entry.is_none() {
                self.fire.push(aim);
            }
        }
    }

    pub(super) fn next(
        &mut self,
        v: &PlayerView<'_>,
        battle: &team::BattleLines,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        done: &mut Vec<UnitId>,
    ) -> Option<Command> {
        if let Some(target) = self.occupy.take()
            && let Some(unit) = self.finish
            && let Some(cmd) = occupation::act(v, targets, unit, target)
        {
            return Some(cmd);
        }
        if let Some(unit) = self.finish.take()
            && v.can_finish_moves(unit)
        {
            return Some(Command::Movement(MovementOrder::FinishMoves { unit }));
        }
        while let Some(aim) = self.moves.pop() {
            let Some(u) = v.own_unit(aim.unit) else {
                continue;
            };
            if aim.next_turn && !done.contains(&aim.unit) {
                done.push(aim.unit);
            }
            if u.plot == aim.origin || u.movement.is_zero() {
                continue;
            }
            // An earlier exchange can have moved this source or changed
            // the occupant. ExecuteAttack tries the live swap first.
            let cmd = if v.swap_partner_at(aim.unit, aim.origin).is_some() {
                Command::Movement(MovementOrder::SwapUnits {
                    avoid_danger: false,
                    unit: aim.unit,
                    to: aim.origin,
                })
            } else if occupant(v, targets, u, aim.origin) == Some(None)
                && let Some(path) = q.ordered(aim.unit, aim.origin, MovePolicy::MOVE)
                && let Some(cmd) = super::super::movement(v, u, path)
            {
                cmd
            } else {
                continue;
            };
            return Some(cmd);
        }
        // ExecuteAttack checks melee reach after all approaches. An
        // adjacent dual-mode unit that can now close waits for the melee
        // pass, even if its original assignment was a ranged attack.
        for aim in &mut self.fire {
            if aim.mode == AttackMode::Ranged
                && let Some(u) = v.own_unit(aim.unit)
            {
                let def = v.rules().unit(u.kind);
                if def.melee > def.ranged && battle.plans.reaches(u.id, aim.target, 1) {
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
            if aim.mode == AttackMode::Melee || u.movement.is_zero() {
                continue;
            }
            if !done.contains(&aim.unit) {
                done.push(aim.unit);
            }
            if v.can_attack(aim.unit, aim.mode, aim.target) {
                self.finish = Some(aim.unit);
                return Some(Command::Combat(CombatOrder::Attack {
                    attacker: aim.unit,
                    mode: aim.mode,
                    plot: aim.target,
                }));
            }
            if v.can_finish_moves(aim.unit) {
                return Some(Command::Movement(MovementOrder::FinishMoves {
                    unit: aim.unit,
                }));
            }
        }
        // ExecuteAttack's last pass submits MoveTo (0x10) even for a
        // spent ranged source. Movement owns acceptance of held orders.
        while let Some(aim) = self.advance.pop() {
            let unit = aim.unit;
            if !done.contains(&unit) {
                done.push(unit);
            }
            if !aim.next_turn
                && let Some(target) = aim.entry
                && let Some(cmd) = occupation::act(v, targets, unit, target)
            {
                self.finish = Some(unit);
                return Some(cmd);
            }
            if !aim.next_turn && v.can_queue_move_to(unit, aim.target) {
                self.occupy = aim.entry;
                self.finish = Some(unit);
                return Some(Command::Movement(MovementOrder::AttackMove {
                    unit,
                    destination: aim.target,
                }));
            }
            if v.can_finish_moves(unit) {
                return Some(Command::Movement(MovementOrder::FinishMoves { unit }));
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equal_bids_follow_team_order_and_a_better_offer_releases_the_original_position() {
        let a = UnitId::new(8);
        let b = UnitId::new(2);
        let bid = |unit, from, to, value| (unit, PlotId::new(from), PlotId::new(to), value);
        let choose = |offers| {
            assign_positions(
                offers,
                |s: &(UnitId, PlotId, PlotId, i32)| s.0,
                |s| s.1,
                |s| s.2,
                |s, _| s.3,
            )
        };
        let first = bid(a, 5, 8, 20);
        let second = bid(b, 5, 8, 20);
        assert_eq!(choose(vec![first, second]), [first]);
        let better = bid(a, 6, 9, 30);
        // XP2 makes one pass. The other member does not get a second
        // bid on plot 5 when the winner changes positions.
        assert_eq!(choose(vec![first, second, better]), [better]);
        let same = bid(a, 6, 8, 20);
        assert_eq!(choose(vec![first, same, better]), [first]);
    }
}
