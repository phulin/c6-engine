//! Resolve feature grants before movement proceeds to the next stop.
use super::Simulator;
use c6_core::{EntityId, PlotId, UnitId};
use c6_state::Delta;
impl Simulator {
    fn train_at(&mut self, id: UnitId, plot: PlotId) {
        let Some(unit) = self.state.units().get(id) else {
            return;
        };
        let def = self.rules.unit(unit.kind);
        let b = self.state.board();
        let current = self.state.unit_grants(id).training;
        let mut next = current;
        for n in b
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            if let Some(grant) = b.landmark(n).and_then(|s| s.adjacent_training)
                && grant.accepts(def)
            {
                next.insert(grant);
            }
        }
        if next != current {
            self.state
                .world_mut(&mut self.deltas)
                .edit_unit_grants(id, |g| g.training = next);
        }
    }
    pub(super) fn initial_training(&mut self) {
        for i in 0..self.state.units().slot_count() {
            let id = UnitId::from_index(i);
            if let Some(u) = self.state.units().get(id) {
                self.train_at(id, u.plot);
            }
        }
    }
    pub(super) fn arrival_training(&mut self) {
        for i in 0..self.deltas.pending_sight().len() {
            match self.deltas.pending_sight()[i] {
                Delta::UnitSpawned { id, owner, plot }
                | Delta::UnitMoved {
                    id,
                    owner,
                    to: plot,
                    ..
                } if self.state.units().get(id).is_some_and(|u| u.owner == owner) => {
                    self.train_at(id, plot)
                }
                _ => {}
            }
        }
    }
}
