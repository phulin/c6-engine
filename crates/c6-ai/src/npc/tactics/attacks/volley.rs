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
            target: s.target_plot,
            defender: s.target,
            mode: s.mode,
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
    if matches!(
        friend_order.as_ref(),
        Some(EscortCaptive { .. } | Scout { .. } | Garrison { .. })
    ) || v.player().kind != PlayerKind::CityState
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
    Field(&'a mut Recruitment),
    Nearby,
    Defense(&'a [UnitId]),
    Assault(&'a [UnitId]),
    Districts,
}

pub(super) fn collect(
    v: &PlayerView<'_>,
    battle: &team::BattleLines,
    targets: &Targets,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    ops: &[NpcOperation],
    shots: &mut Vec<Shot>,
    tier: &mut Priority,
    mut scope: Scope<'_>,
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
    if (cities_only || targets.enemies.is_empty()) && objective.is_none() {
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
        // A stack has only one defender. Skip duplicate projections and
        // reserve ordinary civilian/support entries for their movement pass.
        let expedition = matches!(
            order,
            Some(RaidCity { .. } | FreeCityAssault { .. } | CityAssault(_))
        );
        let units = targets
            .enemies
            .iter()
            .filter(|_| !cities_only)
            .filter(|e| {
                let d = v.rules().unit(e.kind);
                d.on_primary_layer()
                    && v.distance(u.plot, e.plot) <= radius
                    && if d.is_combat() {
                        v.visible_field_target(e.plot) == Some(CombatTarget::Unit(e.id))
                    } else {
                        expedition
                            && !raid
                            && mode == AttackMode::Melee
                            && targets.single_primary_target(v, e)
                    }
            })
            .map(|e| (e.plot, Some(CombatTarget::Unit(e.id))));
        for (p, expect) in units.chain(sites.map(|p| (p, None))) {
            if let Scope::Defense(team) | Scope::Assault(team) = &scope
                && !super::defense_nearby(v, team, p)
            {
                continue;
            }
            if v.distance(u.plot, p) > radius {
                continue;
            }
            let Some(target) = v.visible_target(mode, p) else {
                continue;
            };
            if expect.is_some_and(|e| e != target)
                || units_only && !matches!(target, CombatTarget::Unit(_))
                || cities_only && matches!(target, CombatTarget::Unit(_))
                || !eligible(v, battle, u, order, target, p)
            {
                continue;
            }
            let origins = q.attack_positions(u.id, mode, p);
            if origins.is_empty() {
                continue;
            }
            if !expedition
                && def.range == 0
                && let Scope::Field(r) = &mut scope
            {
                // Even poor odds can recruit a melee responder against a
                // nearby second target. Preserve that fact before scoring.
                r.0.push((u.id, p));
            }
            let Some(attack) = v.projected_attack(u.id, mode, p) else {
                continue;
            };
            for pos in origins {
                let origin = pos.plot;
                let Some(shot) = evaluate(v, targets, u, order, attack, origin, defense) else {
                    continue;
                };
                if !full_team && shot.priority > *tier {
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
                if !defense
                    && v.player().kind != PlayerKind::CityState
                    && matches!(order,Some(DefendHome{home_plot,..}| Relief{home_plot,..}) if v.distance(*home_plot,origin)>4)
                    || matches!(order,Some(Garrison{..}) if origin!=u.plot)
                {
                    continue;
                }
                if !shot.guard && expedition && !full_team {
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
        .filter(|s| !s.next_turn && s.target == shot.target)
        .map(|s| s.damage)
        .sum()
}

fn threshold(s: &Shot) -> i32 {
    // 1.1 in Q8 multiplied by maximum HP, less existing wounds.
    i32::from(s.target_hp) + i32::from(s.max_hp) * 25 / 256
}

fn value(s: &Shot, selected: &[Shot]) -> i32 {
    let damage = if s.next_turn { s.damage / 2 } else { s.damage };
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
        q: &mut SpatialQueries<'_>,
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
        let range = occupation::weapon_range(v, u);
        let ranged = range > 0 && def.domain != Domain::Air;
        let start = self.0.len();
        if ranged {
            // CanReach requires a stop exactly at weapon range. A closer
            // firing position alone doesn't recruit the source. Bombard
            // units may finish the move with no points remaining.
            let mut indexed = false;
            let mut bound = None;
            for e in &targets.enemies {
                let enemy = v.rules().unit(e.kind);
                if !enemy.on_primary_layer()
                    || !enemy.is_combat() && !support::is_support(v, e.kind)
                {
                    continue;
                }
                let gap = v.distance(u.plot, e.plot).abs_diff(range);
                if gap > 0 {
                    if gap > *bound.get_or_insert_with(|| q.step_bound(u.id, 2)) {
                        continue;
                    }
                    if !indexed {
                        // The preceding position queries left this source's
                        // two-turn labels in place. Reopen the arrival index.
                        q.reach(u.id, 2);
                        indexed = true;
                    }
                    if !support::reachable(v, q, e.plot, range, def.ranged != 0) {
                        continue;
                    }
                }
                self.0.push((u.id, e.plot));
            }
        }
        for s in shots {
            if ranged {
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
    shots.sort_by_key(|s| {
        (
            s.target_plot.index(),
            s.unit.index(),
            v.distance(s.start, s.origin),
        )
    });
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
    pub(super) fn plan_raid(&mut self, v: &PlayerView<'_>, mut shots: Vec<Shot>) {
        shots.sort_by_key(|s| (s.target_plot, s.unit, v.distance(s.start, s.origin)));
        let selected = assign_positions(shots, |s| s.unit, |s| s.origin, |s| s.target_plot, value);
        self.enqueue(v, selected);
    }

    fn enqueue(&mut self, v: &PlayerView<'_>, mut selected: Vec<Shot>) {
        selected.sort_by_key(|s| (v.distance(s.start, s.origin), Reverse(s.hp), s.unit.index()));
        let mut selected = vacate_first(selected, |s| s.unit, |s| s.occupant);
        self.moves.extend(
            selected
                .iter()
                .rev()
                .filter(|s| s.start != s.origin)
                .map(Aim::from),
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
                .filter(|s| !s.next_turn)
                .map(Aim::from),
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
            if aim.raid_entry(v, targets) {
                let Some(path) = q.route(aim.unit, aim.target) else {
                    continue;
                };
                let Some((end, approach)) = path.split_last() else {
                    continue;
                };
                if approach.last().is_none_or(|a| a.plot != aim.origin)
                    || (!aim.next_turn && end.turn > 0)
                {
                    continue;
                }
                if let Some(cmd) = super::super::movement(v, u, approach) {
                    if aim.next_turn {
                        done.push(aim.unit)
                    }
                    return Some(cmd);
                }
                continue;
            }
            let entry = aim.support_entry(targets);
            let positions = if entry {
                q.occupation_positions(aim.unit, aim.target)
            } else {
                q.attack_positions(aim.unit, aim.mode, aim.target)
            };
            let Some(pos) = positions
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
            if matches!(
                aim.mission,
                Some(Mission::FreeCity(..) | Mission::Assault(..) | Mission::Relief(..))
            ) && TacticalOrder::for_unit(v, ops, u.id).and_then(|o| o.key()) == aim.mission
                && !done.contains(&aim.unit)
            {
                done.push(aim.unit);
            }
            if u.plot != aim.origin || !aim.live(v, battle, targets, ops, u) {
                continue;
            }
            if aim.support_entry(targets) || aim.raid_entry(v, targets) {
                if v.can_step(aim.unit, aim.target) {
                    if !done.contains(&aim.unit) {
                        done.push(aim.unit);
                    }
                    return Some(Command::Movement(MovementOrder::MoveUnit {
                        unit: aim.unit,
                        to: aim.target,
                    }));
                }
                continue;
            }
            if v.can_attack(aim.unit, aim.mode, aim.target) {
                if !done.contains(&aim.unit) {
                    done.push(aim.unit);
                }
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
        if order.and_then(TacticalOrder::key) != self.mission {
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
        let Some(target) = v.visible_target(self.mode, self.target) else {
            return false;
        };
        if !eligible(v, battle, u, order, target, self.target)
            || target != self.defender
            || v.visible_field_target(self.target)
                .is_some_and(|current| current != target)
        {
            return false;
        }
        if v.rules().unit(u.kind).domain == Domain::Air {
            return true;
        }
        v.projected_attack(self.unit, self.mode, self.target)
            .is_some_and(|a| {
                evaluate(
                    v,
                    targets,
                    u,
                    order,
                    a,
                    self.origin,
                    v.player().kind == PlayerKind::CityState
                        && NpcOperation::defender(ops, self.unit),
                )
                .is_some()
            })
    }
}
