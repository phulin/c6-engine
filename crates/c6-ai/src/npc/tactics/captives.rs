//! Escort Worker To Camp. The trigger binds a specific pair. A guard
//! standing near a captured worker is never a replacement for its captor.
use super::*;
use c6_state::game::BarbarianCapture;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Captive {
    event: BarbarianCapture,
    camp: Option<PlotId>,
    detached: bool,
}

/// Backup target evaluator. Stock requires a common land area, irrespective
/// of region. Only observed land can establish that connection here.
fn camp_target(v: &PlayerView<'_>, event: BarbarianCapture) -> Option<PlotId> {
    let origin = event.origin;
    if !v
        .remembered_plot(origin)
        .is_some_and(|m| !m.terrain.is_water())
    {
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
            if n.is_some()
                && !seen[n.index()]
                && v.remembered_plot(n).is_some_and(|m| !m.terrain.is_water())
            {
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

impl NpcAiState {
    pub(in crate::npc) fn escort_captives(
        &mut self,
        v: &PlayerView<'_>,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        self.captives
            .retain(|c| v.own_barbarian_captures().any(|event| event == c.event));
        for event in v.own_barbarian_captures() {
            if self.captives.iter().any(|c| c.event == event) {
                continue;
            }
            let guard = v.own_unit(event.captor)?;
            let def = v.rules().unit(guard.kind);
            // The capture team excludes naval units, including a ship
            // that acquired a civilian through a coastal raid.
            if def.domain != Domain::Land || !def.is_combat() {
                continue;
            }
            self.captives.push(Captive {
                event,
                camp: camp_target(v, event),
                detached: false,
            });
            self.activation.replan();
        }
        for task in &mut self.captives {
            let Some(camp) = task.camp else { continue };
            let guard = task.event.captor;
            let charge = task.event.civilian;
            let g = v.own_unit(guard)?;
            let c = v.own_unit(charge)?;
            let linked = v.formation_members(guard)?.any(|id| id == charge);
            let valid = v.own_camps().any(|p| p == camp);
            if !valid || c.plot == camp {
                task.camp = None;
                self.activation.replan();
                if linked {
                    return Some(Command::Movement(MovementOrder::BreakEscort {
                        unit: charge,
                    }));
                }
                continue;
            }
            if !task.detached {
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
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            let cmd = if linked {
                let to = q
                    .reach(guard, 2)
                    .iter()
                    .find(|a| a.can_stop && v.distance(a.plot, goal) == 1)
                    .map(|a| a.plot)
                    .or_else(|| approach(&mut self.activation.routes, v, &mut q, g, goal, &[]));
                to.and_then(|to| movement(v, g, q.take_path_to(guard, to)?))
            } else {
                self.activation
                    .routes
                    .path(&mut q, mover, Some(goal))
                    .and_then(|path| movement(v, mover, path))
            };
            *scratch = q.into_scratch(None);
            if cmd.is_some() {
                return cmd;
            }
        }
        None
    }
}
