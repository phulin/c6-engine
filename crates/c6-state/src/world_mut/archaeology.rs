use super::*;
use crate::archaeology::Archaeology;
use c6_core::BuildingKind;

impl WorldMut<'_> {
    pub fn edit_archaeology(&mut self, edit: impl FnOnce(&mut Archaeology)) {
        edit(&mut self.state.archaeology);
        self.deltas.push(Delta::ArchaeologyChanged);
    }

    pub(super) fn end_assignments(&mut self, city: CityId, building: Option<BuildingKind>) {
        while let Some(unit) = self
            .state
            .archaeology
            .assignments
            .iter()
            .find(|a| a.city == city && building.is_none_or(|b| a.museum == b))
            .map(|a| a.unit)
        {
            self.release_archaeologist(unit);
            self.delay_unit_death(unit);
        }
    }

    pub(super) fn release_archaeologist(&mut self, unit: UnitId) {
        if let Some(i) = self
            .state
            .archaeology
            .assignments
            .iter()
            .position(|a| a.unit == unit)
        {
            self.edit_archaeology(|a| {
                a.assignments.remove(i);
            });
        }
    }
}
