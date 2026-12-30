use super::*;
use c6_sim::progression::works;
use c6_sim::state::works::{Slot, Work};

impl PlayerView<'_> {
    pub fn iter_work_slots(&self) -> impl Iterator<Item = Slot> + '_ {
        self.player
            .cities_in_slot_order()
            .filter_map(|id| self.sim.state().cities().get(id))
            .flat_map(move |city| works::city_slots(self.rules(), self.sim.state(), city))
    }

    pub fn iter_creation_slots(&self, creator: UnitId) -> impl Iterator<Item = Slot> + '_ {
        self.creatable_work(creator)
            .map(|work| work.slot)
            .into_iter()
    }

    pub fn creatable_work(&self, creator: UnitId) -> Option<Work> {
        works::creation(self.rules(), self.sim.state(), self.actor, creator)
    }
}
