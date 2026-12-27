use super::*;

impl<'a> PlayerView<'a> {
    pub fn can_name_unit(&self, id: UnitId) -> bool {
        progression::can_name_unit(self.rules, self.state, self.actor, id)
    }

    fn observed_unit(&self, id: UnitId) -> Option<&'a Unit> {
        self.state.units().get(id).filter(|u| {
            u.owner == self.actor
                || c6_sim::visibility::sees_unit(self.rules, self.state, self.player, u)
        })
    }

    /// Custom veteran or band name. A missing name and an unseen unit
    /// deliberately produce the same result.
    pub fn unit_name(&self, id: UnitId) -> Option<&'a str> {
        self.observed_unit(id)?;
        self.state.unit_name(id)
    }

    pub fn archaeologist_citizen(&self, id: UnitId) -> Option<c6_state::intelligence::CitizenId> {
        self.observed_unit(id)?;
        Some(self.state.archaeology().assignment(id)?.citizen)
    }

    pub fn can_name_city(&self, id: CityId) -> bool {
        self.own_city(id).is_some()
    }

    pub fn city_name(&self, id: CityId) -> Option<&'a str> {
        self.state
            .cities()
            .get(id)
            .filter(|c| c.owner == self.actor || self.is_visible(c.plot))
            .map(|c| c.name.as_str())
    }
}
