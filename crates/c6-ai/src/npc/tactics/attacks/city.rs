//! Manager::DoTurn visits a tree, then DoGameCoreActions executes its
//! successful children in node order. Only a command suspends this walk.
use super::*;
use crate::npc::AssaultStage;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Node {
    Alpha(Domain),
    Units(Domain),
    Formation,
    Pillage,
    Siege,
    Attack(Domain),
    Districts,
    Clear,
    Move,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct Pass {
    slots: Option<Vec<usize>>,
    active: Option<Mission>,
    nodes: Vec<Node>,
    members: Vec<UnitId>,
    retiring: Vec<UnitId>,
    refit: Option<(usize, crate::npc::production::RefitPass)>,
}

impl Pass {
    pub(in crate::npc::tactics) fn retiring(&self, id: UnitId) -> bool {
        self.retiring.contains(&id)
    }

    fn schedule(
        &mut self,
        before: AssaultStage,
        after: AssaultStage,
        siege: bool,
        alpha: bool,
        contact: &[Node],
    ) {
        use Node::*;
        // A completed Move still clears pending orders on its way out.
        // A Sequence can enter another branch on this very update.
        if before == AssaultStage::Assemble {
            self.nodes.extend_from_slice(contact);
            if siege {
                self.nodes.push(Formation);
            }
            self.nodes.push(Clear);
        }
        if before != AssaultStage::Attack && after != AssaultStage::Assemble {
            self.nodes.extend_from_slice(contact);
            self.nodes.extend([Pillage, Siege, Clear]);
        }
        if after == AssaultStage::Attack {
            if alpha {
                self.nodes.extend([Alpha(Domain::Land), Alpha(Domain::Sea)]);
            }
            self.nodes.extend_from_slice(contact);
            self.nodes.extend([
                Districts,
                Siege,
                Attack(Domain::Land),
                Attack(Domain::Sea),
                Pillage,
                Clear,
            ]);
        }
        self.nodes.push(Move);
        self.nodes.reverse();
    }

    pub(in crate::npc::tactics) fn district_only(&self) -> bool {
        self.nodes.last() == Some(&Node::Districts)
    }

    pub(in crate::npc::tactics) fn owns(&self, order: TacticalOrder<'_>) -> bool {
        self.active.is_some() && self.active == order.key()
    }
}

impl Activation {
    // Operation::ChooseForRecruiting returns land then naval winners,
    // each sorted by ID. Manager assigns them individually. A linked
    // partner assigned earlier counts even if it joined this same tree.
    pub(in crate::npc) fn assign_recruits(
        &mut self,
        v: &PlayerView<'_>,
        members: &[UnitId],
        previous: usize,
    ) {
        let order = |id: UnitId| {
            (
                v.rules().unit(v.own_unit(id).unwrap().kind).domain == Domain::Sea,
                id,
            )
        };
        let mut exits = members[previous..]
            .iter()
            .copied()
            .filter(|&id| {
                v.own_unit(id).is_some_and(|u| u.escort.is_some())
                    && v.formation_members(id).into_iter().flatten().any(|other| {
                        members[..previous].contains(&other)
                            || members[previous..].contains(&other) && order(other) < order(id)
                    })
            })
            .collect::<Vec<_>>();
        exits.sort_unstable_by_key(|&id| order(id));
        self.recruit_detach.extend(exits);
    }

    // Manager::CheckForDestroy comes after every tree at the current
    // priority has updated. A cancelled team's unprocessed members
    // become free for Tactical and Homeland only after that sweep.
    pub(in crate::npc) fn retire_assault(&mut self, members: &[UnitId]) {
        if self.assaults.slots.is_some() {
            self.assaults.retiring.extend_from_slice(members);
        }
    }
}

impl MinorSeat {
    pub(in crate::npc) fn attack_cities(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if self.activation.assaults.slots.is_none() {
            let mut slots = self.schedule_assaults(v);
            // Upgrade Units and both assault definitions have priority 3.
            // All their actions precede priority-two emergency purchases.
            slots.extend_from_slice(&self.controllers.refits);
            slots.sort_unstable_by(|a, b| b.cmp(a));
            self.activation.assaults.slots = Some(slots);
        }
        loop {
            if let Some((slot, mut pass)) = self.activation.assaults.refit.take() {
                if let Some(cmd) = pass.choose(v, slot, self, scratch, targets) {
                    self.activation.assaults.refit = Some((slot, pass));
                    return Some(cmd);
                }
                if !pass.running {
                    self.controllers.refits.retain(|&id| id != slot);
                } else {
                    // ReleaseUnusedUnits frees idle members of a running,
                    // unlocked non-operation tree immediately.
                    self.controllers
                        .refitting
                        .retain(|&(owner, id)| owner != slot || self.activation.done.contains(&id));
                }
            }
            if let Some(key) = self.activation.assaults.active {
                if TacticalOrder::for_mission(v, &self.operations, key).is_some() {
                    targets.observe(v);
                    if let Some(cmd) = self.run_assault(v, targets, scratch) {
                        return Some(cmd);
                    }
                }
                // A destroyed tree frees its unprocessed units for later
                // controllers. A backup objective retains the same tree.
                if let Mission::Assault(_, _, _, _, slot) = key
                    && let Some(force) = self.operations.iter().find_map(|op| match op {
                        NpcOperation::Assault(f) if f.slot == slot => Some(f),
                        _ => None,
                    })
                {
                    for &id in &force.units {
                        if self.activation.available(id) {
                            self.activation.done.push(id);
                        }
                    }
                }
                self.activation.recruit_detach.clear();
                self.activation.assaults.members.clear();
                self.activation.assaults.active = None;
                self.activation.assaults.nodes.clear();
                self.activation.defense.reset_orders();
                self.activation.volley = Default::default();
                self.activation.formations.clear_siege();
            }
            let Some(slot) = self.activation.assaults.slots.as_mut()?.pop() else {
                self.review_training(v);
                self.controllers.finish(&self.operations);
                self.activation.assaults.retiring.clear();
                return None;
            };
            targets.observe(v);
            if self.controllers.refits.contains(&slot) {
                self.activation.assaults.refit = Some((slot, Default::default()));
                continue;
            }
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            self.begin_assault(v, targets, &mut q, slot);
            *scratch = q.into_scratch(None);
            if let Some(order) = self.development.next_clear(v) {
                return Some(Command::City(order));
            }
        }
    }

    fn begin_assault(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        slot: usize,
    ) {
        use Node::*;
        let Some(old) = self.operations.iter().find_map(|op| match op {
            NpcOperation::Assault(f) if f.slot == slot => Some(f),
            _ => None,
        }) else {
            return;
        };
        let before = old.stage;
        let previous = old.units.clone();
        let protect = !self.alpha_ready(v, old);
        self.muster(v, slot);
        let Some(op @ CityAssault(f)) = TacticalOrder::groups(v, &self.operations)
            .find(|o| matches!(o,CityAssault(f) if f.slot == slot))
        else {
            self.activation.retire_assault(&previous);
            self.activation.formations.clear_siege();
            return;
        };
        let attack = f.stage == crate::npc::AssaultStage::Attack;
        let alpha = attack && self.alpha_ready(v, f);
        let pass = &mut self.activation.assaults;
        pass.active = op.key();
        pass.members.clone_from(&f.units);
        self.activation.recruit_detach.reverse();
        let mut contact = Vec::new();
        for domain in [Domain::Land, Domain::Sea] {
            if f.units.iter().any(|&id| {
                v.own_unit(id).is_some_and(|u| {
                    v.rules().unit(u.kind).domain == domain
                        && (!previous.contains(&id) || team::in_area(v, targets, u))
                })
            }) {
                contact.push(Units(domain));
            }
        }
        pass.schedule(
            before,
            f.stage,
            f.proposal.operation.siege(),
            alpha,
            &contact,
        );
        if protect {
            self.prepare_assault_protection(v, targets, q, &previous);
        }
    }

    fn run_assault(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        while let Some(unit) = self.activation.recruit_detach.pop() {
            if v.own_unit(unit).is_some_and(|u| u.escort.is_some())
                && TacticalOrder::for_unit(v, &self.operations, unit)
                    .is_some_and(|o| self.activation.assaults.owns(o))
            {
                return Some(Command::Movement(MovementOrder::BreakEscort { unit }));
            }
        }
        if let Some(cmd) = self.separate_recruits(v, &self.activation.assaults.members) {
            return Some(cmd);
        }
        if let Some(cmd) = self.protect_assaults(v, targets, scratch) {
            return Some(cmd);
        }
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let cmd = self.assault_orders(v, targets, &mut q);
        *scratch = q.into_scratch(None);
        cmd
    }

    fn assault_orders(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        use Node::*;
        if let Some(cmd) = self.fire(v, targets, q) {
            return Some(cmd);
        }
        while let Some(&node) = self.activation.assaults.nodes.last() {
            let cmd = match node {
                Alpha(domain) | Attack(domain) | Units(domain) => {
                    // One PlanCombatMoves call per team. A saved volley
                    // resumes its remaining orders, never a fresh scan.
                    self.activation.assaults.nodes.pop();
                    let shots = self.team_shots(v, targets, domain, matches!(node, Units(_)));
                    self.activation.volley.plan_raid(v, shots);
                    if let Some(cmd) = self.fire(v, targets, q) {
                        return Some(cmd);
                    }
                    continue;
                }
                Formation => self.formation_visits(v, q, self.activation.assaults.active?),
                Pillage | Districts => self.operation_pillage(v, targets, q, false),
                Siege => self.activation.volley.siege.next(
                    &self.activation.battle.plans,
                    v,
                    &self.operations,
                    q,
                    None,
                    &self.activation.done,
                    self.activation.assaults.active,
                ),
                Clear => self.clear_assault_orders(v),
                Move => self.assault_move(v, targets, q),
            };
            if cmd.is_some() {
                return cmd;
            }
            if node == Siege {
                self.activation.volley.siege = Default::default();
            }
            self.activation.assaults.nodes.pop();
        }
        None
    }

    fn clear_assault_orders(&self, v: &PlayerView<'_>) -> Option<Command> {
        let pass = &self.activation.assaults;
        for domain in [Domain::Land, Domain::Sea] {
            for &unit in &pass.members {
                if v.own_unit(unit).is_some_and(|u| {
                    v.rules().unit(u.kind).domain == domain && u.has_pending_operation()
                }) && v.can_cancel(unit)
                    && TacticalOrder::for_unit(v, &self.operations, unit)
                        .is_some_and(|o| pass.owns(o))
                {
                    return Some(Command::Movement(MovementOrder::Cancel { unit }));
                }
            }
        }
        None
    }

    fn assault_move(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        if self.activation.movement().orders.is_none() {
            self.routes.prune(v);
            self.activation.movement().orders = Some(Vec::new());
            self.plan_expeditions(v, q, &mut Vec::new(), &mut targets.influence);
            self.assign_steps(v);
            self.finish_batch();
        }
        self.next_move(v)
    }

    fn team_shots(
        &self,
        v: &PlayerView<'_>,
        targets: &Targets,
        domain: Domain,
        units: bool,
    ) -> Vec<Shot> {
        let mut shots = Vec::new();
        let members = self
            .activation
            .assaults
            .members
            .iter()
            .copied()
            .filter(|&id| {
                v.own_unit(id).is_some_and(|u| {
                    v.rules().unit(u.kind).domain == domain
                        && !self.activation.done.contains(&id)
                        && !u.movement.is_zero()
                        && (!units || assault_fighter(v, u))
                }) && TacticalOrder::for_unit(v, &self.operations, id)
                    .is_some_and(|o| self.activation.assaults.owns(o))
            })
            .collect::<Vec<_>>();
        for &id in &members {
            let u = v.own_unit(id).unwrap();
            if u.attacks_remaining == 0 || !v.rules().unit(u.kind).is_combat() {
                continue;
            }
            let scope = if units {
                volley::Scope::Assault(&members)
            } else {
                volley::Scope::Districts
            };
            volley::collect(
                v,
                &self.activation.battle,
                targets,
                u,
                &self.operations,
                &mut shots,
                &mut Priority::Low,
                scope,
            );
        }
        self.activation.battle.retain_targets(v, &mut shots);
        shots
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Domain::{Land, Sea};
    use Node::*;

    #[test]
    fn successful_siege_rally_and_march_keep_their_own_earlier_children() {
        let mut pass = Pass::default();
        pass.schedule(
            AssaultStage::Assemble,
            AssaultStage::Attack,
            true,
            true,
            &[Units(Land)],
        );
        pass.nodes.reverse();
        assert_eq!(
            pass.nodes,
            [
                Units(Land),
                Formation,
                Clear,
                Units(Land),
                Pillage,
                Siege,
                Clear,
                Alpha(Land),
                Alpha(Sea),
                Units(Land),
                Districts,
                Siege,
                Attack(Land),
                Attack(Sea),
                Pillage,
                Clear,
                Move
            ]
        );
    }
}
