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
            // Make Formation precedes Change Target. If the latter fails,
            // the tree ends without reaching the later detach node.
            if !linked
                && g.escort.is_none()
                && g.plot != c.plot
                && !task.detached
                && self.activation.available(guard)
                && self
                    .activation
                    .stops(guard)
                    .iter()
                    .any(|s| s.plot == c.plot && s.turn < 4)
            {
                return self.activation.approach_partner(
                    v,
                    PendingActor::for_unit(v, &self.operations, guard),
                    PendingActor::for_unit(v, &self.operations, charge),
                    c.plot,
                );
            }
            if event.destination.is_none()
                && g.escort.is_none()
                && !linked
                && v.can_escort(guard, charge)
            {
                return Some(Command::Movement(MovementOrder::Escort { guard, charge }));
            }
            let Some(camp) = task.destination(v) else {
                if linked && event.destination.is_some() {
                    return Some(Command::Movement(MovementOrder::BreakEscort {
                        unit: charge,
                    }));
                }
                return Some(Command::Raid(c6_sim::RaidOrder::EndEscort {
                    captor: guard,
                    civilian: charge,
                }));
            };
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
            if !task.detached {
                if [g, c].into_iter().any(|u| {
                    !v.rules().unit(u.kind).flags.paradrop && v.distance(u.plot, camp) <= 1
                }) {
                    task.detached = true;
                    self.activation
                        .done
                        .retain(|&id| id != charge && id != guard);
                    if linked {
                        return Some(Command::Movement(MovementOrder::BreakEscort {
                            unit: charge,
                        }));
                    }
                } else if !linked && g.escort.is_none() && v.can_escort(guard, charge) {
                    return Some(Command::Movement(MovementOrder::Escort { guard, charge }));
                }
            }
            let goal = camp;
            let mover = if task.detached {
                if g.plot != camp
                    && !g.movement.is_zero()
                    && self.activation.available(guard)
                    && q.observed_stop(guard, camp).is_some()
                {
                    g
                } else {
                    c
                }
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
            let station = if linked {
                q.planning_reach(guard)
                    .iter()
                    .find(|a| a.turn < 2 && a.can_stop && v.distance(a.plot, goal) == 1)
                    .filter(|a| !different(a.plot))
                    .map(|a| a.plot)
                    .or_else(|| {
                        v.ring(goal, 1)
                            .filter(|&p| q.observed_stop(guard, p).is_some())
                            .min_by_key(|&p| {
                                (
                                    region != 0 && v.npc_region(p) != region,
                                    v.distance(g.plot, p),
                                )
                            })
                    })
                    .unwrap_or(goal)
            } else {
                goal
            };
            let levels = danger.get(q);
            let guard_strength: i32 = [g, c]
                .into_iter()
                .map(|u| {
                    let weapon = [AttackMode::Melee, AttackMode::Ranged]
                        .into_iter()
                        .filter_map(|mode| v.observed_weapon(u.id, mode))
                        .max()
                        .unwrap_or(0);
                    weapon - (100 - i32::from(u.hp)) / 10
                })
                .sum();
            let policy = if !linked && mover.id == charge
                || linked && guard_strength < resistance(v, goal)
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

// Operation::UpdateTarget uses two turns of army knowledge within three
// tiles. An unnamed enemy adds the first defended city's melee reserve.
fn resistance(v: &PlayerView<'_>, goal: PlotId) -> i32 {
    let mut total = 0;
    for r in v.player().espionage.armies() {
        if r.age <= 2 && v.is_at_war(r.owner) && v.distance(goal, r.plot) <= 3 {
            total +=
                crate::npc::homeland::military_strength(v, r.kind, r.owner, r.formation, r.damage);
        }
    }
    let mut reserve = true;
    for (_, _, plot, defense, peak) in v.retaliation_defenses() {
        if v.distance(goal, plot) > 3 {
            continue;
        }
        total += defense;
        if reserve && defense > 0 {
            total += peak;
            reserve = false;
        }
    }
    total
}
