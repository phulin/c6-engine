//! Ordered formation membership. A group exists only while at least
//! two units belong to it. The index is local to the current snapshot.
use super::{GameState, UnitId, WorldMut};
use c6_core::{EntityId, EscortId, PlotId};
use serde::{Deserialize, Serialize};

/// One naval unit, one land combat unit, a support and a civilian.
pub const CAPACITY: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EscortGroup([UnitId; CAPACITY]);

impl EscortGroup {
    fn single(id: UnitId) -> Self {
        let mut group = Self([UnitId::NONE; CAPACITY]);
        group.0[0] = id;
        group
    }
    pub fn members(self) -> impl Iterator<Item = UnitId> {
        self.0.into_iter().take_while(|u| u.is_some())
    }
    pub fn others(self, id: UnitId) -> impl Iterator<Item = UnitId> {
        self.members().filter(move |&u| u != id)
    }
    pub fn first(self) -> UnitId {
        self.0[0]
    }
}

impl GameState {
    /// Placement writes the formation location. Membership changes leave it
    /// intact even if the member that made the last placement dies or exits.
    pub fn formation_plot(&self, unit: &crate::Unit) -> PlotId {
        self.displaced
            .iter()
            .find(|(id, _)| *id == unit.id)
            .map_or(unit.plot, |&(_, plot)| plot)
    }

    #[inline]
    pub fn escort_group(&self, id: UnitId) -> EscortGroup {
        self.units()
            .get(id)
            .and_then(|u| u.escort)
            .map_or_else(|| EscortGroup::single(id), |key| self.escorts[key.index()])
    }
}

impl WorldMut<'_> {
    pub(super) fn clear_displacement(&mut self, id: UnitId) {
        if let Some(i) = self.state.displaced.iter().position(|&(uid, _)| uid == id) {
            self.state.displaced.swap_remove(i);
        }
    }

    pub(super) fn set_formation_plot(&mut self, id: UnitId, to: PlotId) {
        self.clear_displacement(id);
        let u = self.state.units.get(id).unwrap();
        if u.plot != to {
            self.state.displaced.push((id, to));
        }
    }

    pub fn break_escort(&mut self, id: UnitId) {
        let Some(key) = self.state.units.get(id).and_then(|u| u.escort) else {
            return;
        };
        let slot = key.index();
        let group = &mut self.state.escorts[slot];
        let i = group
            .0
            .iter()
            .position(|&u| u == id)
            .expect("formation member");
        group.0.copy_within(i + 1.., i);
        group.0[CAPACITY - 1] = UnitId::NONE;
        let remaining = *group;
        self.clear_displacement(id);
        self.take_waypoints(id);
        // The departing member gets a new formation. The old formation
        // retains its zone-of-control lock, even when reduced to one unit.
        self.edit_unit(id, |u| {
            u.escort = None;
            u.moved_into_zoc = false;
        });
        if remaining.0[1].is_none() {
            self.edit_unit(remaining.first(), |u| u.escort = None);
            self.state.escorts.swap_remove(slot);
            if let Some(&moved) = self.state.escorts.get(slot) {
                for uid in moved.members() {
                    self.edit_unit(uid, |u| u.escort = Some(key));
                }
            }
        } else {
            for uid in remaining.members() {
                let owner = self.state.units.get(uid).unwrap().owner;
                self.deltas
                    .push(super::Delta::UnitChanged { id: uid, owner });
            }
        }
    }

    /// If the target has a formation, the initiator alone joins it.
    /// Otherwise the target joins the initiator's formation.
    pub fn link_escort(&mut self, first: UnitId, second: UnitId) {
        let (Some(a), Some(b)) = (self.state.units.get(first), self.state.units.get(second)) else {
            return;
        };
        if first == second
            || a.owner != b.owner
            || a.plot
                != self
                    .state
                    .units
                    .get(self.state.escort_group(second).first())
                    .unwrap()
                    .plot
            || a.escort.is_some() && a.escort == b.escort
        {
            return;
        }
        let clear_path = a.has_pending_operation() || b.has_pending_operation();
        let (anchor, joining) = if b.escort.is_some() {
            (second, first)
        } else {
            (first, second)
        };
        let mut group = self.state.escort_group(anchor);
        let Some(slot) = group.0.iter().position(|id| id.is_none()) else {
            return;
        };
        let leader = self.state.units.get(group.first()).unwrap();
        if leader.plot != self.state.units.get(joining).unwrap().plot {
            return;
        }
        let location = self.state.formation_plot(leader);
        let locked = leader.moved_into_zoc;
        group.0[slot] = joining;
        self.break_escort(joining);
        self.set_formation_plot(joining, location);
        // Removal may have moved the destination in the dense table.
        let key = if let Some(key) = self.state.units.get(anchor).unwrap().escort {
            self.state.escorts[key.index()] = group;
            key
        } else {
            let key = EscortId::from_index(self.state.escorts.len());
            self.state.escorts.push(group);
            key
        };
        for id in group.members() {
            // EnterFormation clears the two participants' operations,
            // invalidating the shared path even for a third member.
            if clear_path {
                self.take_waypoints(id);
            }
            self.edit_unit(id, |u| {
                u.escort = Some(key);
                u.moved_into_zoc = locked;
                if id == first || id == second {
                    u.standing_order = crate::StandingOrder::None;
                }
            });
        }
    }
    pub fn move_formation(&mut self, id: UnitId, to: c6_core::PlotId) {
        // Paired aircraft are separate formations. The simulator visits them
        // in pairing order after the formation reaches its destination.
        self.place_formation_prefix(id, to, CAPACITY);
    }

    /// Apply the ordered placements accepted before the first rejection.
    /// Keep the original command group even if the placement was partial.
    pub fn place_formation_prefix(&mut self, id: UnitId, to: c6_core::PlotId, count: usize) {
        for uid in self.state.escort_group(id).members().take(count) {
            self.place_member(uid, to, true);
        }
    }
}
