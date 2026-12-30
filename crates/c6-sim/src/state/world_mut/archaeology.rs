use super::*;
use crate::state::archaeology::Archaeology;
use c6_core::BuildingKind;

impl WorldMut<'_> {
    pub fn archaeology_mut(&mut self) -> &mut Archaeology {
        &mut self.state.archaeology
    }

    pub(super) fn end_assignments(&mut self, city: CityId, building: Option<BuildingKind>) {
        self.operation(|this| {
            while let Some(unit) = this
                .state
                .archaeology
                .assignments
                .iter()
                .find(|a| a.city == city && building.is_none_or(|b| a.museum == b))
                .map(|a| a.unit)
            {
                this.release_archaeologist(unit);
                this.delay_unit_death(unit);
            }
        })
    }

    pub(super) fn release_archaeologist(&mut self, unit: UnitId) {
        if let Some(i) = self
            .state
            .archaeology
            .assignments
            .iter()
            .position(|a| a.unit == unit)
        {
            self.archaeology_mut().assignments.remove(i);
        }
    }
}
