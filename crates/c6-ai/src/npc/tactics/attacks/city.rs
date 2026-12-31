//! Manager::DoTurn visits a tree, then DoGameCoreActions executes its
//! successful children in node order. Only a command suspends this walk.
use super::*;
use crate::npc::AssaultStage;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Node {
    Alpha(Domain),
    Units(Domain),
    March(Domain, crate::npc::staging::Hex),
    Formation,
    AirApproach,
    AirAttack,
    Fort,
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
    air_started: bool,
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
        contact: &[(Domain, Option<crate::npc::staging::Hex>)],
    ) {
        use Node::*;
        // A completed Move still clears pending orders on its way out.
        // A Sequence can enter another branch on this very update.
        if before == AssaultStage::Assemble {
            self.nodes.extend(contact.iter().map(|&(d, _)| Units(d)));
            if siege {
                self.nodes.push(Formation);
            }
            self.nodes.push(Clear);
        }
        if matches!(before, AssaultStage::Assemble | AssaultStage::SiegeWait(_)) {
            if siege && after != AssaultStage::Assemble {
                // Siege node 29 tests the line of march on leaving rally.
                for &(domain, center) in contact {
                    if let Some(center) = center {
                        self.nodes.push(March(domain, center));
                    }
                }
            }
        }
        if matches!(after, AssaultStage::SiegeWait(_)) {
            self.nodes.reverse();
            return;
        }
        if before != AssaultStage::Attack && after != AssaultStage::Assemble {
            self.nodes.extend(contact.iter().map(|&(d, _)| Units(d)));
            if siege {
                self.nodes.push(AirApproach);
            }
            self.nodes.extend([Pillage, Siege, Clear]);
        }
        if after == AssaultStage::Attack {
            if alpha {
                self.nodes.extend([Alpha(Domain::Land), Alpha(Domain::Sea)]);
            }
            self.nodes.extend(contact.iter().map(|&(d, _)| Units(d)));
            self.nodes.extend([Districts, Siege, Fort]);
            if siege {
                self.nodes.push(AirAttack);
            }
            self.nodes
                .extend([Attack(Domain::Land), Attack(Domain::Sea), Pillage, Clear]);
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
                // The final running child executes even when TurnLimit failed.
                self.operations.retain(|op|!matches!(op,NpcOperation::Assault(f) if f.expired && TacticalOrder::CityAssault(f).key()==Some(key)));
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
                self.controllers.finish(&self.operations, &self.patrols);
                self.activation.assaults.retiring.clear();
                return None;
            };
            targets.observe(v);
            if self.controllers.refits.contains(&slot) {
                self.activation.assaults.refit = Some((slot, Default::default()));
                continue;
            }
            let mut q = v.spatial_queries(std::mem::take(scratch));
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
                // Recruitment refreshes battle lines. Keep
                // the center fixed through earlier attacks in this same pass.
                let center =
                    if matches!(before, AssaultStage::Assemble | AssaultStage::SiegeWait(_))
                        && f.stage != AssaultStage::Assemble
                        && f.proposal.operation.siege()
                    {
                        team::midpoint(v, targets, &f.units, domain)
                    } else {
                        None
                    };
                contact.push((domain, center));
            }
        }
        pass.schedule(
            before,
            f.stage,
            f.proposal.operation.siege(),
            alpha,
            &contact,
        );
        if attack
            && before != AssaultStage::Attack
            && !f.units.iter().filter_map(|&id| v.own_unit(id)).any(|u| {
                !v.rules().unit(u.kind).flags.paradrop && v.distance(u.plot, f.proposal.plot) <= 2
            })
        {
            // Projected reach completes the node but does not set GoodPosition.
            if let Some(i) = pass
                .nodes
                .windows(2)
                .position(|nodes| nodes == [Node::Clear, Node::Siege])
            {
                pass.nodes[i] = Node::Move;
            }
        }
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
        if let Some(cmd) = self.protect_operations(v, targets, scratch) {
            return Some(cmd);
        }
        let mut q = v.spatial_queries(std::mem::take(scratch));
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
                Alpha(domain) | Attack(domain) | Units(domain) | March(domain, _) => {
                    // One PlanCombatMoves call per team. A saved volley
                    // resumes its remaining orders, never a fresh scan.
                    self.activation.assaults.nodes.pop();
                    let shots = self.team_shots(v, targets, domain, node);
                    self.activation.volley.plan_raid(v, shots);
                    if let Some(cmd) = self.fire(v, targets, q) {
                        return Some(cmd);
                    }
                    continue;
                }
                AirApproach | AirAttack => {
                    let pass = &self.activation.assaults;
                    let CityAssault(f) =
                        TacticalOrder::for_mission(v, &self.operations, pass.active?)?
                    else {
                        return None;
                    };
                    self.air_assault(v, f.proposal.plot, node == AirApproach)
                }
                Fort => {
                    self.activation.assaults.nodes.pop();
                    if let Some(cmd) = self.build_fort(v) {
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
                    &mut self.activation.done,
                    self.activation.assaults.active,
                ),
                Clear => self.clear_assault_orders(v),
                Move => self.assault_move(v, targets, q),
            };
            if cmd.is_some() {
                return cmd;
            }
            if matches!(node, AirApproach | AirAttack) {
                self.activation.assaults.air_started = false;
            }
            if node == Move {
                self.activation.defense.movement = Default::default();
            }
            if node == Siege {
                self.activation.volley.siege = Default::default();
            }
            self.activation.assaults.nodes.pop();
        }
        None
    }

    fn build_fort(&self, v: &PlayerView<'_>) -> Option<Command> {
        let pass = &self.activation.assaults;
        for d in v
            .rules()
            .available_improvements()
            .filter(|d| d.neutral_site && d.defense_bonus > 0)
        {
            if d.prereq_tech.is_some_and(|t| !v.player().has_tech(t)) {
                continue;
            }
            for &builder in &pass.members {
                let Some(u) = v.own_unit(builder) else {
                    continue;
                };
                if u.build_charges(v.rules()) == 0
                    || !(d.exclusive_builder == Some(u.kind)
                        || d.engineer_only && v.rules().unit(u.kind).flags.engineer)
                    || !TacticalOrder::for_unit(v, &self.operations, builder)
                        .is_some_and(|o| pass.owns(o))
                {
                    continue;
                }
                // The node chooses a worker before the operation tests its tile.
                return v
                    .legal_improvements(builder)
                    .contains(&d.kind)
                    .then_some(Command::Unit(UnitOrder::ImproveTile {
                        builder,
                        improvement: d.kind,
                    }));
            }
        }
        None
    }

    fn air_assault(
        &mut self,
        v: &PlayerView<'_>,
        goal: PlotId,
        approaching: bool,
    ) -> Option<Command> {
        let pass = &self.activation.assaults;
        let district = v.remembered_plot(goal)?.district_kind;
        if district.is_none() || !v.rules().district(district).defensible {
            return None;
        }
        let bombers = pass
            .members
            .iter()
            .copied()
            .chain(v.units_in_slot_order().filter_map(|(id, u)| {
                (v.rules().unit(u.kind).domain == Domain::Air
                    && TacticalOrder::for_unit(v, &self.operations, id).is_none()
                    && v.attack_range(id, AttackMode::Bombard)
                        .is_some_and(|r| v.distance(u.plot, goal) <= r))
                .then_some(id)
            }))
            .filter(|&id| {
                v.own_unit(id).is_some_and(|u| {
                    let def = v.rules().unit(u.kind);
                    def.domain == Domain::Air
                        && def.bombard > 0
                        && !u.movement.is_zero()
                        && !self.activation.done.contains(&id)
                })
            })
            .collect::<Vec<_>>();
        if bombers.is_empty() {
            if pass.air_started {
                return None;
            }
            if let Some(Mission::Assault(_, _, _, _, slot)) = pass.active
                && let Some(f) = self.operations.iter_mut().find_map(|op| match op {
                    NpcOperation::Assault(f) if f.slot == slot => Some(f),
                    _ => None,
                })
                && self.development.wants_bomber(slot, approaching)
                && let Some(city) = v
                    .own_city(f.home)
                    .or_else(|| v.owned_cities().next().map(|(_, c)| c))
                && let Some(kind) = crate::npc::production::Military::assess(
                    v,
                    city,
                    &self.observations,
                    self.activation.efficiency_techs,
                )
                .reinforcement(v, f.proposal.enemy, None, |k| {
                    let d = v.rules().unit(k);
                    (d.domain == Domain::Air && d.bombard > 0).then_some(false)
                })
            {
                self.development
                    .assaults
                    .retain(|r| r.slot != slot || r.airstrike != Some(approaching));
                self.development
                    .assaults
                    .push(crate::npc::production::Request {
                        slot,
                        kind,
                        bid: 0,
                        airstrike: Some(approaching),
                    });
            }
            return None;
        }
        self.activation.assaults.air_started = true;
        // Siege City Assault nodes 38 and 53 rotate the same three classes.
        let (combat, passive, improvement) = if approaching { (3, 1, 2) } else { (1, 2, 3) };
        let mut targets = Vec::new();
        for (p, _) in v.plots_within(goal, 3) {
            let Some(m) = v.remembered_plot(p) else {
                continue;
            };
            let rank = if m.district_kind.is_some()
                && m.owner().is_some_and(|owner| v.is_at_war(owner))
            {
                let d = v.rules().district(m.district_kind);
                if d.specialty && m.navigation & c6_sim::state::RememberedPlot::DISTRICT_ACTIVE != 0
                {
                    if d.defensible {
                        passive.min(combat)
                    } else {
                        passive
                    }
                } else if d.defensible {
                    combat
                } else {
                    continue;
                }
            } else if v.npc_improvement_target(p) {
                improvement
            } else {
                continue;
            };
            targets.push((rank, p));
        }
        targets.sort_unstable_by_key(|&(rank, p)| (rank, p.index()));
        for (_, plot) in targets {
            if let Some(&attacker) = bombers.iter().find(|&&id| v.can_order_air_attack(id, plot)) {
                return Some(Command::Combat(CombatOrder::AirAttack { attacker, plot }));
            }
        }
        for id in bombers {
            if let Some(order) = v.closer_air_base(id, goal) {
                self.activation.done.push(id);
                return Some(Command::Air(order));
            }
            for op in &mut self.operations {
                if let NpcOperation::Assault(f) = op
                    && f.units.contains(&id)
                {
                    f.units.retain(|&member| member != id);
                }
            }
            self.activation
                .assaults
                .members
                .retain(|&member| member != id);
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
        node: Node,
    ) -> Vec<Shot> {
        let units = matches!(node, Node::Units(_) | Node::March(..));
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
            let scope = match node {
                Node::March(_, center) => volley::Scope::March(center),
                Node::Units(_) => volley::Scope::Assault(&members),
                _ => volley::Scope::Districts,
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
    fn unassigned_bomber_switches_from_improvement_to_center_for_final_assault() {
        use c6_core::{ImprovementKind, MovementPoints, UnitKind};
        use c6_sim::{Simulator, lifecycle, state::air::Base};
        let mut sim = Simulator::new_stock(Default::default()).unwrap();
        let actor = PlayerId::new(2);
        let enemy = PlayerId::new(0);
        let mut w = sim.world_mut();
        w.set_active_player(actor);
        let mut plane = *w
            .state()
            .units()
            .iter()
            .find(|(_, u)| u.kind == UnitKind::Warrior)
            .unwrap()
            .1;
        let home = w.state().players().get(actor).unwrap().units[0];
        let base = w.unit(home).plot;
        let g = w.state().board().geometry();
        let goal = g
            .neighborhood(base, 5)
            .find(|&p| g.distance(p, base) >= 4 && w.state().board().is_passable_land(p))
            .unwrap();
        let farm = g
            .neighborhood(goal, 1)
            .skip(1)
            .find(|&p| w.state().board().is_passable_land(p))
            .unwrap();
        let city = lifecycle::apply_found_city(&mut w, enemy, UnitId::NONE, goal, "Target".into());
        w.claim_plot_for_city(city, farm);
        w.set_improvement(farm, ImprovementKind::Farm);
        let center = lifecycle::apply_found_city(&mut w, actor, UnitId::NONE, base, "Base".into());
        plane.kind = UnitKind::Bomber;
        plane.owner = actor;
        plane.plot = base;
        plane.movement = MovementPoints::ONE;
        plane.attacks_remaining = 1;
        let bomber = w.spawn_unit(plane);
        w.base_aircraft(bomber, Base::Center(center));
        w.set_war(actor, enemy, true);
        for p in [goal, farm] {
            w.remember_plot(
                actor,
                p,
                c6_sim::visibility::snapshot_plot_for_player(w.state(), actor, p),
            );
            w.set_plot_visible(actor, p, true);
        }
        let mut seat = MinorSeat::default();
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        for (approach, plot) in [(true, farm), (false, goal)] {
            let order = seat.air_assault(&v, goal, approach).unwrap();
            assert_eq!(
                order,
                Command::Combat(CombatOrder::AirAttack {
                    attacker: bomber,
                    plot
                })
            );
            sim.validate(actor, &order).unwrap();
        }
    }

    #[test]
    fn successful_siege_rally_and_march_keep_their_own_earlier_children() {
        let mut pass = Pass::default();
        pass.schedule(
            AssaultStage::Assemble,
            AssaultStage::Attack,
            true,
            true,
            &[(Land, Some((2, 3)))],
        );
        pass.nodes.reverse();
        assert_eq!(
            pass.nodes,
            [
                Units(Land),
                Formation,
                Clear,
                March(Land, (2, 3)),
                Units(Land),
                AirApproach,
                Pillage,
                Siege,
                Clear,
                Alpha(Land),
                Alpha(Sea),
                Units(Land),
                Districts,
                Siege,
                Fort,
                AirAttack,
                Attack(Land),
                Attack(Sea),
                Pillage,
                Clear,
                Move
            ]
        );
    }
}
