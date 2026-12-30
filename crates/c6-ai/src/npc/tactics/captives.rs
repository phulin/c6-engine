//! Escort Worker To Camp. The trigger binds a specific pair. A guard
//! standing near a captured worker is never a replacement for its captor.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use c6_sim::state::game::BarbarianCapture;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captive {
    pub(in crate::npc) event: BarbarianCapture,
    camp: Option<PlotId>,
    detached: bool,
}

impl Captive {
    pub(in crate::npc) fn destination(&self, v: &PlayerView<'_>) -> Option<PlotId> {
        self.camp.filter(|&p| {
            v.own_unit(self.event.civilian).is_some_and(|u| u.plot != p)
                && v.own_camps().any(|site| site == p)
        })
    }
}

/// Backup target evaluator. Stock requires a common land area, irrespective
/// of region. Only observed land can establish that connection here.
fn camp_target(v: &PlayerView<'_>, event: BarbarianCapture) -> Option<PlotId> {
    let origin = event.origin;
    // Map areas split on both water and impassability. A mountain
    // ridge can separate two camps on the same landmass.
    let land = |p| {
        v.remembered_plot(p).is_some_and(|m| {
            m.terrain.is_passable_land()
                && m.feature != c6_rules::Feature::Ice
                && !v
                    .natural_wonder(p)
                    .and_then(c6_rules::natural::landmark)
                    .is_some_and(|l| l.impassable)
        })
    };
    if !land(origin) {
        return None;
    }
    if v.own_camps().any(|p| p == origin) {
        return Some(origin);
    }
    let mut seen = vec![false; v.plot_count()];
    let mut open = vec![origin];
    seen[origin.index()] = true;
    while let Some(p) = open.pop() {
        for n in v.neighbors(p) {
            if n.is_some() && !seen[n.index()] && land(n) {
                seen[n.index()] = true;
                open.push(n);
            }
        }
    }
    // Camp value and enemy strength (6) are constant. The evaluator
    // compares Q8 odds with >=, so the last equal camp wins.
    let mut strength = 0;
    for id in [event.civilian, event.captor] {
        let u = v.own_unit(id)?;
        let def = v.rules().unit(u.kind);
        strength += def.melee.max(def.ranged) - (Unit::MAX_HP - u.hp) / 10;
    }
    let advantage = strength - 6;
    let base = ((f32::from(advantage) + 1.) * 0.5).min(0.9);
    v.own_camps().filter(|p| seen[p.index()]).max_by_key(|&p| {
        let delay = (v.distance(origin, p) * 3 / 4) as i32 + i32::from((-advantage).max(0));
        (0.97f32.powf(delay as f32) * base * 256.).floor() as i32
    })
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
            let guard = v.own_unit(event.captor)?;
            let def = v.rules().unit(guard.kind);
            // The capture team excludes naval units, including a ship
            // that acquired a civilian through a coastal raid.
            let camp = (def.domain == Domain::Land && def.is_combat())
                .then(|| camp_target(v, event))
                .flatten();
            self.captives.push(Captive {
                event,
                camp,
                detached: false,
            });
            self.activation.replan();
        }
        for task in self.captives.iter_mut().filter(|c| c.event == event) {
            let guard = task.event.captor;
            let charge = task.event.civilian;
            let g = v.own_unit(guard)?;
            let c = v.own_unit(charge)?;
            let linked = v.formation_members(guard)?.any(|id| id == charge);
            let Some(camp) = task.destination(v) else {
                self.activation.replan();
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
                if !linked && v.can_escort(guard, charge) {
                    return Some(Command::Movement(MovementOrder::Escort { guard, charge }));
                }
                if linked && v.distance(c.plot, camp) <= 1 {
                    task.detached = true;
                    self.activation.done.retain(|&id| id != charge);
                    self.activation.replan();
                    return Some(Command::Movement(MovementOrder::BreakEscort {
                        unit: charge,
                    }));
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
                    self.activation.replan();
                    return Some(Command::Combat(CombatOrder::Pillage { unit: guard }));
                }
            }
            // A separated pair first meets at the civilian. Once in
            // range the worker enters the camp without its escort.
            let (mover, goal) = if task.detached {
                (c, camp)
            } else if linked {
                (g, camp)
            } else {
                (g, c.plot)
            };
            let available = self.activation.available(mover.id);
            for id in [guard, charge] {
                if self.activation.available(id) {
                    self.activation.done.push(id)
                }
            }
            if !available || mover.movement.is_zero() || linked && c.movement.is_zero() {
                continue;
            }

            // Operation Move uses the same future-blocker allowance as
            // the expedition. An occupied camp needs a legal ring station.
            let station = if linked && q.observed_stop(guard, goal).is_none() {
                q.reach(guard, 2)
                    .iter()
                    .find(|a| a.can_stop && v.distance(a.plot, goal) == 1)
                    .map(|a| a.plot)
                    .or_else(|| {
                        v.ring(goal, 1)
                            .filter(|&p| q.observed_stop(guard, p).is_some())
                            .min_by_key(|&p| v.distance(g.plot, p))
                    })
                    .unwrap_or(goal)
            } else {
                goal
            };
            let cmd = self
                .routes
                .ordered(q, mover, station, MovePolicy::KNOWN)
                .and_then(|path| movement(v, mover, path));

            if cmd.is_some() {
                return cmd;
            }
        }
        None
    }
}
