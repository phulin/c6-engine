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
    pub(in crate::npc) value: i32,
    pub(in crate::npc) members: Vec<UnitId>,
    pub(in crate::npc) request: Option<UnitKind>,
    wait: u8,
    updated: Option<u32>,
    stage: Stage,
    detached: Vec<UnitId>,
    orders: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Stage {
    Recruit,
    March,
    Attack,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Step {
    Nearby,
    Move(UnitId),
    Approach(UnitId),
    Position(UnitId),
    Ranged(UnitId),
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
            stage: Stage::Recruit,
            detached: Vec::new(),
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
        let mut choices = Vec::new();
        let mut offers = Vec::new();
        for (id, u) in v.units_in_slot_order() {
            let d = v.rules().unit(u.kind);
            if (d.domain != domain && (naval || d.promotion_class != UnitClass::AirBomber))
                || !d.is_combat()
                || d.flags.explorer
                || v.player().unit_obsolete(d)
                || !seat.activation.available(id)
                || self.members.contains(&id)
                || seat.defense_reserved(v, id)
                || self.stage == Stage::Attack && v.distance(u.plot, self.goal) > 8
            {
                continue;
            }
            let held = seat
                .operations
                .iter()
                .find_map(|op| match op {
                    NpcOperation::Assault(f) if f.units.contains(&id) => {
                        Some((f.locked(), f.proposal.value_q8 >> 8))
                    }
                    _ => None,
                })
                .or_else(|| seat.controllers.refit_owner(id).map(|_| (false, 0)));
            match held {
                None => choices.push(id),
                Some((false, value)) if !naval && self.value > value && u.escort.is_none() => {
                    offers.push(id)
                }
                _ => {}
            }
        }
        let distance = |&id: &UnitId| v.distance(self.rally, unit(id).plot);
        choices.sort_by_key(distance);
        offers.sort_by_key(distance);
        choices.extend(offers);
        // Simple Early Attack Force fills UNITAI_COMBAT before UNITTYPE_MELEE.
        if !naval && self.members.is_empty() && !choices.is_empty() {
            self.members.push(choices.remove(0));
        }
        if !self.members.iter().any(|&id| melee(unit(id).kind))
            && let Some(i) = choices.iter().position(|&id| melee(unit(id).kind))
        {
            self.members.push(choices.remove(i));
        }
        if !self.members.iter().any(|&id| melee(unit(id).kind)) {
            choices.clear();
        }
        let mut strength = self.strength(v);
        let bonus = if self.stage == Stage::Recruit {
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
        seat.controllers
            .refitting
            .retain(|(_, id)| !self.members.contains(id));
        for op in &mut seat.operations {
            if let NpcOperation::Assault(f) = op {
                f.units.retain(|id| !self.members.contains(id));
            }
        }
        if self.members.iter().any(|&id| melee(unit(id).kind)) {
            self.request = None;
            if self.stage == Stage::Recruit {
                self.stage = Stage::March;
            }
        } else if !naval && self.stage == Stage::Recruit {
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
        let mut resistance = seat
            .city_targets
            .local_resistance(v, self.goal, &seat.observations);
        if naval {
            self.value = 100 * v.player().era as i32;
        } else {
            let invalid = !seat.city_targets.camps.contains(&self.goal);
            let weak = self.stage == Stage::March && self.strength(v) < resistance;
            if invalid || weak {
                if let Some(backup) = self.backup.take() {
                    self.goal = backup;
                    self.stage = if self.stage == Stage::Recruit {
                        Stage::Recruit
                    } else {
                        Stage::March
                    };
                    self.detached.clear();
                    resistance =
                        seat.city_targets
                            .local_resistance(v, self.goal, &seat.observations);
                } else if invalid
                    || self.strength(v)
                        < resistance - 2 * i32::from(v.player().highest_melee_strength)
                {
                    return false;
                }
            }
        }
        if !naval {
            let rally = crate::npc::staging::advance(v, self.rally, self.goal, &self.members, None);
            if self.rally != rally {
                self.detached.clear();
                self.rally = rally;
            }
        }
        let old = self.members.len();
        if !self.recruit(seat, v, naval, resistance) {
            return false;
        }
        let mut pursue = false;
        if naval && self.stage != Stage::Recruit {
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
            pursue = enemy.is_some();
            if let Some(e) = enemy {
                self.rally = e.plot;
                self.goal = e.plot;
            }
        }
        let march = self.stage != Stage::Recruit;
        let arrived = self.stage != Stage::Attack
            && (!naval || pursue)
            && crate::npc::staging::position(
                v,
                &self.members,
                &mut self.detached,
                old,
                true,
                if naval { 3 } else { 2 },
                [(
                    if naval { Domain::Sea } else { Domain::Land },
                    Some(self.rally),
                )],
                march.then_some((&seat.activation, self.goal)),
            );
        if !naval && march && arrived {
            self.stage = Stage::Attack;
        }
        if !naval {
            self.orders.push(Step::Nearby);
        }
        if !arrived && self.stage != Stage::Attack && (!naval || pursue) {
            let goal = if march { self.goal } else { self.rally };
            let mut order = self.members.clone();
            order.sort_by_key(|&id| v.distance(v.own_unit(id).unwrap().plot, goal));
            self.orders.extend(order.into_iter().map(Step::Move));
        }
        if self.stage == Stage::Attack {
            for phase in [Step::Approach, Step::Position, Step::Ranged] {
                self.orders.extend(self.members.iter().copied().map(phase));
            }
        }
        if naval && march || self.stage == Stage::Attack {
            self.orders
                .extend(self.members.iter().copied().map(Step::Attack));
        }
        if naval && march {
            self.orders.extend(
                v.player()
                    .units_in_slot_order()
                    .filter(|id| self.members.contains(id))
                    .map(Step::Explore),
            );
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
        if team.updated != Some(v.turn()) {
            let previous = team.members.clone();
            if !team.update(self, v, targets, naval) {
                self.review_training(v);
                return None;
            }
            let mut q = v.spatial_queries(std::mem::take(scratch));
            self.prepare_patrol_protection(
                v,
                targets,
                &mut q,
                naval,
                team.goal,
                &team.members,
                &previous,
            );
            *scratch = q.into_scratch(None);
        }
        self.patrols[index] = Some(team);
        self.review_training(v);
        if let Some(cmd) = self.protect_operations(v, targets, scratch) {
            return Some(cmd);
        }
        let mut team = self.patrols[index].take()?;
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let order = self.patrol_order(v, targets, &mut q, &mut team, naval);
        *scratch = q.into_scratch(None);
        self.patrols[index] = Some(team);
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
                Step::Approach(id)
                | Step::Position(id)
                | Step::Ranged(id)
                | Step::Move(id)
                | Step::Attack(id)
                | Step::Explore(id) => id,
            };
            let Some(u) = v.own_unit(id) else { continue };
            if u.movement.is_zero() || !team.members.contains(&id) || !self.activation.available(id)
            {
                continue;
            }
            let def = v.rules().unit(u.kind);
            match step {
                Step::Attack(_) if naval => {
                    let plans = &self.activation.battle.plans;
                    if let Some(target) = plans.naval_target(id, def.range > 0)
                        && let Some(cmd) =
                            self.team_volley(v, targets, q, &team.members, false, Some(target))
                    {
                        return Some(cmd);
                    }
                }
                Step::Approach(_) => {
                    let range = u32::from(def.range).max(1);
                    if v.distance(u.plot, team.goal) > range {
                        let plans = &self.activation.battle.plans;
                        let destination = plans
                            .ring(v, u, team.goal, range, false, 2)
                            .unwrap_or(team.goal);
                        if v.can_queue_move_to(id, destination) {
                            return Some(Command::Movement(MovementOrder::AttackMove {
                                unit: id,
                                destination,
                            }));
                        }
                    } else if u.plot == team.goal && v.clan_options(id).is_some() {
                        return Some(Command::Combat(CombatOrder::DisperseClan { unit: id }));
                    }
                }
                Step::Position(_) => {
                    if let Some(destination) =
                        self.activation.battle.plans.camp_position(u, team.goal)
                        && v.can_queue_move_to(id, destination)
                    {
                        return Some(Command::Movement(MovementOrder::MoveTo {
                            unit: id,
                            destination,
                        }));
                    }
                }
                Step::Ranged(_) => {
                    let plot = team.goal;
                    if def.range == 0 || v.visible_field_target(plot).is_none() {
                        continue;
                    }
                    self.activation.done.push(id);
                    let mode = if def.bombard > 0 {
                        AttackMode::Bombard
                    } else {
                        AttackMode::Ranged
                    };
                    if v.can_attack(id, mode, plot) {
                        self.activation.queue(PendingStep::FinishMoves(id));
                        return Some(Command::Combat(CombatOrder::Attack {
                            attacker: id,
                            mode,
                            plot,
                        }));
                    }
                    if v.can_finish_moves(id) {
                        return Some(Command::Movement(MovementOrder::FinishMoves { unit: id }));
                    }
                }
                Step::Attack(_) => {
                    let goal = team.goal;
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
                    let goal = if team.stage != Stage::Recruit {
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
                    if def.flags.paradrop
                        && u.escort.is_none()
                        && !self.activation.stops(id).is_empty()
                        && !q.planner_can_reach(id, goal, 2, radius, true)
                    {
                        self.activation.done.push(id);
                        if let Some(to) = v
                            .iter_paradrop_targets(id)
                            .min_by_key(|&p| v.distance(p, station))
                        {
                            return Some(Command::Movement(MovementOrder::Paradrop {
                                unit: id,
                                to,
                            }));
                        }
                        continue;
                    }
                    let policy = if def.domain == Domain::Land
                        && !v
                            .formation_members(id)
                            .into_iter()
                            .flatten()
                            .filter_map(|m| v.own_unit(m))
                            .any(|u| {
                                v.rules().unit(u.kind).formation == c6_rules::FormationClass::Naval
                            }) {
                        MovementPolicy::KNOWN.avoiding_water(targets.influence.get(q))
                    } else {
                        MovementPolicy::KNOWN
                    };
                    if let Some(path) = self.routes.ordered(v, q, u, station, policy)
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
