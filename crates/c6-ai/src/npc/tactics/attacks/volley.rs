//! Assign one firing position per attacker and one attacker per position.
//! Use the activation forecasts to bid, then execute the assigned orders
//! with current movement, controller, visibility and combat legality.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Aim {
    formation: pending::Formation,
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

impl Aim {
    fn new(v: &PlayerView<'_>, s: &Shot) -> Self {
        Self {
            formation: pending::Formation::current(v, s.unit).expect("planned own unit"),
            unit: s.unit,
            mission: s.mission,
            start: s.start,
            origin: s.origin,
            target: s.target_plot,
            defender: s.target,
            mode: s.mode,
            next_turn: s.attack_turn > 1,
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
        || v.player().kind != PlayerKind::CityState
            && matches!(friend_order.as_ref(),Some(DefendHome{home_plot,..}) if *home_plot==friend.plot)
        || friend
            .tribe
            .and_then(|id| v.own_tribe(id))
            .is_some_and(|t| t.defender == other)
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
    Defense(&'a [UnitId]),
    Assault(&'a [UnitId]),
    Districts,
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
    let defense = matches!(scope, Scope::Defense(_));
    let units_only = matches!(scope, Scope::Nearby | Scope::Defense(_) | Scope::Assault(_));
    let role = TacticalOrder::for_unit(v, ops, u.id);
    let order = role.as_ref();
    let objective = assault::objective(order, u, v).filter(|_| !units_only);
    let raid = matches!(order, Some(RaidCity { .. }));
    let full_team = raid || matches!(order, Some(CityAssault(_) | FreeCityAssault { .. }));
    let cities_only = matches!(scope, Scope::Districts)
        || !units_only
            && (order.and_then(nearby_group).is_some()
                || order.is_some_and(|o| !battle.engaged(o)));
    if cities_only && objective.is_none() {
        return;
    }
    for &attack in battle.plans.attacks(u.id) {
        let p = attack.target_plot;
        let origin = attack.origin;
        let target = attack.target;
        let unit = matches!(target, CombatTarget::Unit(_));
        if unit && cities_only
            || !unit && (units_only || objective.is_none_or(|site| v.distance(site, p) > 3))
            || attack.priority == Some(Priority::Capture) && !matches!(order, Some(CityAssault(_)))
            || attack.turn > 1 && origin == u.plot
            || attack.turn == 1 && origin != u.plot && u.has_moved
            || !v.rules().unit(u.kind).supports_attack_mode(attack.mode)
        {
            continue;
        }
        if let Scope::Defense(team) | Scope::Assault(team) = &scope
            && !super::defense_nearby(v, team, p)
        {
            continue;
        }
        if attack.tracked_hp.is_some() && !matches!(scope, Scope::Field)
            || attack.tracked_hp.is_none() && v.visible_target(attack.mode, p) != Some(target)
            || !eligible(v, battle, u, order, target, p)
        {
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
        let Some(mut shot) = evaluate(v, targets, u, order, attack, hp, defense) else {
            continue;
        };
        if !full_team && shot.priority > *tier
            || shot.guard && origin != u.plot
            || !defense
                && v.player().kind != PlayerKind::CityState
                && v.rules().unit(u.kind).domain != Domain::Sea
                && matches!(order,Some(DefendHome{home_plot,..}| Relief{home_plot,..}) if v.distance(*home_plot,origin)>4)
            || matches!(order,Some(Garrison{..}) if origin!=u.plot)
        {
            continue;
        }
        let Some(occupant) = occupant(v, targets, u, origin) else {
            continue;
        };
        if occupant.is_some_and(|id| !same_controller(v, ops, u.id, id)) {
            continue;
        }
        shot.occupant = occupant;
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
pub(super) struct Recruitment(Vec<(UnitId, PlotId)>);

impl Recruitment {
    // FindUnitsInStrikingDistance releases the last waiting defender as
    // soon as a field unit qualifies, before combat forecasts are scored.
    // A responder may qualify even if it has no profitable shot itself.
    pub(super) fn release(
        &mut self,
        v: &PlayerView<'_>,
        standing: &crate::npc::homeland::StandingArmy,
        shots: &mut [Shot],
    ) {
        // The first responder releases only the preceding defender.
        // Keep admission per target so the same source can be deferred
        // against one cluster and admitted against another.
        if !shots.iter().any(|s| s.guard) {
            return;
        }
        for (i, shot) in shots.iter().enumerate() {
            let plot = shot.target_plot;
            if shots[..i].iter().any(|s| s.target_plot == plot) {
                continue;
            }
            let mut waiting = None;
            let mut released = false;
            for entry in self.0.iter_mut().filter(|(_, p)| *p == plot) {
                let id = entry.0;
                if shot.priority != Priority::High
                    && v.own_unit(id).is_some_and(|u| {
                        let d = v.rules().unit(u.kind);
                        d.range == 0 && d.bombard == 0 && v.in_defensible_district(id)
                    })
                {
                    entry.0 = UnitId::NONE;
                    continue;
                }
                if released {
                    continue;
                }
                if standing.contains(id) {
                    if let Some(previous) = waiting.replace(entry) {
                        previous.0 = UnitId::NONE;
                    }
                } else {
                    released = true;
                }
            }
            if !released && let Some(last) = waiting {
                last.0 = UnitId::NONE;
            }
        }
        for shot in shots.iter_mut().filter(|s| s.guard) {
            shot.can_anchor = self.0.contains(&(shot.unit, shot.target_plot));
            if shot.can_anchor {
                shot.guard = false;
            }
        }
    }

    pub(super) fn finish_source(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        plans: &Plans,
        u: &Unit,
        shots: &mut [Shot],
        tier: &mut Priority,
    ) {
        if v.player().kind != PlayerKind::CityState
            && shots.first().is_none_or(|first| {
                matches!(
                    first.mission,
                    Some(Mission::Tribe(..) | Mission::FreeCity(..))
                )
            })
        {
            return;
        }
        let def = v.rules().unit(u.kind);
        let ground = def.domain != Domain::Air;
        let start = self.0.len();
        if ground {
            // CanReach requires a stop exactly at weapon range. A closer
            // firing position alone doesn't recruit the source. Bombard
            // units may finish the move with no points remaining.
            for e in &targets.enemies {
                let enemy = v.rules().unit(e.kind);
                if !enemy.on_primary_layer()
                    || !enemy.is_combat() && !support::is_support(v, e.kind)
                {
                    continue;
                }
                if !plans.recruits(v, u, e) {
                    continue;
                }
                self.0.push((u.id, e.plot));
            }
        }
        for s in shots {
            if ground && plans.tracked(u.id, s.target, s.target_plot) {
                s.can_anchor = plans.reaches(u.id, s.target_plot, 2);
                if s.can_anchor {
                    self.0.push((u.id, s.target_plot));
                }
            } else if ground {
                s.can_anchor = self.0[start..].contains(&(s.unit, s.target_plot));
            } else if self.0.last() != Some(&(s.unit, s.target_plot)) {
                self.0.push((s.unit, s.target_plot));
            }
            if !s.guard && s.can_anchor {
                *tier = (*tier).min(s.priority);
            }
        }
    }
}

pub(super) fn anchor(shots: &[Shot], tier: Priority) -> Option<PlotId> {
    shots
        .iter()
        .filter(|s| s.priority == tier && !s.guard && s.can_anchor)
        .map(|s| s.target_plot)
        .min_by_key(|p| p.index())
}

fn assign(
    v: &PlayerView<'_>,
    recruits: Option<&Recruitment>,
    mut shots: Vec<Shot>,
    tier: Priority,
) -> Vec<Shot> {
    let Some(anchor) = anchor(&shots, tier) else {
        return vec![];
    };
    shots.retain(|s| s.priority == tier && v.distance(anchor, s.target_plot) < 6);
    if let Some(r) = recruits
        && matches!(tier, Priority::High | Priority::Medium | Priority::Low)
    {
        // All options from a source share its eligibility against the
        // first plot, even the shots against secondary targets.
        for source in shots.chunk_by_mut(|a, b| a.unit == b.unit) {
            let admitted = source.iter().find(|s| s.target_plot == anchor).map_or_else(
                || {
                    matches!(
                        source[0].mission,
                        Some(Mission::Tribe(..) | Mission::FreeCity(..))
                    ) || r.0.contains(&(source[0].unit, anchor))
                },
                |s| s.can_anchor,
            );
            for s in source {
                s.can_anchor = admitted;
            }
        }
        shots.retain(|s| s.can_anchor);
        // Hold the last waiting defender until a field responder joins.
        if v.player().kind != PlayerKind::CityState
            && let Some(last) = shots.iter().take_while(|s| s.guard).last().map(|s| s.unit)
        {
            let mut released = false;
            shots.retain(|s| {
                released |= s.unit == last;
                released
            });
        }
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
    shots.sort_by_key(|s| target(s).index());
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
    ) {
        let selected = assign(v, recruits, shots, tier);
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
        self.moves.extend(
            selected
                .iter()
                .rev()
                .filter(|s| s.start != s.origin)
                .map(|s| Aim::new(v, s)),
        );
        selected.sort_by_key(|s| match s.mode {
            AttackMode::Bombard => 0,
            AttackMode::Ranged => 1,
            _ => 2,
        });
        self.fire.extend(
            selected
                .iter()
                .rev()
                .filter(|s| s.attack_turn == 1)
                .map(|s| Aim::new(v, s)),
        );
    }

    pub(super) fn next(
        &mut self,
        v: &PlayerView<'_>,
        battle: &team::BattleLines,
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
                || !aim.live(v, battle, targets, ops, u)
            {
                continue;
            }
            let entry = aim.support_entry(targets);
            let Some(occupant) = occupant(v, targets, u, aim.origin) else {
                continue;
            };
            let cmd = if let Some(other) = occupant {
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
                    unit: aim.unit,
                    to: aim.origin,
                })
            } else if let Some(path) = q.ordered(aim.unit, aim.origin, MovePolicy::MOVE)
                && let Some(cmd) = super::super::movement(v, u, path)
            {
                cmd
            } else {
                continue;
            };
            if aim.next_turn || entry && aim.origin == aim.target {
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
                    && battle.plans.reaches(u.id, aim.target, 1)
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
            // ExecuteAttack finishes assigned sources even when another
            // attack already removed their target. A new operation node
            // can recruit only the unassigned remainder.
            if TacticalOrder::for_unit(v, ops, u.id).and_then(|o| o.key()) != aim.mission
                || pending::Formation::current(v, u.id) != Some(aim.formation)
            {
                continue;
            }
            if !done.contains(&aim.unit) {
                done.push(aim.unit);
            }
            if u.plot != aim.origin || !aim.live(v, battle, targets, ops, u) {
                continue;
            }
            if aim.support_entry(targets) || aim.raid_entry(v, targets) {
                if v.can_step(aim.unit, aim.target) {
                    return Some(Command::Movement(MovementOrder::MoveUnit {
                        unit: aim.unit,
                        to: aim.target,
                    }));
                }
                continue;
            }
            if v.can_attack(aim.unit, aim.mode, aim.target) {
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
    fn raid_entry(self, v: &PlayerView<'_>, targets: &Targets) -> bool {
        (matches!(
            self.mission,
            Some(Mission::Tribe(..) | Mission::FreeCity(..))
        ) || matches!(self.mission, Some(Mission::Relief(..)))
            && v.player().kind == PlayerKind::CityState)
            && targets.enemies.iter().any(|e| {
                self.defender == CombatTarget::Unit(e.id)
                    && self.target == e.plot
                    && !v.rules().unit(e.kind).is_combat()
            })
    }
    fn support_entry(self, targets: &Targets) -> bool {
        matches!(
            self.mission,
            None | Some(Mission::Patrol(..) | Mission::Relief(..) | Mission::Garrison(..))
        ) && targets
            .support
            .iter()
            .any(|e| self.defender == CombatTarget::Unit(e.id) && self.target == e.plot)
    }
    fn live(
        self,
        v: &PlayerView<'_>,
        battle: &team::BattleLines,
        targets: &Targets,
        ops: &[NpcOperation],
        u: &Unit,
    ) -> bool {
        let role = TacticalOrder::for_unit(v, ops, self.unit);
        let order = role.as_ref();
        if order.and_then(TacticalOrder::key) != self.mission
            || pending::Formation::current(v, self.unit) != Some(self.formation)
        {
            return false;
        }
        if self.raid_entry(v, targets) {
            return targets.enemies.iter().any(|e| {
                self.defender == CombatTarget::Unit(e.id)
                    && raiders::entry(v, battle, targets, u, order, e)
            });
        }
        if self.support_entry(targets) {
            return support::allowed(v, u, order, self.target)
                && v.visible_target(AttackMode::Melee, self.target) == Some(self.defender);
        }
        // MoveTo on a tracked unit can reveal the defending city.
        // Only the approach uses memory. The actual strike is checked live.
        if battle.plans.tracked(self.unit, self.defender, self.target) {
            return !v.is_visible(self.target) && u.plot != self.origin
                || v.visible_target(self.mode, self.target)
                    .is_some_and(|t| t == self.defender || matches!(t, CombatTarget::City(_)));
        }
        let Some(target) = v.visible_target(self.mode, self.target) else {
            return false;
        };
        if target != self.defender
            || v.visible_field_target(self.target)
                .is_some_and(|current| current != target)
        {
            return false;
        }
        true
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
