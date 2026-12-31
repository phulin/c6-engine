//! The two unnamed-enemy military operations share an evaluator and team
//! recruitment. Their controllers live until the operation ends.
use super::*;
use crate::npc::{
    NpcOperation, homeland,
    production::{Military, Request},
};
use c6_core::UnitKind;
use c6_rules::UnitClass;
use c6_sim::movement::search::MovementPolicy;
use c6_sim::state::PlayerKind;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Patrol {
    pub(in crate::npc) slot: usize,
    rally: PlotId,
    goal: PlotId,
    backup: Option<PlotId>,
    value: i32,
    pub(in crate::npc) members: Vec<UnitId>,
    pub(in crate::npc) request: Option<UnitKind>,
    wait: u8,
    updated: Option<u32>,
    deployed: bool,
    attacking: bool,
    pursuit: bool,
    orders: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Step {
    Protect(UnitId),
    Nearby,
    Move(UnitId),
    Attack(UnitId),
    Explore(UnitId),
}

fn power(v: &PlayerView<'_>, u: &Unit) -> i32 {
    homeland::military_strength(v, u.kind, u.owner, u.formation, Unit::MAX_HP - u.hp)
}

#[derive(Clone, Copy)]
struct Bid {
    rally: PlotId,
    goal: PlotId,
    odds: f32,
    value: i32,
}

impl MinorSeat {
    fn patrol_bid(&self, v: &PlayerView<'_>, naval: bool) -> Option<Bid> {
        let camps = &self.city_targets.camps;
        let active = self.patrols[naval as usize].as_ref();
        let goals = if naval {
            let (_, sea, strongest) = v.npc_naval_objective()?;
            vec![(sea, strongest)]
        } else {
            camps
                .iter()
                .map(|&p| {
                    let resistance = 6 + self
                        .observations
                        .iter()
                        .filter(|s| {
                            s.age <= 2
                                && s.side == PlayerKind::Barbarian
                                && v.distance(s.plot, p) <= 3
                        })
                        .map(|s| homeland::strength(v, s))
                        .sum::<i32>();
                    (p, resistance)
                })
                .collect()
        };
        if goals.is_empty() {
            return None;
        }
        let origins: Vec<_> = if let Some(team) = active {
            vec![(team.goal, team.strength(v))]
        } else {
            v.cities_in_slot_order()
                .map(|(_, c)| {
                    let army = v
                        .owned_units()
                        .filter(|(_, u)| v.distance(c.plot, u.plot) <= 10)
                        .map(|(_, u)| power(v, u))
                        .sum();
                    (c.plot, army)
                })
                .collect()
        };
        let value = if naval { 100 } else { 50 * camps.len() as i32 };
        let mut best: Option<Bid> = None;
        // OperationEvaluator iterates the target list first. Equal Q8
        // expected values replace the incumbent, including negative bids.
        for (goal, resistance) in goals {
            let area = (!naval).then(|| v.npc_area(goal));
            for &(rally, army) in &origins {
                let distance = v.distance(rally, goal);
                if distance == 0
                    || area.as_ref().is_some_and(|a| {
                        !a.contains(rally.index())
                            || distance > 25 && v.npc_region(rally) != v.npc_region(goal)
                    })
                {
                    continue;
                }
                let advantage = army - resistance;
                let odds = ((advantage as f32 + 1.) * 0.5).min(0.9)
                    * 0.97f32.powf(((-advantage).max(0) + (distance * 3 / 4) as i32) as f32);
                if (naval || odds > 0.5)
                    && best.is_none_or(|b| (odds * 256.) as i32 >= (b.odds * 256.) as i32)
                {
                    best = Some(Bid {
                        rally,
                        goal,
                        odds,
                        value,
                    });
                }
            }
        }
        best
    }

    // Military::UpdateOps sets backups even if a different operation
    // wins the one self-start this turn.
    pub(in crate::npc) fn start_patrol(
        &mut self,
        v: &PlayerView<'_>,
        city_odds: Option<f32>,
    ) -> bool {
        if v.player().kind != PlayerKind::CityState {
            return false;
        }
        let mut winner = None;
        for naval in [false, true] {
            let bid = self.patrol_bid(v, naval);
            if let Some(team) = &mut self.patrols[naval as usize] {
                team.backup = bid.map(|b| b.goal);
            } else if let Some(bid) = bid
                && winner.is_none()
                && city_odds.is_none_or(|odds| !naval && bid.odds > odds)
            {
                winner = Some((naval, bid));
            }
        }
        let Some((naval, bid)) = winner else {
            return false;
        };
        self.patrols[naval as usize] = Some(Patrol {
            slot: self.controllers.create(),
            rally: bid.rally,
            goal: bid.goal,
            value: bid.value,
            members: vec![],
            request: None,
            wait: 0,
            updated: None,
            backup: None,
            deployed: false,
            attacking: false,
            pursuit: false,
            orders: vec![],
        });
        true
    }
}

impl Patrol {
    fn strength(&self, v: &PlayerView<'_>) -> i32 {
        self.members
            .iter()
            .filter_map(|&id| v.own_unit(id))
            .map(|u| power(v, u))
            .sum()
    }

    fn recruit(
        &mut self,
        seat: &mut MinorSeat,
        v: &PlayerView<'_>,
        naval: bool,
        resistance: i32,
    ) -> bool {
        let domain = if naval { Domain::Sea } else { Domain::Land };
        let melee = |kind| {
            let d = v.rules().unit(kind);
            if naval {
                d.promotion_class == UnitClass::NavalMelee
            } else {
                crate::npc::land_melee(d)
            }
        };
        let unit = |id| v.own_unit(id).unwrap();
        let ranged = |id| {
            let d = v.rules().unit(unit(id).kind);
            d.ranged > 0 || d.bombard > 0
        };
        let mut choices: Vec<_> =
            v.units_in_slot_order()
                .filter_map(|(id, u)| {
                    let d = v.rules().unit(u.kind);
                    (d.domain == domain
                        && d.is_combat()
                        && !d.flags.explorer
                        && !v.player().unit_obsolete(d)
                        && seat.activation.available(id)
                        && !self.members.contains(&id)
                        && !seat.defense_reserved(v, id)
                        && (!self.attacking || v.distance(u.plot, self.goal) <= 8)
                        && seat.controllers.refit_owner(id).is_none()
                        && !seat.operations.iter().any(
                            |op| matches!(op,NpcOperation::Assault(f) if f.units.contains(&id)),
                        ))
                    .then_some(id)
                })
                .collect();
        choices.sort_by_key(|&id| v.distance(self.rally, unit(id).plot));
        // Simple Early Attack Force fills UNITAI_COMBAT before UNITTYPE_MELEE.
        if !naval && self.members.is_empty() && !choices.is_empty() {
            self.members.push(choices.remove(0));
        }
        if !self.members.iter().any(|&id| melee(unit(id).kind))
            && let Some(i) = choices.iter().position(|&id| melee(unit(id).kind))
        {
            self.members.push(choices.remove(i));
        }
        let mut strength = self.strength(v);
        let bonus = if !self.deployed {
            0
        } else if naval {
            3 * i32::from(v.player().highest_melee_strength)
        } else {
            i32::from(v.player().highest_melee_strength) / 2
        };
        let cap = !naval && self.members.iter().filter(|&&id| ranged(id)).count() >= 3;
        for id in choices {
            if strength >= resistance + bonus || !naval && self.members.len() >= 10 {
                break;
            }
            if cap && ranged(id) {
                continue;
            }
            self.members.push(id);
            strength += power(v, unit(id));
        }
        seat.standing.release(&self.members);
        if self.members.iter().any(|&id| melee(unit(id).kind)) {
            self.request = None;
            self.deployed = true;
        } else if !naval && !self.deployed {
            if let Some(k) = self.request {
                if seat.development.working(self.slot, k) {
                    self.wait = 0;
                } else if self.wait >= 5 {
                    return false;
                } else {
                    self.wait += 1;
                }
            }
            let Some((_, city)) = v.owned_cities().next() else {
                return false;
            };
            let military = Military::assess(
                v,
                city,
                &seat.observations,
                seat.activation.efficiency_techs,
            );
            let Some(kind) = military.reinforcement(v, PlayerId::NONE, self.request, |k| {
                melee(k).then_some(false)
            }) else {
                return false;
            };
            if self.request != Some(kind) {
                self.request = Some(kind);
                self.wait = 0;
                seat.development.assaults.push(Request {
                    slot: self.slot,
                    kind,
                    bid: self.value * 256,
                    airstrike: None,
                });
            }
        }
        true
    }

    fn update(
        &mut self,
        seat: &mut MinorSeat,
        v: &PlayerView<'_>,
        targets: &Targets,
        naval: bool,
    ) -> bool {
        self.updated = Some(v.turn());
        self.members.retain(|&id| {
            v.own_unit(id).is_some()
                && !seat.defense_reserved(v, id)
                && !seat
                    .operations
                    .iter()
                    .any(|op| matches!(op,NpcOperation::Assault(f) if f.units.contains(&id)))
        });
        let resistance = seat
            .city_targets
            .local_resistance(v, self.goal, &seat.observations);
        if naval {
            self.value = 100 * v.player().era as i32;
        } else {
            let invalid = !seat.city_targets.camps.contains(&self.goal);
            let weak = self.deployed && self.strength(v) < resistance;
            if invalid || weak {
                if let Some(backup) = self.backup.take() {
                    self.goal = backup;
                    self.attacking = false;
                } else if invalid
                    || self.strength(v)
                        < resistance - 2 * i32::from(v.player().highest_melee_strength)
                {
                    return false;
                }
            }
        }
        let old = self.members.len();
        if !self.recruit(seat, v, naval, resistance) {
            return false;
        }
        if !self.deployed {
            return true;
        }
        if naval {
            let enemy = targets
                .enemies
                .iter()
                .filter(|e| {
                    let d = v.rules().unit(e.kind);
                    v.remembered_plot(e.plot)
                        .is_some_and(|m| m.terrain.is_water())
                        && (d.is_combat()
                            || v.visible_occupation_target(e.id).is_some()
                            || d.on_primary_layer() && !d.flags.is_trader)
                })
                .min_by_key(|e| v.distance(self.goal, e.plot));
            self.pursuit = enemy.is_some();
            if let Some(e) = enemy {
                self.rally = e.plot;
                self.goal = e.plot;
            }
        }
        let radius = if naval { 3 } else { 2 };
        let established = if old == 0 { self.members.len() } else { old };
        let mut flock = Vec::new();
        let near = |id, goal| {
            v.own_unit(id)
                .is_some_and(|u| v.distance(u.plot, goal) <= radius)
        };
        for &id in &self.members[..established] {
            if near(id, self.rally) {
                flock.push(id);
            }
        }
        let mut i = 0;
        while i < flock.len() {
            let p = v.own_unit(flock[i]).unwrap().plot;
            for &id in &self.members[..established] {
                if near(id, p) && !flock.contains(&id) {
                    flock.push(id);
                }
            }
            i += 1;
        }
        if !naval && !self.attacking && flock.len() * 2 > established {
            self.attacking = true;
        }
        self.orders
            .extend(self.members.iter().copied().map(Step::Protect));
        if !naval {
            self.orders.push(Step::Nearby);
        }
        if !naval || self.pursuit {
            self.orders
                .extend(self.members.iter().copied().map(Step::Move));
        }
        if naval || self.attacking {
            self.orders
                .extend(self.members.iter().copied().map(Step::Attack));
        }
        if naval {
            self.orders
                .extend(self.members.iter().copied().map(Step::Explore));
        }
        self.orders.reverse();
        true
    }
}

impl MinorSeat {
    pub(in crate::npc) fn patrol(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
        naval: bool,
    ) -> Option<Command> {
        let index = naval as usize;
        let mut team = self.patrols[index].take()?;
        targets.observe(v);
        if team.updated != Some(v.turn()) && !team.update(self, v, targets, naval) {
            self.review_training(v);
            return None;
        }
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let order = self.patrol_order(v, targets, &mut q, &mut team, naval);
        *scratch = q.into_scratch(None);
        self.patrols[index] = Some(team);
        self.review_training(v);
        order
    }

    fn patrol_order(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
        team: &mut Patrol,
        naval: bool,
    ) -> Option<Command> {
        if let Some(order) = self.fire(v, targets, q) {
            return Some(order);
        }
        while let Some(step) = team.orders.pop() {
            let id = match step {
                Step::Nearby => {
                    if let Some(order) = self.team_volley(v, targets, q, &team.members, false, None)
                    {
                        return Some(order);
                    }
                    continue;
                }
                Step::Move(id) | Step::Protect(id) | Step::Attack(id) | Step::Explore(id) => id,
            };
            let Some(u) = v.own_unit(id) else { continue };
            if u.movement.is_zero() || !self.activation.available(id) {
                continue;
            }
            let def = v.rules().unit(u.kind);
            match step {
                Step::Protect(_) => {
                    let threshold = if naval { 60 } else { 50 };
                    if def.bombard == 0
                        && (Unit::MAX_HP - u.hp >= threshold
                            || protection::endangered(v, targets, u, q))
                        && let Some(cmd) = self.activation.evacuate(
                            v,
                            u,
                            team.goal,
                            &self.operations,
                            q,
                            &mut targets.influence,
                        )
                    {
                        return Some(cmd);
                    }
                }
                Step::Attack(_) if naval => {
                    let plans = &self.activation.battle.plans;
                    if let Some(target) = plans.naval_target(id, def.range > 0)
                        && let Some(cmd) =
                            self.team_volley(v, targets, q, &team.members, false, Some(target))
                    {
                        return Some(cmd);
                    }
                }
                Step::Attack(_) => {
                    let goal = team.goal;
                    if let Some(target) = v.visible_field_target(goal)
                        && let Some(cmd) =
                            self.team_volley(v, targets, q, &team.members, false, Some(target))
                    {
                        return Some(cmd);
                    }
                    self.activation.done.push(id);
                    if u.plot != goal
                        && v.can_queue_move_to(id, goal)
                        && q.ordered(id, goal, MovementPolicy::PREVIEW).is_some()
                    {
                        self.activation.queue(PendingStep::FinishMoves(id));
                        return Some(Command::Movement(MovementOrder::AttackMove {
                            unit: id,
                            destination: goal,
                        }));
                    }
                    if v.can_finish_moves(id) {
                        return Some(Command::Movement(MovementOrder::FinishMoves { unit: id }));
                    }
                }
                Step::Explore(_) => {
                    self.activation.done.push(id);
                    let danger = targets.influence.get(q);
                    if let Some(destination) = exploration::destination(
                        v,
                        u,
                        q,
                        &mut self.routes,
                        &Default::default(),
                        danger,
                    ) && v.can_queue_move_to(id, destination)
                    {
                        return Some(Command::Movement(MovementOrder::MoveTo {
                            unit: id,
                            destination,
                        }));
                    }
                }
                Step::Move(_) => {
                    let goal = if naval || team.attacking {
                        team.goal
                    } else {
                        team.rally
                    };
                    let radius = if naval { 3 } else { 2 };
                    if v.distance(u.plot, goal) <= radius {
                        continue;
                    }
                    let region = v.npc_region(goal);
                    let station = if q.observed_stop(id, goal).is_some() {
                        goal
                    } else {
                        v.ring(goal, 1)
                            .filter(|&p| q.observed_stop(id, p).is_some())
                            .min_by_key(|&p| {
                                (
                                    region != 0 && v.npc_region(p) != region,
                                    v.distance(u.plot, p),
                                )
                            })
                            .unwrap_or(goal)
                    };
                    if let Some(path) = q.ordered(id, station, MovementPolicy::PREVIEW)
                        && let Some(cmd) = movement(v, u, path)
                    {
                        return Some(cmd);
                    }
                }
                Step::Nearby => unreachable!(),
            }
        }
        None
    }
}
