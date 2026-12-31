//! Free Cities approach the incident coordinates without a designated enemy.
//! A command suspends the current child, including during a checkpoint.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Node {
    Units,
    Move,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct IndependentPass {
    fresh: Option<Vec<u64>>,
    threatened: Vec<u64>,

    pending: Option<Vec<(Mission, Node)>>,
}

impl IndependentPass {
    pub(in crate::npc::tactics) fn active(&self) -> Option<Mission> {
        self.pending.as_ref()?.last().map(|item| item.0)
    }
}

impl MinorSeat {
    pub(in crate::npc) fn update_incidents(&mut self, v: &PlayerView<'_>, threatened: Vec<u64>) {
        let pass = &mut self.activation.independent;
        if pass.pending.is_none() {
            pass.threatened = threatened;
            pass.fresh.get_or_insert_with(|| {
                v.cities_in_slot_order()
                    .filter_map(|(_, c)| {
                        let raid = c.identity.independent.as_ref()?.retaliation.as_ref()?;
                        (!raid.deployed).then_some(raid.sequence)
                    })
                    .collect()
            });
        }
    }

    pub(super) fn retaliate(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        use Node::*;
        if self.activation.independent.pending.is_none() {
            let mut tasks = Vec::new();
            for op in TacticalOrder::groups(v, &self.operations).rev() {
                let FreeCityAssault {
                    home_city,

                    units,
                    at_target,
                    ..
                } = op
                else {
                    continue;
                };
                // A partial team owns its recruits but has not passed
                // Recruit Units. Neither attack nor movement runs yet.
                if let Some(raid) = v
                    .own_city(home_city)
                    .and_then(|c| c.identity.independent.as_ref()?.retaliation.as_ref())
                    && (!raid.deployed)
                {
                    self.activation.done.extend(&raid.members);
                    continue;
                }
                // StartMilitaryOperation never sets EnemyPlayer for this tree.
                // Siege errors during Update, suppressing all of the concurrent
                // actions before the priority sweep destroys the one-use tree.
                if at_target {
                    return Some(Command::Raid(c6_sim::RaidOrder::EndRetaliation {
                        city: home_city,
                    }));
                }
                if units.is_empty() {
                    continue;
                }
                let key = op.key()?;
                tasks.extend([(key, Move), (key, Units)]);
                let pass = &self.activation.independent;
                // Node 5 and node 7 have identical filters but execute
                // separate plans. A surviving target can receive another
                // assignment from a previously unassigned fighter.
                if let Some(raid) = v
                    .own_city(home_city)
                    .and_then(|c| c.identity.independent.as_ref()?.retaliation.as_ref())
                    && pass
                        .fresh
                        .as_ref()
                        .is_some_and(|ids| ids.contains(&raid.sequence))
                    && pass.threatened.contains(&raid.sequence)
                {
                    tasks.push((key, Units));
                }
            }
            self.activation.independent.pending = Some(tasks);
        }
        while let Some(&(key, node)) = self.activation.independent.pending.as_ref()?.last() {
            if let Some(op @ FreeCityAssault { units, .. }) =
                TacticalOrder::for_mission(v, &self.operations, key)
            {
                match node {
                    Move => {
                        if let Some(&unit) = units.iter().find(|&&id| {
                            v.own_unit(id).is_some_and(|u| u.has_pending_operation())
                                && v.can_cancel(id)
                        }) {
                            return Some(Command::Movement(MovementOrder::Cancel { unit }));
                        }
                        if self.activation.movement().orders.is_none() {
                            self.routes.prune(v);
                            self.activation.movement().orders = Some(Vec::new());
                            self.plan_expeditions(v, q, &mut Vec::new(), &mut targets.influence);
                            self.assign_steps(v);
                            self.finish_batch();
                        }
                        if let Some(cmd) = self.next_move(v) {
                            return Some(cmd);
                        }
                    }
                    Units => {
                        let mut shots = Vec::new();
                        for &id in units {
                            let Some(u) = v.own_unit(id) else { continue };
                            if !self.activation.available(id)
                                || u.attacks_remaining == 0
                                || u.movement.is_zero()
                                || !assault_fighter(v, u)
                            {
                                continue;
                            }
                            {
                                raiders::entries(
                                    v,
                                    &self.activation.battle,
                                    targets,
                                    u,
                                    &op,
                                    true,
                                    &mut shots,
                                    None,
                                );
                            }
                            volley::collect(
                                v,
                                &self.activation.battle,
                                targets,
                                u,
                                &self.operations,
                                &mut shots,
                                &mut Priority::Low,
                                volley::Scope::Nearby,
                            );
                        }
                        {
                            self.activation.battle.retain_targets(v, &mut shots);
                        }
                        self.activation.volley.plan_raid(v, shots);
                    }
                }
            }
            self.activation.independent.pending.as_mut()?.pop();
            if node == Move {
                self.activation.volley = Default::default();
                self.activation.defense.movement = Default::default();
            }
            if let Some(cmd) = self.fire(v, targets, q) {
                return Some(cmd);
            }
        }
        self.controllers.finish_incidents(v, &self.operations);
        None
    }
}
