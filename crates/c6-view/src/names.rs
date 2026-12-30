use super::*;

impl<'a> PlayerView<'a> {
    pub fn great_person_identity(
        &self,
        unit: UnitId,
    ) -> Option<c6_rules::great_people::IndividualId> {
        self.own_unit(unit)?;
        self.world.state().great_people().individual(unit)
    }

    /// Remaining works even if the creator currently lacks a suitable slot.
    pub fn remaining_works(
        &self,
        creator: UnitId,
    ) -> impl Iterator<Item = c6_rules::works::WorkId> + '_ {
        self.great_person_identity(creator)
            .into_iter()
            .flat_map(|id| progression::works::remaining_works(self.world.state(), id))
    }

    pub fn can_name_unit(&self, id: UnitId) -> bool {
        progression::can_name_unit(self.rules(), self.world.state(), self.actor, id)
    }

    fn observed_unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.world.state().units().get(id).filter(|u| {
            u.owner == self.actor
                || c6_sim::visibility::sees_unit(self.rules(), self.world.state(), self.player, u)
        })
    }

    /// Custom veteran or band name. A missing name and an unseen unit
    /// deliberately produce the same result.
    pub fn unit_name(&self, id: UnitId) -> Option<&'a str> {
        self.observed_unit(id)?;
        self.world.state().unit_name(id)
    }

    pub fn archaeologist_citizen(
        &self,
        id: UnitId,
    ) -> Option<c6_sim::state::intelligence::CitizenId> {
        self.observed_unit(id)?;
        Some(self.world.state().archaeology().assignment(id)?.citizen)
    }

    /// Name of the archaeologist credited on a displayed artifact, including
    /// imported works. Only a slot in the viewer's own collection is visible.
    pub fn artifact_excavator(
        &self,
        slot: c6_sim::state::works::Slot,
    ) -> Option<(PlayerId, c6_sim::state::intelligence::CitizenId)> {
        let artifact = self
            .own_city(slot.city)?
            .works
            .iter()
            .find(|work| work.slot == slot)?
            .artifact?;
        let row = self.world.state().archaeology().excavation(artifact)?;
        Some((row.excavator, row.citizen))
    }

    pub fn can_name_city(&self, id: CityId) -> bool {
        self.own_city(id).is_some()
    }

    pub fn city_name(&self, id: CityId) -> Option<&'a str> {
        self.world
            .state()
            .cities()
            .get(id)
            .filter(|c| c.owner == self.actor || self.is_visible(c.plot))
            .map(|c| c.name.as_str())
    }
}
