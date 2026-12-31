//! Each Free Cities Assault owns its volley, siege and deployment.
//! A command suspends the current child, including during a checkpoint.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Node {
    Clear,
    Districts,
    Units,
    Siege,
    City,
    Improvements,
    Move,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc::tactics) struct IndependentPass {
    fresh: Option<Vec<u64>>,
    threatened: Vec<u64>,
    besieging: Vec<Mission>,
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

    pub(in crate::npc) fn remember_sieges(&mut self, v: &PlayerView<'_>) {
        self.activation.independent.besieging = TacticalOrder::groups(v, &self.operations)
            .filter(|o| {
                matches!(
                    o,
                    FreeCityAssault {
                        at_target: true,
                        ..
                    }
                )
            })
            .filter_map(|o| o.key())
            .collect();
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
                    target_plot,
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
                if units.is_empty() {
                    if at_target {
                        return Some(Command::Raid(c6_sim::RaidOrder::EndRetaliation {
                            city: home_city,
                        }));
                    }
                    continue;
                }
                let key = op.key()?;
                let sequence: &[_] = if at_target {
                    &[Districts, Units, Siege, City, Improvements, Move]
                } else {
                    &[Units, Move]
                };
                tasks.extend(sequence.iter().rev().map(|&node| (key, node)));
                // Sequence resumes at Concurrent 6 or 9, never at the
                // preceding Priority. Even a successful Move clears orders
                // before district pillage and the siege's own Nearby pass.
                let pass = &self.activation.independent;
                if at_target && !pass.besieging.contains(&key) {
                    let positioned = units.iter().filter_map(|&id| v.own_unit(id)).any(|u| {
                        !v.rules().unit(u.kind).flags.paradrop
                            && v.distance(u.plot, target_plot) <= 2
                    });
                    tasks.extend([(key, if positioned { Clear } else { Move }), (key, Units)]);
                }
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
                    Districts | Improvements => {
                        if let Some(cmd) =
                            self.operation_pillage(v, targets, q, node == Improvements)
                        {
                            return Some(cmd);
                        }
                    }
                    Siege => {
                        if let Some(cmd) = self.activation.volley.siege.next(
                            &self.activation.battle.plans,
                            v,
                            &self.operations,
                            q,
                            None,
                            &mut self.activation.done,
                            Some(key),
                        ) {
                            return Some(cmd);
                        }
                    }
                    Clear | Move => {
                        if let Some(&unit) = units.iter().find(|&&id| {
                            v.own_unit(id).is_some_and(|u| u.has_pending_operation())
                                && v.can_cancel(id)
                        }) {
                            return Some(Command::Movement(MovementOrder::Cancel { unit }));
                        }
                        if node == Clear {
                            self.activation.independent.pending.as_mut()?.pop();
                            continue;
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
                    Units | City => {
                        let mut shots = Vec::new();
                        for &id in units {
                            let Some(u) = v.own_unit(id) else { continue };
                            if !self.activation.available(id)
                                || u.attacks_remaining == 0
                                || u.movement.is_zero()
                                || node == Units && !assault_fighter(v, u)
                            {
                                continue;
                            }
                            if node == Units {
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
                                if node == Units {
                                    volley::Scope::Nearby
                                } else {
                                    volley::Scope::Districts
                                },
                            );
                        }
                        if node == Units {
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
