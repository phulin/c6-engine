//! City states have one land and one naval objective independent of war.
use super::*;
use crate::npc::NpcOperation;
use c6_sim::movement::search::MovementPolicy;
use c6_sim::state::PlayerKind;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Patrol {
    rally: PlotId,
    goal: PlotId,
    pub(in crate::npc) members: Vec<UnitId>,
    updated: u32,
    deployed: bool,
    pursuit: bool,
    destinations: Vec<PlotId>,
}

fn power(v: &PlayerView<'_>, id: UnitId) -> i32 {
    [AttackMode::Melee, AttackMode::Ranged]
        .into_iter()
        .filter_map(|a| v.observed_weapon(id, a))
        .max()
        .unwrap_or(0)
}

impl MinorSeat {
    fn camp_objective(&self, v: &PlayerView<'_>) -> Option<(PlotId, PlotId, i32)> {
        let camps = v
            .player()
            .discovered
            .iter_ones()
            .map(|i| PlotId::new(i as u32))
            .filter(|&p| v.remembered_plot(p).is_some_and(|m| m.has_camp()))
            .collect::<Vec<_>>();
        if camps.is_empty() {
            return None;
        }
        let mut best = None;
        let mut score = 0;
        for (_, city) in v.cities_in_slot_order() {
            let origin = city.plot;
            let area = v.npc_area(origin);
            let army: i32 = v
                .owned_units()
                .filter(|(_, u)| v.distance(origin, u.plot) <= 10)
                .map(|(id, _)| power(v, id))
                .sum();
            for &goal in &camps {
                let distance = v.distance(origin, goal);
                if !area.contains(goal.index())
                    || distance == 0
                    || distance > 25 && v.npc_region(origin) != v.npc_region(goal)
                {
                    continue;
                }
                let resistance = 6 + self
                    .observations
                    .iter()
                    .filter(|s| {
                        s.age <= 2
                            && s.side == PlayerKind::Barbarian
                            && v.distance(s.plot, goal) <= 3
                    })
                    .map(|s| crate::npc::homeland::strength(v, s))
                    .sum::<i32>();
                // No named enemy, so OperationEvaluator uses one as base strength.
                let advantage = army - resistance;
                let odds = ((advantage as f32 + 1.) * 0.5).min(0.9)
                    * 0.97f32.powf(((-advantage).max(0) + (distance * 3 / 4) as i32) as f32);
                let value = (odds * 256.) as i64 * 50 * camps.len() as i64;
                if odds > 0.5 && value >= score {
                    best = Some((origin, goal, resistance));
                    score = value;
                }
            }
        }
        best
    }

    fn recruit_patrol_team(&mut self, v: &PlayerView<'_>, targets: &Targets, naval: bool) {
        let index = naval as usize;
        if self.patrols[index]
            .as_ref()
            .is_some_and(|t| t.updated == v.turn())
        {
            return;
        }
        let objective = if naval {
            v.npc_naval_objective()
        } else {
            self.camp_objective(v)
        };
        let Some((rally, goal, resistance)) = objective else {
            self.patrols[index] = None;
            return;
        };
        let mut team = self.patrols[index].take().unwrap_or_else(|| Patrol {
            rally,
            goal,
            members: vec![],
            updated: v.turn(),
            deployed: false,
            pursuit: false,
            destinations: vec![],
        });
        team.updated = v.turn();
        team.destinations.clear();
        // NavalChooseTarget measures from the operation's last target. Ties
        // keep the first contact in the tactical list.
        let enemy = naval
            .then(|| {
                targets
                    .enemies
                    .iter()
                    .filter(|e| {
                        v.remembered_plot(e.plot)
                            .is_some_and(|p| p.terrain.is_water())
                    })
                    .min_by_key(|e| v.distance(team.goal, e.plot))
                    .map(|e| e.plot)
            })
            .flatten();
        team.pursuit = enemy.is_some();
        team.rally = enemy.unwrap_or(rally);
        team.goal = enemy.unwrap_or(goal);
        let domain = if naval { Domain::Sea } else { Domain::Land };
        let mut choices = v
            .units_in_slot_order()
            .filter_map(|(id, u)| {
                let d = v.rules().unit(u.kind);
                let assigned = self
                    .operations
                    .iter()
                    .any(|op| matches!(op, NpcOperation::Assault(f) if f.units.contains(&id)));
                (d.domain == domain
                    && d.is_combat()
                    && !d.flags.explorer
                    && !v.player().unit_obsolete(d)
                    && self.activation.available(id)
                    && !self.defense_reserved(v, id)
                    && !assigned)
                    .then_some(id)
            })
            .collect::<Vec<_>>();
        team.members.retain(|id| choices.contains(id));
        choices.retain(|id| !team.members.contains(id));
        choices.sort_by_key(|&id| v.distance(team.rally, v.own_unit(id).unwrap().plot));
        let melee = |&id: &UnitId| {
            let d = v.rules().unit(v.own_unit(id).unwrap().kind);
            if naval {
                d.melee > 0 && d.ranged == 0 && d.bombard == 0
            } else {
                crate::npc::land_melee(d)
            }
        };
        if !team.members.iter().any(melee)
            && let Some(i) = choices.iter().position(melee)
        {
            team.members.push(choices.remove(i));
        }
        let mut strength = team.members.iter().map(|&id| power(v, id)).sum::<i32>();
        let mut ranged = team
            .members
            .iter()
            .filter(|&&id| v.rules().unit(v.own_unit(id).unwrap().kind).ranged > 0)
            .count();
        let required = resistance
            + if naval {
                3 * i32::from(v.player().highest_melee_strength)
            } else {
                i32::from(v.player().highest_melee_strength) / 2
            };
        for id in choices {
            if strength >= required || !naval && team.members.len() >= 10 {
                break;
            }
            if v.rules().unit(v.own_unit(id).unwrap().kind).ranged > 0 {
                if !naval && ranged >= 3 {
                    continue;
                }
                ranged += 1;
            }
            team.members.push(id);
            strength += power(v, id);
        }
        team.deployed = team.members.iter().any(melee) && (team.deployed || strength >= resistance);
        self.standing.release(&team.members);
        self.patrols[index] = Some(team);
    }

    pub(in crate::npc) fn patrol(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
        naval: bool,
    ) -> Option<Command> {
        if v.player().kind != PlayerKind::CityState {
            return None;
        }
        targets.observe(v);
        self.recruit_patrol_team(v, targets, naval);
        let index = naval as usize;
        let mut team = self.patrols[index].take()?;
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let cmd = self
            .fire(v, targets, &mut q)
            .or_else(|| self.team_volley(v, targets, &mut q, &team.members, false))
            .or_else(|| {
                for &id in &team.members {
                    if !self.activation.available(id) {
                        continue;
                    }
                    let Some(u) = v.own_unit(id) else {
                        continue;
                    };
                    self.activation.done.push(id);
                    if u.movement.is_zero() {
                        continue;
                    }
                    let mut goal = if team.deployed { team.goal } else { team.rally };
                    if naval && team.deployed && !team.pursuit {
                        if v.can_pillage(id) {
                            return Some(Command::Combat(CombatOrder::Pillage { unit: id }));
                        }
                        let mut pass = exploration::Exploration::default();
                        pass.forbidden = std::mem::take(&mut team.destinations);
                        let danger = targets.influence.get(&mut q);
                        let stop =
                            exploration::destination(v, u, &mut q, &mut self.routes, &pass, danger);
                        team.destinations = pass.forbidden;
                        if let Some(p) = stop {
                            team.destinations.push(p);
                            goal = p;
                        }
                    }
                    if u.plot == goal {
                        continue;
                    }
                    if v.can_queue_move_to(id, goal)
                        && q.ordered(id, goal, MovementPolicy::PREVIEW).is_some()
                    {
                        return Some(Command::Movement(MovementOrder::AttackMove {
                            unit: id,
                            destination: goal,
                        }));
                    }
                }
                None
            });
        *scratch = q.into_scratch(None);
        self.patrols[index] = Some(team);
        cmd
    }
}
