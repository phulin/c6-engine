//! Escort Worker To Camp. The trigger binds a specific pair. A guard
//! standing near a captured worker is never a replacement for its captor.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use c6_sim::state::game::BarbarianCapture;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captive {
    pub(in crate::npc) event: BarbarianCapture,
    detached: bool,
}

impl Captive {
    pub(in crate::npc) fn destination(&self, v: &PlayerView<'_>) -> Option<PlotId> {
        self.event.destination.filter(|&p| {
            v.own_unit(self.event.civilian).is_some_and(|u| u.plot != p)
                && v.own_camps().any(|site| site == p)
        })
    }
}

impl MinorSeat {
    pub(in crate::npc) fn escort_captive(
        &mut self,
        event: BarbarianCapture,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        danger: &mut Influence,
    ) -> Option<Command> {
        if !self.captives.iter().any(|c| c.event == event) {
            self.captives.push(Captive {
                event,
                detached: false,
            });
        }
        for task in self.captives.iter_mut().filter(|c| c.event == event) {
            let guard = task.event.captor;
            let charge = task.event.civilian;
            let g = v.own_unit(guard)?;
            let c = v.own_unit(charge)?;
            let linked = v.formation_members(guard)?.any(|id| id == charge);
            let Some(camp) = task.destination(v) else {
                if linked {
                    return Some(Command::Movement(MovementOrder::BreakEscort {
                        unit: charge,
                    }));
                }
                return Some(Command::Raid(c6_sim::RaidOrder::EndEscort {
                    captor: guard,
                    civilian: charge,
                }));
            };
            if !task.detached {
                // A capture can interrupt an assault while the melee unit
                // still guards a ram. Never pull it out of its operation.
                if !linked && g.escort.is_some() {
                    return Some(Command::Movement(MovementOrder::BreakEscort {
                        unit: guard,
                    }));
                }
                // This request validates both recruits, including when
                // separated. Only the nearest verifier may plan arrival.
                if [g, c]
                    .into_iter()
                    .filter(|u| !v.rules().unit(u.kind).flags.paradrop)
                    .min_by_key(|u| v.distance(u.plot, camp))
                    .is_some_and(|u| {
                        v.distance(u.plot, camp) <= 1 || q.planner_can_reach(u.id, camp, 1, 1, true)
                    })
                {
                    task.detached = true;
                    self.activation.done.retain(|&id| id != charge);
                    if linked {
                        return Some(Command::Movement(MovementOrder::BreakEscort {
                            unit: charge,
                        }));
                    }
                } else if !linked && v.can_escort(guard, charge) {
                    return Some(Command::Movement(MovementOrder::Escort { guard, charge }));
                }
            }
            // Escort Worker To Camp runs Operation Defend Units alongside
            // the march, before detaching. The endangered list is fixed at
            // activation. Remaining damage and available plunder are live.
            if linked
                && !task.detached
                && self.activation.available(guard)
                && !g.movement.is_zero()
                && v.rules().unit(g.kind).bombard == 0
            {
                if self.activation.battle.escort_endangered(guard)
                    && !c.movement.is_zero()
                    && let Some(cmd) =
                        self.activation
                            .evacuate(v, g, camp, &self.operations, q, danger)
                {
                    if self.activation.available(charge) {
                        self.activation.done.push(charge);
                    }
                    return Some(cmd);
                }
                if 100 * (Unit::MAX_HP - g.hp) >= 33 * Unit::MAX_HP
                    && v.pillage_amount(guard).is_some_and(|amount| amount > 0)
                {
                    return Some(Command::Combat(CombatOrder::Pillage { unit: guard }));
                }
            }
            let goal = camp;
            let mover = if task.detached {
                c
            } else if linked {
                if c.movement.is_zero() {
                    continue;
                }
                g
            } else {
                [g, c]
                    .into_iter()
                    .filter(|u| self.activation.available(u.id) && !u.movement.is_zero())
                    .min_by_key(|u| v.distance(u.plot, camp))?
            };
            if !self.activation.available(mover.id) || mover.movement.is_zero() {
                continue;
            }
            self.activation.done.push(mover.id);
            if linked && self.activation.available(charge) {
                self.activation.done.push(charge);
            }

            // Operation Move uses the same future-blocker allowance as
            // the expedition. An occupied camp needs a legal ring station.
            let region = v.npc_region(goal);
            let different = |p| region != 0 && v.npc_region(p) != 0 && region != v.npc_region(p);
            let station = if linked && q.observed_stop(guard, goal).is_none() {
                q.reach(guard, 2)
                    .iter()
                    .find(|a| a.can_stop && !different(a.plot) && v.distance(a.plot, goal) == 1)
                    .map(|a| a.plot)
                    .or_else(|| {
                        v.ring(goal, 1)
                            .filter(|&p| q.observed_stop(guard, p).is_some())
                            .min_by_key(|&p| (different(p), v.distance(g.plot, p)))
                    })
                    .unwrap_or(goal)
            } else {
                goal
            };
            let levels = danger.get(q);
            let guard_strength = v
                .observed_weapon(guard, AttackMode::Melee)
                .unwrap_or(0)
                .max(0) as u16;
            let policy = if !linked && mover.id == charge
                || linked && guard_strength < levels[goal.index()]
            {
                MovePolicy::KNOWN.avoiding(levels)
            } else if v.rules().unit(mover.kind).domain == c6_rules::Domain::Land
                && (!linked || v.rules().unit(g.kind).domain != c6_rules::Domain::Sea)
            {
                MovePolicy::KNOWN.avoiding_water(levels)
            } else {
                MovePolicy::KNOWN
            };
            let cmd = self
                .routes
                .ordered(v, q, mover, station, policy)
                .and_then(|path| movement(v, mover, path));

            if cmd.is_some() {
                return cmd;
            }
        }
        None
    }
}
