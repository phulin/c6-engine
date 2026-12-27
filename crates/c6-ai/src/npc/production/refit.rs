//! City-state Upgrade Units is triggered on technology and civic gains.
//! The ordinary Military opportunity precedes recruitment. Its replacement
//! and any later purchases are separate units with separate lifetimes.
use super::Savings;
use crate::npc::tactics::{self, Targets};
use crate::npc::{MinorSeat, NpcOperation};
use c6_core::{PlotId, UnitId};
use c6_rules::{DistrictRole, Domain};
use c6_sim::{Command, MovementOrder, UnitOrder, movement::SpatialScratch};
use c6_state::{PlayerKind, Unit};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Triggers {
    research: Option<u64>,
}

fn completed(v: &PlayerView<'_>) -> u64 {
    let p = v.player();
    u64::from(p.techs.count() + p.civics.count())
        + u64::from(p.repeated_techs)
        + u64::from(p.repeated_civics)
}

impl MinorSeat {
    // Manager::OnAiEvent creates one priority-three tree per gain.
    // Allocate before the next CityBuild trigger can take the same slot.
    pub(in crate::npc) fn observe_refits(&mut self, v: &PlayerView<'_>) {
        if v.player().kind != PlayerKind::CityState {
            return;
        }
        let current = completed(v);
        if let Some(previous) = self.savings.refits.research.replace(current) {
            for _ in previous..current {
                let slot = self.controllers.create();
                self.controllers.refits.push(slot);
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Pass {
    recruits: Vec<(UnitId, Option<PlotId>)>,
    upgraded: usize,
    returned: usize,
    pub(in crate::npc) running: bool,
}

fn goal(v: &PlayerView<'_>, u: &Unit) -> Option<PlotId> {
    let sea = v.rules().unit(u.kind).domain == Domain::Sea;
    let mut harbor = false;
    v.owned_cities()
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
        if budget.try_upgrade(price) && v.can_upgrade_unit(unit) {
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
        budget: &mut Savings,
        done: &mut Vec<UnitId>,
        operations: &[NpcOperation],
        scratch: &mut SpatialScratch,
        targets: &mut Targets,
    ) -> Option<Command> {
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        if self.recruits.is_empty() {
            self.recruits.extend(
                v.units_in_slot_order()
                    .filter(|(id, u)| {
                        !u.movement.is_zero()
                            && !done.contains(id)
                            && !operations.iter().any(
                                |op| matches!(op,NpcOperation::Assault(f) if f.units.contains(id)),
                            )
                            && v.upgrade_target(*id).is_some()
                    })
                    .map(|(id, u)| (id, goal(v, u))),
            );
            // All nodes update before any command is executed. The move
            // node can keep the tree running into the following activation.
            self.running = self.recruits.iter().any(|&(unit, to)| {
                let Some(to) = to else { return false };
                if v.own_unit(unit).is_some_and(|u| u.plot == to) {
                    return false;
                }
                let arrival = q.reach(unit, 1).iter().find(|a| a.can_stop && a.plot == to);
                arrival.is_none()
                    || arrival.is_some_and(|a| a.remaining.is_zero())
                        && targets.influence.get(&mut q)[to.index()] == 0
            });
        }
        let order = self.next(v, budget, done, &mut q, targets);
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
            if danger[to.index()] != 0 && !q.can_reach_ring_with_moves(id, to, 0) {
                continue;
            }
            if let Some((second, _)) = v
                .owned_units()
                .find(|(other, m)| m.plot == to && v.can_swap_units(id, *other))
            {
                return Some(Command::Movement(MovementOrder::SwapUnits {
                    first: id,
                    second,
                }));
            }
            if let Some(cmd) = q
                .projected_route(id, to, Some((danger, false)), &[])
                .and_then(|path| tactics::movement(v, u, path))
            {
                return Some(cmd);
            }
        }
        None
    }
}
