//! City Defense runs at priority four. The protection node tests the
//! continuing force before recruitment, then executes on the reinforced
//! teams. Within each team forced retreats precede individual recovery.
use super::*;
use crate::npc::{NpcOperation, homeland};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Pass {
    previous: Option<Vec<NpcOperation>>,
    work: Vec<Task>,
    teams: Vec<Vec<UnitId>>,
    pub(super) movement: progress::MovementBatch,
    pub(in crate::npc) garrison: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Task {
    home: PlotId,
    unit: UnitId,
    action: Action,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Action {
    Retreat,
    Recover,
    Plunder,
    Shelter,
    Rest,
}

impl Pass {
    pub(in crate::npc) fn remember(&mut self, ops: &[NpcOperation]) {
        self.previous = Some(
            ops.iter()
                .filter(|op| match op {
                    NpcOperation::Relief { .. } => true,
                    NpcOperation::Garrison { unit, .. } => NpcOperation::defender(ops, *unit),
                    _ => false,
                })
                .cloned()
                .collect(),
        );
    }
}

fn on_team(ops: &[NpcOperation], home: PlotId, id: UnitId) -> bool {
    ops.iter().any(|op| match op {
        NpcOperation::Garrison { home_plot, unit } => *home_plot == home && *unit == id,
        NpcOperation::Relief {
            home_plot, units, ..
        } => *home_plot == home && units.contains(&id),
        _ => false,
    })
}

fn wounded(u: &Unit) -> bool {
    (Unit::MAX_HP - u.hp) * 100 >= Unit::MAX_HP * 33
}

fn unescorted_land(v: &PlayerView<'_>, u: &Unit) -> bool {
    v.rules().unit(u.kind).domain == Domain::Land
        && !v.formation_members(u.id).into_iter().flatten().any(|id| {
            v.own_unit(id).is_some_and(|a| {
                v.rules().unit(a.kind).formation == c6_rules::FormationClass::Naval
            })
        })
}

impl MinorSeat {
    fn prepare_defense(
        &mut self,
        v: &PlayerView<'_>,
        previous: &[NpcOperation],
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) {
        for op in &self.operations {
            let &NpcOperation::Relief {
                home_plot: home, ..
            } = op
            else {
                continue;
            };
            let roster = v
                .owned_units()
                .filter(|(id, _)| on_team(&self.operations, home, *id))
                .collect::<Vec<_>>();
            let members = roster.iter().copied();
            targets.observe(v);
            for domain in [Domain::Land, Domain::Sea] {
                let mut contact = false;
                let mut team = Vec::new();
                for (id, u) in members
                    .clone()
                    .filter(|(_, u)| v.rules().unit(u.kind).domain == domain)
                {
                    contact |= !on_team(previous, home, id) || team::in_area(v, targets, u);
                    team.push(id);
                }
                if contact {
                    self.activation.defense.teams.push(team);
                }
            }
            if !members.clone().any(|(id, _)| on_team(previous, home, id)) {
                continue;
            }
            let mut lethal = Vec::new();
            let mut active = false;
            for (id, u) in members.clone() {
                let threatened =
                    team::in_area(v, targets, u) && protection::endangered(v, targets, u, q);
                if threatened {
                    lethal.push(id);
                }
                if on_team(previous, home, id)
                    && (threatened
                        || wounded(u)
                        || unescorted_land(v, u) && targets.influence.get(q)[u.plot.index()] > 0)
                {
                    active = true;
                }
            }
            if !active {
                continue;
            }
            for domain in [Domain::Land, Domain::Sea] {
                for action in [Action::Retreat, Action::Recover] {
                    for (unit, u) in members.clone() {
                        if v.rules().unit(u.kind).domain == domain
                            && (action == Action::Recover || lethal.contains(&unit))
                        {
                            self.activation
                                .defense
                                .work
                                .push(Task { home, unit, action });
                        }
                    }
                }
            }
        }
        self.activation.defense.work.reverse();
        self.activation.defense.teams.reverse();
    }

    pub(in crate::npc) fn defend(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if let Some(previous) = self.activation.defense.previous.take() {
            // Military may have deleted or replaced a prospective recruit.
            // A successor has already acted. Refill with live reserves,
            // preserving only actual continuing members across this pass.
            if self
                .operations
                .iter()
                .flat_map(NpcOperation::members)
                .any(|&id| v.own_unit(id).is_none())
            {
                self.operations = previous.clone();
                homeland::allocate(
                    v,
                    &mut self.operations,
                    &self.observations,
                    &self.defenses,
                    &self.activation,
                    scratch,
                );
            }
            if self
                .operations
                .iter()
                .any(|o| matches!(o, NpcOperation::Relief { .. }))
            {
                let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
                self.prepare_defense(v, &previous, targets, &mut q);
                *scratch = q.into_scratch(None);
            }
        }
        while let Some(task) = self.activation.defense.work.pop() {
            if let Some(cmd) = self.protect_member(v, targets, scratch, task) {
                return Some(cmd);
            }
        }
        if let Some(order) =
            homeland::garrison_move(v, &self.operations, scratch, &mut self.activation)
        {
            return Some(Command::Movement(order));
        }
        if !self
            .operations
            .iter()
            .any(|o| matches!(o, NpcOperation::Relief { .. }))
        {
            return None;
        }
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let cmd = self.defense_orders(v, targets, &mut q);
        *scratch = q.into_scratch(None);
        cmd
    }

    fn defense_orders(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        targets.observe(v);
        if let Some(cmd) = self.fire(v, targets, q) {
            return Some(cmd);
        }
        while let Some(team) = self.activation.defense.teams.pop() {
            if let Some(cmd) = self.defense_volley(v, targets, q, &team) {
                return Some(cmd);
            }
        }
        // Operation Move clears pending operations even on members
        // already in position. Later controllers cannot recruit the team.
        if let Some((unit, _)) = v.owned_units().find(|(id, u)| {
            u.has_pending_operation() && self.defense_reserved(v, *id) && v.can_cancel(*id)
        }) {
            return Some(Command::Movement(MovementOrder::Cancel { unit }));
        }
        if self.activation.defense.movement.orders.is_none() {
            self.activation.defense.movement.orders = Some(Vec::new());
            self.deploy_defenders(v, q, &mut Vec::new(), &mut targets.influence);
            self.assign_steps(v);
            self.finish_batch();
        }
        if let Some(cmd) = self.next_move(v) {
            return Some(cmd);
        }
        for (id, _) in v.owned_units() {
            if self.activation.available(id) && self.defense_reserved(v, id) {
                self.activation.done.push(id);
            }
        }
        None
    }

    fn protect_member(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
        task: Task,
    ) -> Option<Command> {
        let Task { home, unit, action } = task;
        let u = v.own_unit(unit)?;
        if u.movement.is_zero()
            || !v.owned_cities().any(|(_, c)| c.plot == home)
            || !on_team(&self.operations, home, unit)
        {
            return None;
        }
        let d = v.rules().unit(u.kind);
        // Protect Outside Range applies independently at the start of
        // each pass. A retreat can put the unit inside the protected ring.
        if matches!(action, Action::Retreat | Action::Recover) && v.distance(home, u.plot) < 5 {
            return None;
        }
        let follow = |action| Task { action, ..task };
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let mut step = |goal, retain| {
            let danger = targets.influence.get(&mut q);
            let to = workers::safest_towards(v, u, &mut q, danger, &[], goal, retain)?;
            movement(v, u, q.take_path_to(unit, to)?)
        };
        let mut cmd = None;
        if action == Action::Retreat {
            if d.bombard == 0
                && !v.owned_cities().any(|(_, c)| c.plot == u.plot)
                && !v.iter_visible_foreign_cities().any(|c| c.plot == u.plot)
            {
                self.activation.done.push(unit);
                cmd = step(Some(home), wounded(u) && u.can_promote());
            }
        } else {
            let owner = v.remembered_plot(u.plot).and_then(|p| p.owner());
            let water = d.domain == Domain::Land
                && v.remembered_plot(u.plot)
                    .is_some_and(|p| p.terrain.is_water());
            let danger = targets.influence.get(&mut q)[u.plot.index()] > 0;
            match action {
                Action::Recover if wounded(u) || water && unescorted_land(v, u) && danger => {
                    if let Some(promotion) = self.promotion(v, u) {
                        if self.activation.available(unit) {
                            self.activation.done.push(unit);
                        }
                        if v.can_cancel(unit) {
                            self.activation.queue(PendingStep::Promote {
                                unit: PendingActor::for_unit(v, &self.operations, unit),
                                from: u.plot,
                                promotion,
                            });
                            cmd = Some(Command::Movement(MovementOrder::Cancel { unit }));
                        } else {
                            cmd = Some(Command::Unit(UnitOrder::PromoteUnit { unit, promotion }));
                        }
                    } else if d.bombard == 0 {
                        if d.domain == Domain::Sea
                            && owner != Some(v.actor())
                            && !owner.is_some_and(|p| v.relation(p).is_some_and(|r| r.alliance))
                        {
                            for op in &mut self.operations {
                                if let NpcOperation::Relief { units, .. } = op {
                                    units.retain(|&id| id != unit);
                                }
                            }
                        } else {
                            self.activation.defense.work.push(follow(Action::Plunder));
                            if water {
                                let power = targets.influence.get(&mut q);
                                cmd = workers::safest_towards(
                                    v,
                                    u,
                                    &mut q,
                                    power,
                                    &[],
                                    Some(home),
                                    false,
                                )
                                .and_then(|to| movement(v, u, q.take_path_to(unit, to)?));
                            }
                        }
                    }
                }
                Action::Plunder => {
                    self.activation.defense.work.push(follow(Action::Shelter));
                    if v.pillage_amount(unit).is_some_and(|amt| amt > 0) {
                        cmd = Some(Command::Combat(CombatOrder::Pillage { unit }));
                    }
                }
                Action::Shelter => {
                    self.activation.defense.work.push(follow(Action::Rest));
                    if danger || owner.is_some_and(|p| v.is_at_war(p)) {
                        let power = targets.influence.get(&mut q);
                        cmd = workers::safest_plot(v, u, &mut q, power, &[])
                            .and_then(|to| movement(v, u, q.take_path_to(unit, to)?));
                    }
                }
                Action::Rest => {
                    if self.activation.available(unit) {
                        self.activation.done.push(unit);
                    }
                    cmd = rest(v, u).map(Command::Movement);
                }
                _ => {}
            }
        }
        *scratch = q.into_scratch(None);
        cmd
    }
}
