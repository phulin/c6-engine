use super::*;
use c6_core::BuildingKind;
use c6_sim::progression::works::{self, MoveStatus, MuseumProgress};
use c6_sim::state::works::{Slot, Work};

impl PlayerView<'_> {
    /// Progress shown in an owned Art or Archaeological Museum.
    pub fn museum_progress(&self, city: CityId, building: BuildingKind) -> Option<MuseumProgress> {
        works::museum_progress(
            self.rules(),
            self.world.state(),
            self.own_city(city)?,
            building,
        )
    }

    /// Empty slots and other players' collections reveal no move status.
    pub fn work_move_status(&self, slot: Slot) -> Option<MoveStatus> {
        works::move_status(self.rules(), self.world.state(), self.actor, slot)
    }

    /// Legal moves and exchanges, including reordering within a museum.
    pub fn iter_work_destinations(&self, from: Slot) -> impl Iterator<Item = Slot> + '_ {
        self.iter_work_slots()
            .filter(move |&to| self.can_move_work(from, to))
    }

    pub fn iter_work_slots(&self) -> impl Iterator<Item = Slot> + '_ {
        self.player
            .cities_in_slot_order()
            .filter_map(|id| self.world.state().cities().get(id))
            .flat_map(move |city| works::city_slots(self.rules(), self.world.state(), city))
    }

    pub fn iter_creation_slots(&self, creator: UnitId) -> impl Iterator<Item = Slot> + '_ {
        self.creatable_work(creator)
            .map(|work| work.slot)
            .into_iter()
    }

    pub fn creatable_work(&self, creator: UnitId) -> Option<Work> {
        works::creation(self.rules(), self.world.state(), self.actor, creator)
    }

    /// Stock player choices include the art creation lock on both sides of a swap.
    pub fn can_move_work(&self, from: Slot, to: Slot) -> bool {
        works::validate(
            self.rules(),
            self.world.state(),
            self.actor,
            works::Order::Move { from, to },
        )
        .is_ok()
    }
}
