//! City Defense runs at priority four. The protection node tests the
//! continuing force before recruitment, then executes on the reinforced
//! teams. Within each team forced retreats precede individual recovery.
use super::*;
use crate::npc::{NpcOperation, homeland};
use c6_sim::movement::search::MovementPolicy as MovePolicy;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Pass {
    previous: Option<Vec<NpcOperation>>,
    work: Vec<Task>,
    cities: Vec<CityDefense>,
    pub(super) movement: progress::MovementBatch,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct CityDefense {
    home: PlotId,
    teams: Vec<(Vec<UnitId>, bool)>,
    fortify: bool,
    stationed: bool,
    released: Vec<UnitId>,
    districts: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Task {
    home: PlotId,
    unit: UnitId,
    action: Action,
    group: Group,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Group {
    Relief,
    Assault,
    Patrol(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Action {
    Retreat,
    Recover,
    Release,
    Escape,
    Plunder,
    Shelter,
    Rest,
}

impl Pass {
    // Economic visits units before this turn's new defense recruitment.
    pub(in crate::npc) fn claimed(&self, unit: UnitId) -> bool {
        self.previous
            .iter()
            .flatten()
            .any(|op| op.members().contains(&unit))
    }

    // Reallocation starts from the pre-Economic roster. Apply the same
    // cancellation there so it cannot revive a failed recruitment tree.
    pub(in crate::npc) fn cancel_training(
        &mut self,
        operations: &mut Vec<NpcOperation>,
        slot: usize,
        failed: bool,
    ) {
        for roster in std::iter::once(operations).chain(self.previous.iter_mut()) {
            roster.retain_mut(|op| {
                if let NpcOperation::Assault(f) = op
                    && f.slot == slot
                {
                    f.request = None;
                    return !failed;
                }
                true
            });
        }
    }

    // The preview may have lent members to a defense. Keep the original
    // roster, but do not restore cancelled or superseded objectives when
    // the actual recruitment pass starts.
    pub(in crate::npc) fn review_assaults(&mut self, ops: &[NpcOperation]) {
        if let Some(previous) = &mut self.previous {
            previous.retain_mut(|op| {
                let NpcOperation::Assault(old) = op else {
                    return true;
                };
                let Some(live) = ops.iter().find_map(|op| match op {
                    NpcOperation::Assault(f) if f.slot == old.slot => Some(f),
                    _ => None,
                }) else {
                    return false;
                };
                if old.proposal != live.proposal {
                    let members = std::mem::take(&mut old.units);
                    old.clone_from(live);
                    old.units = members;
                }
                true
            });
        }
    }

    pub(in crate::npc) fn add_assault(&mut self, operation: &NpcOperation) {
        if let Some(previous) = &mut self.previous {
            previous.push(operation.clone());
        }
    }

    pub(in crate::npc) fn remove_home(&mut self, home: PlotId) {
        if let Some(ops) = &mut self.previous {
            ops.retain(|op| !op.at_home(home));
        }
        self.work
            .retain(|task| task.home != home || task.group != Group::Relief);
    }

    pub(super) fn reset_orders(&mut self) {
        self.work.clear();
        self.movement = Default::default();
    }
    pub(in crate::npc) fn remember(&mut self, ops: &[NpcOperation]) {
        self.previous = Some(
            ops.iter()
                .filter(|op| match op {
                    NpcOperation::Relief { .. } | NpcOperation::Assault(_) => true,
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

fn wounded(u: &Unit, group: Group) -> bool {
    (Unit::MAX_HP - u.hp) * 100
        >= Unit::MAX_HP
            * match group {
                Group::Relief => 33,
                Group::Assault => 66,
                Group::Patrol(false) => 50,
                Group::Patrol(true) => 60,
            }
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
    // A pre-existing formation cannot move members controlled by
    // different trees. ExitFormation acts on the recruit, never the donor.
    pub(super) fn separate_recruits(
        &self,
        v: &PlayerView<'_>,
        members: &[UnitId],
    ) -> Option<Command> {
        for &unit in members {
            if v.own_unit(unit).is_none_or(|u| u.escort.is_none()) {
                continue;
            }
            if v.formation_members(unit)
                .into_iter()
                .flatten()
                .any(|other| {
                    !members.contains(&other)
                        && (self.controllers.refit_owner(other).is_some()
                            || self.defense_reserved(v, other)
                            || matches!(
                                TacticalOrder::for_unit(v, &self.operations, other),
                                Some(CityAssault(_))
                            ))
                })
            {
                return Some(Command::Movement(MovementOrder::BreakEscort { unit }));
            }
        }
        None
    }

    // WarUpdateOps revisits the roster without running recruitment or
    // rewinding completed teams. Quiet teams still awaiting their attack
    // node can now participate.
    pub(in crate::npc) fn update_defense_contacts(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
    ) {
        for city in &mut self.activation.defense.cities {
            for (members, contact) in &mut city.teams {
                *contact = members
                    .iter()
                    .filter_map(|&id| v.own_unit(id))
                    .any(|u| team::in_area(v, targets, u));
            }
        }
    }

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
                .units_in_slot_order()
                .filter(|(id, _)| on_team(&self.operations, home, *id))
                .collect::<Vec<_>>();
            let members = roster.iter().copied();
            targets.observe(v);
            let mut city = CityDefense {
                home,
                teams: Vec::new(),
                fortify: true,
                stationed: false,
                released: Vec::new(),
                districts: 0,
            };
            for domain in [Domain::Land, Domain::Sea] {
                let mut local = team::LocalStrength::default();
                let mut contact = false;
                let mut team = Vec::new();
                for (id, u) in members
                    .clone()
                    .filter(|(_, u)| v.rules().unit(u.kind).domain == domain)
                {
                    contact |= local.observe(v, targets, &self.activation, u)
                        || !on_team(previous, home, id);
                    team.push(id);
                }
                city.fortify &= local.advantage <= 10;
                if !team.is_empty() {
                    city.teams.push((team, contact));
                }
            }
            city.teams.reverse();
            self.activation.defense.cities.push(city);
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
                        || wounded(u, Group::Relief)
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
                            self.activation.defense.work.push(Task {
                                home,
                                unit,
                                action,
                                group: Group::Relief,
                            });
                        }
                    }
                }
            }
        }
        self.activation.defense.work.reverse();
        self.activation.defense.cities.reverse();
    }

    pub(in crate::npc) fn defend(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if let Some(previous) = self.activation.defense.previous.take() {
            // Economic can purchase reinforcements and Military can
            // replace or delete a unit. Recruit against the live roster,
            // preserving only the previous turn's actual controllers.
            self.operations = previous.clone();
            homeland::allocate(
                &self.standing,
                v,
                &mut self.operations,
                &self.observations,
                &self.defenses,
                &mut self.controllers,
                &self.activation,
                Some(&self.reviews),
            );
            for op in &self.operations {
                if let NpcOperation::Relief { units, .. } = op {
                    self.standing.release(units);
                }
            }
            if self
                .operations
                .iter()
                .any(|o| matches!(o, NpcOperation::Relief { .. }))
            {
                let mut q = v.spatial_queries(std::mem::take(scratch));
                self.prepare_defense(v, &previous, targets, &mut q);
                *scratch = q.into_scratch(None);
            }
        }
        // Manager::DoTurn executes a whole tree before the next
        // city's tree. Retain the battle lines but re-read occupied plots
        // and visible targets after each command.
        while let Some(city) = self.activation.defense.cities.last() {
            let home = city.home;
            if v.owned_cities()
                .any(|(_, c)| c.plot == home && self.reviews.get(c).is_some())
            {
                let members = v
                    .units_in_slot_order()
                    .filter_map(|(id, _)| on_team(&self.operations, home, id).then_some(id))
                    .collect::<Vec<_>>();
                if let Some(cmd) = self.separate_recruits(v, &members) {
                    return Some(cmd);
                }
                while self
                    .activation
                    .defense
                    .work
                    .last()
                    .is_some_and(|t| t.home == home)
                {
                    let task = self.activation.defense.work.pop().unwrap();
                    if let Some(cmd) = self.protect_member(v, targets, scratch, task) {
                        return Some(cmd);
                    }
                }
                let city = self.activation.defense.cities.last_mut().unwrap();
                if !city.stationed {
                    city.stationed = true;
                    let fortify = city.fortify;
                    if let Some(order) = homeland::station(
                        &mut self.standing,
                        v,
                        &mut self.operations,
                        scratch,
                        &mut self.activation,
                        home,
                        fortify,
                    ) {
                        return Some(Command::Movement(order));
                    }
                }
                let mut q = v.spatial_queries(std::mem::take(scratch));
                let cmd = self.defense_orders(v, targets, &mut q, home);
                *scratch = q.into_scratch(None);
                if cmd.is_some() {
                    return cmd;
                }
            } else {
                self.activation
                    .defense
                    .work
                    .retain(|task| task.home != home);
                self.operations.retain(|op| !matches!(op,NpcOperation::Relief{home_plot,..}|NpcOperation::Garrison{home_plot,..} if *home_plot==home));
                self.activation.volley = Default::default();
            }
            let city = self.activation.defense.cities.pop().unwrap();
            for op in &mut self.operations {
                if let NpcOperation::Relief { units, .. } = op {
                    units.retain(|id| !city.released.contains(id));
                }
            }
            self.activation.defense.movement = Default::default();
        }
        self.controllers.finish_defenses();
        None
    }

    fn defense_orders(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        home: PlotId,
    ) -> Option<Command> {
        targets.observe(v);
        if let Some(cmd) = self.fire(v, targets, q) {
            return Some(cmd);
        }
        while let Some(city) = self.activation.defense.cities.last_mut() {
            if city.districts >= city.teams.len() {
                break;
            }
            city.districts += 1;
            let team = city.teams[city.teams.len() - city.districts].0.clone();
            if let Some(cmd) = self.defense_districts(v, targets, q, &team, home) {
                return Some(cmd);
            }
        }
        while let Some((team, contact)) = self.activation.defense.cities.last_mut()?.teams.pop() {
            if contact && let Some(cmd) = self.team_volley(v, targets, q, &team, true, None) {
                return Some(cmd);
            }
        }
        // Operation Move clears pending operations even on members
        // already in position. Later controllers cannot recruit the team.
        if let Some((unit, _)) = v.units_in_slot_order().find(|(id, u)| {
            u.has_pending_operation() && on_team(&self.operations, home, *id) && v.can_cancel(*id)
        }) {
            return Some(Command::Movement(MovementOrder::Cancel { unit }));
        }
        if self.activation.defense.movement.orders.is_none() {
            self.activation.defense.movement.orders = Some(Vec::new());
            self.deploy_defenders(v, home, q, &mut Vec::new(), &mut targets.influence);
            self.assign_steps(v);
            self.finish_batch();
        }
        if let Some(cmd) = self.next_move(v) {
            return Some(cmd);
        }
        for (id, _) in v.units_in_slot_order() {
            if self.activation.available(id) && on_team(&self.operations, home, id) {
                self.activation.done.push(id);
            }
        }
        None
    }

    // Both city assault trees place Can Alpha before protection. Unlike
    // relief they use 66 percent damage and no minimum distance.
    pub(super) fn prepare_assault_protection(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        previous: &[UnitId],
    ) {
        for op in &self.operations {
            let NpcOperation::Assault(f) = op else {
                continue;
            };
            if !self.activation.assaults.owns(CityAssault(f))
                || !previous.iter().filter_map(|&id| v.own_unit(id)).any(|u| {
                    wounded(u, Group::Assault)
                        || team::in_area(v, targets, u) && protection::endangered(v, targets, u, q)
                        || unescorted_land(v, u) && targets.influence.get(q)[u.plot.index()] > 0
                })
            {
                continue;
            }
            let home = f.proposal.plot;
            for domain in [Domain::Land, Domain::Sea] {
                let mut recovery = Vec::new();
                for &unit in &f.units {
                    let Some(u) = v.own_unit(unit) else { continue };
                    if v.rules().unit(u.kind).domain != domain || !self.activation.available(unit) {
                        continue;
                    }
                    if team::in_area(v, targets, u) && protection::endangered(v, targets, u, q) {
                        self.activation.defense.work.push(Task {
                            home,
                            unit,
                            action: Action::Retreat,
                            group: Group::Assault,
                        });
                    }
                    recovery.push(Task {
                        home,
                        unit,
                        action: Action::Recover,
                        group: Group::Assault,
                    });
                }
                self.activation.defense.work.extend(recovery);
            }
        }
        self.activation.defense.work.reverse();
    }

    pub(super) fn prepare_patrol_protection(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        naval: bool,
        home: PlotId,
        members: &[UnitId],
        previous: &[UnitId],
    ) {
        let group = Group::Patrol(naval);
        if !previous.iter().filter_map(|&id| v.own_unit(id)).any(|u| {
            wounded(u, group)
                || team::in_area(v, targets, u) && protection::endangered(v, targets, u, q)
                || unescorted_land(v, u) && targets.influence.get(q)[u.plot.index()] > 0
        }) {
            return;
        }
        let mut recovery = Vec::new();
        let start = self.activation.defense.work.len();
        for &unit in members {
            let Some(u) = v.own_unit(unit) else { continue };
            if !self.activation.available(unit) {
                continue;
            }
            if team::in_area(v, targets, u) && protection::endangered(v, targets, u, q) {
                self.activation.defense.work.push(Task {
                    home,
                    unit,
                    group,
                    action: Action::Retreat,
                });
            }
            if wounded(u, group)
                || unescorted_land(v, u) && targets.influence.get(q)[u.plot.index()] > 0
            {
                recovery.push(Task {
                    home,
                    unit,
                    group,
                    action: Action::Recover,
                });
            }
        }
        self.activation.defense.work.extend(recovery);
        self.activation.defense.work[start..].reverse();
    }

    pub(super) fn protect_operations(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        while let Some(task) = self.activation.defense.work.pop() {
            if task.group != Group::Relief
                && let Some(cmd) = self.protect_member(v, targets, scratch, task)
            {
                return Some(cmd);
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
        let Task {
            home,
            unit,
            action,
            group,
        } = task;
        let u = v.own_unit(unit)?;
        let assigned = if let Group::Patrol(naval) = group {
            self.patrols[naval as usize]
                .as_ref()
                .is_some_and(|t| t.members.contains(&unit))
        } else if group == Group::Assault {
            matches!(TacticalOrder::for_unit(v,&self.operations,unit), Some(CityAssault(f)) if f.proposal.plot==home)
        } else {
            v.owned_cities().any(|(_, c)| c.plot == home) && on_team(&self.operations, home, unit)
        };
        if !assigned {
            return None;
        }
        // Promotion can spend the ship's last move before the team releases it.
        if action == Action::Release {
            if let Group::Patrol(naval) = group {
                if let Some(team) = &mut self.patrols[naval as usize] {
                    team.members.retain(|&id| id != unit);
                }
                return None;
            }
            if group == Group::Relief {
                if let Some(city) = self.activation.defense.cities.last_mut() {
                    city.released.push(unit);
                }
                return None;
            }
            for op in &mut self.operations {
                let members = match op {
                    NpcOperation::Relief {
                        home_plot, units, ..
                    } if group == Group::Relief && *home_plot == home => units,
                    NpcOperation::Assault(f)
                        if group == Group::Assault && f.proposal.plot == home =>
                    {
                        &mut f.units
                    }
                    _ => continue,
                };
                if members.contains(&unit) {
                    members.retain(|&id| id != unit);
                    break;
                }
            }
            return None;
        }
        if u.movement.is_zero() {
            return None;
        }
        let d = v.rules().unit(u.kind);
        // Protect Outside Range applies independently at the start of
        // each pass. A retreat can put the unit inside the protected ring.
        if group == Group::Relief
            && matches!(action, Action::Retreat | Action::Recover)
            && v.distance(home, u.plot) < 5
        {
            return None;
        }
        let follow = |action| Task { action, ..task };
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let mut step = |goal, retain| {
            let danger = targets.influence.get(&mut q);
            let to = workers::safest_towards(
                v,
                u,
                self.activation.stops(u.id),
                danger,
                &[],
                goal,
                retain,
            )?;
            movement(v, u, q.ordered(unit, to, MovePolicy::MOVE)?)
        };
        let mut cmd = None;
        if action == Action::Escape {
            cmd = step(Some(home), false);
        } else if action == Action::Retreat {
            if d.bombard == 0
                && !v.owned_cities().any(|(_, c)| c.plot == u.plot)
                && !v.iter_visible_foreign_cities().any(|c| c.plot == u.plot)
            {
                cmd = step(Some(home), wounded(u, group) && u.can_promote());
                self.activation.done.push(unit);
            }
        } else {
            let owner = v.remembered_plot(u.plot).and_then(|p| p.owner());
            let water = d.domain == Domain::Land
                && v.remembered_plot(u.plot)
                    .is_some_and(|p| p.terrain.is_water());
            let danger = targets.influence.get(&mut q)[u.plot.index()] > 0;
            match action {
                Action::Recover
                    if wounded(u, group) || water && unescorted_land(v, u) && danger =>
                {
                    if let Some(promotion) = self.promotion(v, u) {
                        if self.activation.available(unit) {
                            self.activation.done.push(unit);
                        }
                        if v.can_cancel(unit) {
                            self.activation
                                .queue(PendingStep::Promote { unit, promotion });
                            cmd =
                                Some(Command::Movement(MovementOrder::ClearForPromotion { unit }));
                        } else {
                            cmd = Some(Command::Unit(UnitOrder::PromoteUnit { unit, promotion }));
                        }
                    }
                    if d.bombard == 0 {
                        let work = &mut self.activation.defense.work;
                        if d.domain == Domain::Sea
                            && owner != Some(v.actor())
                            && !owner.is_some_and(|p| v.relation(p).is_some_and(|r| r.alliance))
                        {
                            // Sea is the last team. Release its ships after
                            // all its members have chosen recovery actions.
                            let end = work
                                .iter()
                                .position(|t| t.home == home)
                                .unwrap_or(work.len());
                            work.insert(end, follow(Action::Release));
                        } else {
                            work.push(follow(Action::Plunder));
                            if water {
                                work.push(follow(Action::Escape));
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
                        cmd = workers::safest_plot(v, u, self.activation.stops(u.id), power, &[])
                            .and_then(|to| movement(v, u, q.ordered(unit, to, MovePolicy::MOVE)?));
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
        // OperationProtectUnits ends a retreat on arrival before
        // starting the recovery pass, even if it reserved movement for
        // promotion. A blocked retreat can still promote in place.
        if let Some(to) = cmd.as_ref().and_then(PendingStep::destination) {
            if self.activation.available(unit) {
                self.activation.done.push(unit);
            }
            self.activation.queue(if action == Action::Shelter {
                PendingStep::FinishMoves(unit)
            } else {
                PendingStep::FinishAt {
                    unit: PendingActor::for_unit(v, &self.operations, unit),
                    to,
                }
            });
        }
        *scratch = q.into_scratch(None);
        cmd
    }
}
