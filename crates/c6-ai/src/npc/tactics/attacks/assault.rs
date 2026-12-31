//! Expedition support, encirclement and the ranged attack after a siege.
//! Coverage uses live terrain and the operation's own units only.
use super::*;

pub(super) fn objective(
    order: Option<&TacticalOrder<'_>>,
    u: &Unit,
    v: &PlayerView<'_>,
) -> Option<PlotId> {
    match order? {
        CityAssault(f) if f.stage == crate::npc::AssaultStage::Attack => Some(f.proposal.plot),
        FreeCityAssault {
            target_plot,
            at_target: true,
            ..
        } => Some(*target_plot),
        RaidCity {
            target_plot, phase, ..
        } if phase.attacks_city(u.tribe.and_then(|i| v.own_tribe(i))) => Some(*target_plot),
        _ => None,
    }
}

fn siege<'a>(order: &TacticalOrder<'a>) -> Option<(PlotId, &'a [UnitId])> {
    match order {
        CityAssault(f) if f.locked() => Some((f.proposal.plot, &f.units)),
        FreeCityAssault {
            target_plot,
            units,
            at_target: true,
            ..
        } => Some((*target_plot, *units)),
        RaidCity {
            phase: RaidPhase::Siege,
            target_plot,
            units,
            ..
        } => Some((*target_plot, *units)),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Task {
    Support(UnitId),
    Surround,
    Position,
    Volley,
    Fire(UnitId),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Deployment {
    initialized: bool,
    pending: Vec<(Mission, Task)>,
    stations: Vec<(UnitId, PlotId)>,
    cursor: usize,
    moved: bool,
    last: Option<(UnitId, PlotId)>,
}

impl Deployment {
    pub(super) fn next(
        &mut self,
        plans: &Plans,
        v: &PlayerView<'_>,
        ops: &[NpcOperation],
        q: &mut SpatialQueries<'_>,
        tribe: Option<c6_core::TribeId>,
        processed: &mut Vec<UnitId>,
        mission: Option<Mission>,
    ) -> Option<Command> {
        if !self.initialized {
            self.initialized = true;
            for op in TacticalOrder::groups(v, ops).rev() {
                if matches!(op, RaidCity { tribe: id, .. } if Some(id) != tribe) {
                    continue;
                }
                let Some(idx) = op.key() else { continue };
                if matches!(op, CityAssault(_) | FreeCityAssault { .. }) && Some(idx) != mission {
                    continue;
                }
                let Some((goal, members)) = siege(&op) else {
                    continue;
                };
                if !members.iter().any(|&id| v.own_unit(id).is_some()) {
                    continue;
                }
                let Some(site) = v.assault_site(goal) else {
                    continue;
                };
                // Control::GetMyUnits walks player slots even if the
                // raid's recruitment order differs.
                let members = v
                    .player()
                    .units_in_slot_order()
                    .filter(|id| members.contains(id))
                    .collect::<Vec<_>>();
                self.pending.push((idx, Task::Volley));
                self.pending.push((idx, Task::Surround));
                if site.siege_approach {
                    self.pending.extend(
                        members
                            .iter()
                            .rev()
                            .copied()
                            .filter(|&id| {
                                v.own_unit(id).is_some_and(|u| {
                                    let flags = v.rules().unit(u.kind).flags;
                                    flags.ram || flags.siege_tower
                                })
                            })
                            .map(|id| (idx, Task::Support(id))),
                    );
                }
            }
        }
        while let Some((idx, task)) = self.pending.pop() {
            let Some((goal, members)) = TacticalOrder::for_mission(v, ops, idx)
                .as_ref()
                .and_then(siege)
            else {
                continue;
            };
            let Some(site) = v.assault_site(goal) else {
                continue;
            };
            // A reporting ship can remain on the raid roster while the
            // scout operation temporarily owns its commands.
            let assigned = |id: &UnitId| {
                (matches!(task, Task::Fire(_))
                    || !matches!(idx, Mission::Assault(..)) && task != Task::Position
                    || !processed.contains(id))
                    && TacticalOrder::for_unit(v, ops, *id).and_then(|o| o.key()) == Some(idx)
            };
            let id = match task {
                Task::Surround => {
                    if v.visible_siege(goal) != Some(true)
                        && let Some(ring) = Ring::new(v, goal)
                    {
                        let active = v
                            .player()
                            .units_in_slot_order()
                            .filter(assigned)
                            .collect::<Vec<_>>();
                        self.stations = ring.assign(v, plans, &active);
                        self.cursor = 0;
                        self.moved = false;
                        self.last = None;
                        self.pending.push((idx, Task::Position));
                    }
                    continue;
                }
                Task::Position => {
                    // A station occupied by another assigned member waits
                    // for the next sweep. Repeat only after actual movement.
                    if let Some((id, from)) = self.last.take() {
                        self.moved |= v.own_unit(id).is_some_and(|u| u.plot != from);
                    }
                    if self.cursor == self.stations.len() {
                        if !self.moved {
                            continue;
                        }
                        self.cursor = 0;
                        self.moved = false;
                    }
                    let (id, p) = self.stations[self.cursor];
                    self.cursor += 1;
                    self.pending.push((idx, Task::Position));
                    if self.stations.iter().any(|(other, _)| {
                        assigned(other) && v.own_unit(*other).is_some_and(|u| u.plot == p)
                    }) {
                        continue;
                    }
                    id
                }
                Task::Volley => {
                    if v.visible_siege(goal) == Some(true) {
                        let first = self.pending.len();
                        self.pending.extend(
                            v.player()
                                .units_in_slot_order()
                                .filter(|id| members.contains(id))
                                .map(|id| (idx, Task::Fire(id))),
                        );
                        self.pending[first..].reverse();
                    }
                    continue;
                }
                Task::Support(id) | Task::Fire(id) => id,
            };
            let Some(u) = v
                .own_unit(id)
                .filter(|u| assigned(&id) && members.contains(&id) && !u.movement.is_zero())
            else {
                continue;
            };
            let to = match task {
                Task::Fire(_) => {
                    if let Some(mode) = [AttackMode::Bombard, AttackMode::Ranged]
                        .into_iter()
                        .find(|&mode| v.can_attack(id, mode, goal))
                    {
                        if !processed.contains(&id) {
                            processed.push(id);
                        }
                        return Some(Command::Combat(CombatOrder::Attack {
                            attacker: id,
                            plot: goal,
                            mode,
                        }));
                    }
                    continue;
                }
                Task::Support(_) => {
                    if !site.siege_approach || v.distance(u.plot, goal) <= 1 {
                        continue;
                    }
                    let Some(stop) = plans.ring(v, u, goal, 1, false, 1) else {
                        continue;
                    };
                    stop
                }
                Task::Position => self.stations[self.cursor - 1].1,
                Task::Surround | Task::Volley => unreachable!(),
            };
            // The planner proposes a destination. The live formation
            // still needs a legal route after all preceding commands.
            if q.reach(id, 2).iter().any(|a| a.can_stop && a.plot == to)
                && let Some(path) = q.take_path_to(id, to)
                && let Some(cmd) = super::super::movement(v, u, path)
            {
                if task == Task::Position {
                    processed.push(id);
                    self.last = Some((id, u.plot));
                }
                return Some(cmd);
            }
        }
        None
    }
}

struct Ring {
    plots: [PlotId; 6],
    domain: [Option<Domain>; 6],
    control: [u8; 6],
}

impl Ring {
    fn new(v: &PlayerView<'_>, goal: PlotId) -> Option<Self> {
        let ring = v.npc_siege_ring(goal)?;
        Some(Self {
            plots: v.neighbors(goal),
            domain: ring.map(|s| s.map(|(domain, _)| domain)),
            control: ring.map(|s| s.map_or(0, |(_, mask)| mask)),
        })
    }

    fn assign(
        &self,
        v: &PlayerView<'_>,
        plans: &Plans,
        members: &[UnitId],
    ) -> Vec<(UnitId, PlotId)> {
        let mut troops = Vec::new();
        for &id in members {
            let Some(u) = v.own_unit(id) else { continue };
            let def = v.rules().unit(u.kind);
            if u.movement.is_zero() || def.bombard > 0 || plans.stops(id).is_empty() {
                continue;
            }
            let mut arrival = [None; 6];
            let start = self.plots.iter().position(|&p| p == u.plot);
            for step in plans.stops(id) {
                if let Some(i) = self.plots.iter().position(|&p| p == step.plot)
                    && self.domain[i] == Some(def.domain)
                    && arrival[i].is_none()
                {
                    arrival[i] = Some((step.turn == 0, !step.remaining.is_zero()));
                }
            }
            if start.is_none() && arrival.iter().all(Option::is_none) {
                continue;
            }
            let coverage = if v.exerts_control(id) {
                self.control
            } else {
                std::array::from_fn(|i| 1 << i)
            };
            troops.push(Troop {
                id,
                coverage,
                arrival,
                start,
            })
        }
        let positions = placements(&troops, self.plots.map(|p| i16::from(p.is_none())));
        positions
            .into_iter()
            .enumerate()
            .filter_map(|(i, idx)| {
                let t = troops.get(idx?)?;
                Some((t.id, self.plots[i]))
            })
            .collect()
    }
}

struct Troop {
    id: UnitId,
    coverage: [u8; 6],
    // Can arrive now and will have moves remaining on arrival.
    arrival: [Option<(bool, bool)>; 6],
    start: Option<usize>,
}

impl Troop {
    fn count(&self, n: &mut [i16; 6], i: usize, delta: i16) {
        for (j, total) in n.iter_mut().enumerate() {
            if self.coverage[i] & (1 << j) != 0 {
                *total += delta;
            }
        }
    }
    fn profit(&self, n: &mut [i16; 6], i: usize, old: Option<usize>, incumbent: bool) -> i32 {
        let Some((now, left)) = self.arrival[i] else {
            return 0;
        };
        if let Some(prev) = old {
            self.count(n, prev, -1)
        }
        let mut gaps = n.iter().filter(|&&count| count == 0).count();
        if !incumbent && gaps == 0 {
            return 0;
        }
        let mut score = 0;
        let mut essential = incumbent && gaps == 0;
        for (j, &count) in n.iter().enumerate() {
            if self.coverage[i] & (1 << j) == 0 {
                continue;
            }
            score += 1 + i32::from(count == i16::from(incumbent));
            if incumbent {
                essential &= count == 1;
            } else if count == 0 {
                gaps -= 1;
            }
        }
        // The fully covered early return above intentionally skips this restore.
        if let Some(prev) = old {
            self.count(n, prev, 1);
        }
        score * (1 + i32::from(now) + i32::from(left))
            + 100 * i32::from(essential || (!incumbent && now && gaps == 0))
    }
}

// XP2 runs three passes over six directions. A change competes on
// marginal coverage, including all earlier assignments in the same pass.
fn placements(troops: &[Troop], mut counts: [i16; 6]) -> [Option<usize>; 6] {
    let mut slots = [None; 6];
    // Setup records every unit, even two layers sharing a single station.
    let mut assigned: Vec<_> = troops.iter().map(|t| t.start).collect();
    for (idx, t) in troops.iter().enumerate() {
        if let Some(i) = t.start {
            slots[i] = Some(idx);
            if matches!(t.arrival[i], Some((true, _))) {
                t.count(&mut counts, i, 1);
            }
        }
    }
    for _ in 0..3 {
        let mut changed = false;
        for i in 0..6 {
            let mut best = None;
            let mut max = 0;
            for (idx, t) in troops.iter().enumerate() {
                let old = assigned[idx];
                let profit = if let Some(j) = old.filter(|&j| j != i) {
                    let bid = t.profit(&mut counts, i, old, slots[i] == Some(idx));
                    bid - t.profit(&mut counts, j, None, slots[j] == Some(idx))
                } else {
                    t.profit(&mut counts, i, None, slots[i] == Some(idx))
                };
                if profit > max {
                    best = Some((idx, old));
                    max = profit;
                }
            }
            let Some((idx, old)) = best else { continue };
            if old == Some(i) {
                continue;
            }
            let t = &troops[idx];
            if let Some(j) = old
                && slots[j] == Some(idx)
            {
                if matches!(t.arrival[j], Some((true, _))) {
                    t.count(&mut counts, j, -1);
                }
                slots[j] = None;
            }
            if matches!(t.arrival[i], Some((true, _))) {
                t.count(&mut counts, i, 1);
            }
            if let Some(displaced) = slots[i] {
                assigned[displaced] = None;
            }
            assigned[idx] = Some(i);
            slots[i] = Some(idx);
            changed = true;
        }
        if !changed {
            break;
        }
    }
    slots
}
