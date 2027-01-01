//! City-state Upgrade Units is triggered on technology and civic gains.
//! The ordinary Military opportunity precedes recruitment. Its replacement
//! and any later purchases are separate units with separate lifetimes.
use super::Savings;
use crate::npc::tactics::{self, Targets};
use crate::npc::{MinorSeat, NpcOperation};
use c6_core::{PlotId, UnitId};
use c6_rules::{DistrictRole, Domain};
use c6_sim::movement::search::MovementPolicy as MovePolicy;
use c6_sim::state::{PlayerKind, Unit};
use c6_sim::{Command, MovementOrder, UnitOrder, movement::SpatialScratch};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Triggers {
    research: Option<u64>,
    replacement: Option<Replacement>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Replacement {
    old: UnitId,
    plot: PlotId,
    target: c6_core::UnitKind,
    last_id: UnitId,
}

impl MinorSeat {
    // Upgrade::Start sets the successor's processed flag. The command
    // boundary gives us its new ID on the following decision. Aircraft
    // sharing the same base may already have the destination type.
    pub(in crate::npc) fn expect_upgrade(&mut self, v: &PlayerView<'_>, old: UnitId) {
        let plot = v.own_unit(old).unwrap().plot;
        let target = v.upgrade_target(old).unwrap();
        let last_id = v.player().units.iter().copied().max().unwrap();
        self.savings.refits.replacement = Some(Replacement {
            old,
            plot,
            target,
            last_id,
        });
    }

    // Manager::OnAiEvent creates one priority-three tree per gain.
    // Allocate before the next CityBuild trigger can take the same slot.
    pub(in crate::npc) fn observe_refits(&mut self, v: &PlayerView<'_>) {
        if v.player().kind != PlayerKind::CityState {
            return;
        }
        self.controllers
            .refitting
            .retain(|&(_, id)| v.own_unit(id).is_some());
        if let Some(r) = self.savings.refits.replacement.take()
            && self.activation.turn == Some(v.turn())
            && v.own_unit(r.old).is_none()
            && let Some((id, _)) = v.owned_units().find(|(id, u)| {
                u.plot == r.plot
                    && u.kind == r.target
                    && u.acted_this_turn
                    && u.movement.is_zero()
                    && *id > r.last_id
            })
        {
            if let Some(old) = self.named_veterans.iter_mut().find(|id| **id == r.old) {
                *old = id;
            }
            self.activation.done.push(id);
        }
        // Direct grants also trigger refits after the controller attaches.
        let p = v.player();
        let current = u64::from(p.techs.count() + p.civics.count())
            + u64::from(p.repeated_techs)
            + u64::from(p.repeated_civics);
        let previous = self
            .savings
            .refits
            .research
            .replace(current)
            .unwrap_or_else(|| current.saturating_sub(p.research_gains));
        for _ in previous..current {
            let slot = self.controllers.create();
            self.controllers.refits.push(slot);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Pass {
    recruits: Vec<(UnitId, Option<PlotId>)>,
    detach: Vec<UnitId>,
    prepared: bool,
    upgraded: usize,
    returned: usize,
    pub(in crate::npc) running: bool,
}

fn goal(v: &PlayerView<'_>, u: &Unit) -> Option<PlotId> {
    let sea = v.rules().unit(u.kind).domain == Domain::Sea;
    let mut harbor = false;
    v.cities_in_slot_order()
        .filter_map(|(id, c)| {
            if !sea {
                return Some(c.plot);
            }
            let coastal = v.coastal_city(id);
            harbor |= !coastal;
            if harbor
                && let Some(d) = c
                    .districts
                    .iter()
                    .filter_map(|&id| v.own_district(id))
                    .find(|d| v.rules().district(d.kind).role == DistrictRole::Harbor)
            {
                return Some(d.plot);
            }
            coastal.then_some(c.plot)
        })
        .min_by_key(|&p| v.distance(u.plot, p))
}

fn issue(v: &PlayerView<'_>, budget: &mut Savings, u: &Unit) -> Option<UnitOrder> {
    let unit = u.id;
    let needs_resource = v
        .rules()
        .unit(v.upgrade_target(unit)?)
        .prereq_resource
        .is_some();
    if let Some(price) = v.upgrade_terms(unit) {
        if budget.try_upgrade(price) && v.upgrade_quote(unit).is_some() {
            return Some(UnitOrder::UpgradeUnit { unit });
        }
        if needs_resource
            && (u.level > 0
                || v.owned_units()
                    .filter(|(_, other)| other.kind == u.kind)
                    .nth(10)
                    .is_none())
        {
            return None;
        }
    } else if needs_resource || v.remembered_plot(u.plot)?.owner() != Some(v.actor()) {
        return None;
    }
    v.can_delete(unit).then_some(UnitOrder::Delete { unit })
}

impl Pass {
    pub(in crate::npc) fn choose(
        &mut self,
        v: &PlayerView<'_>,
        slot: usize,
        seat: &mut MinorSeat,
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Option<Command> {
        if self.recruits.is_empty() {
            // FindAvailableUnit recruits in local unit slot order. An
            // existing controller retains its own units between turns.
            let controlled = |id| {
                seat.patrols
                    .iter()
                    .flatten()
                    .any(|p| p.members.contains(&id))
                    || NpcOperation::defender(&seat.operations, id)
                    || seat
                        .operations
                        .iter()
                        .any(|op| matches!(op, NpcOperation::Assault(f) if f.units.contains(&id)))
            };
            for (id, u) in v.units_in_slot_order() {
                if let Some(owner) = seat.controllers.refit_owner(id) {
                    if owner != slot {
                        continue;
                    }
                } else {
                    if !seat.activation.available(id)
                        || controlled(id)
                        || v.upgrade_target(id).is_none()
                    {
                        continue;
                    }
                    // Manager assigns one recruit at a time. An already
                    // assigned partner forces the later recruit to exit.
                    if u.escort.is_some()
                        && v.formation_members(id).into_iter().flatten().any(|other| {
                            other != id
                                && (controlled(other)
                                    || seat.controllers.refit_owner(other).is_some())
                        })
                    {
                        self.detach.push(id);
                    }
                    seat.controllers.refitting.push((slot, id));
                }
                self.recruits.push((id, goal(v, u)));
            }
            self.detach.reverse();
        }
        while let Some(unit) = self.detach.pop() {
            if v.own_unit(unit).is_some_and(|u| u.escort.is_some()) {
                return Some(Command::Movement(MovementOrder::BreakEscort { unit }));
            }
        }
        // FindTargets fails the concurrent node before Upgrade Units
        // when no recruit has a valid destination.
        if self.recruits.iter().all(|(_, goal)| goal.is_none()) {
            return None;
        }
        let mut q = v.spatial_queries(std::mem::take(scratch));
        if !self.prepared {
            self.prepared = true;
            // All nodes update before any command is executed. The move
            // node can keep the tree running into the following activation.
            self.running = self.recruits.iter().any(|&(unit, to)| {
                let Some(to) = to else { return false };
                if v.own_unit(unit)
                    .is_some_and(|u| v.rules().unit(u.kind).domain == c6_rules::Domain::Air)
                {
                    return true;
                }
                if v.own_unit(unit).is_some_and(|u| u.plot == to) {
                    return false;
                }
                let arrival = q.reach(unit, 1).iter().find(|a| a.can_stop && a.plot == to);
                arrival.is_none()
                    || arrival.is_some_and(|a| a.remaining.is_zero())
                        && targets.influence.get(&mut q)[to.index()] == 0
            });
        }
        let order = self.next(
            v,
            &mut seat.savings,
            &mut seat.activation.done,
            &mut q,
            targets,
        );
        *scratch = q.into_scratch(None);
        order
    }

    fn next(
        &mut self,
        v: &PlayerView<'_>,
        budget: &mut Savings,
        done: &mut Vec<UnitId>,
        q: &mut c6_sim::movement::SpatialQueries<'_>,
        targets: &mut Targets,
    ) -> Option<Command> {
        // A successful upgrade removes the old ID. Visit the immutable
        // recruitment order even though the player's roster now differs.
        while let Some(&(id, _)) = self.recruits.get(self.upgraded) {
            self.upgraded += 1;
            if let Some(order) = v.own_unit(id).and_then(|u| issue(v, budget, u)) {
                return Some(Command::Unit(order));
            }
        }
        while let Some(&(id, to)) = self.recruits.get(self.returned) {
            self.returned += 1;
            let (Some(u), Some(to)) = (v.own_unit(id), to) else {
                continue;
            };
            if u.plot == to {
                continue;
            }
            done.push(id);
            if u.movement.is_zero() {
                continue;
            }
            let danger = targets.influence.get(q);
            if danger[to.index()] != 0 && !q.planner_can_reach(id, to, 1, 0, true) {
                continue;
            }
            if v.swap_partner_at(id, to).is_some() {
                return Some(Command::Movement(MovementOrder::SwapUnits {
                    avoid_danger: false,
                    unit: id,
                    to,
                }));
            }
            if let Some(cmd) = q
                .ordered(id, to, MovePolicy::KNOWN.avoiding(danger))
                .and_then(|path| tactics::movement(v, u, path))
            {
                return Some(cmd);
            }
        }
        None
    }
}
