use super::*;
use c6_core::BuildingKind;

use crate::state::archaeology::{Artifact, Assignment, Excavation, Record};
impl WorldMut<'_> {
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
            self.state.archaeology.assignments.remove(i);
        }
    }
}

impl WorldMut<'_> {
    pub fn assign_archaeologist(&mut self, assignment: Assignment) {
        self.state.archaeology.assignments.push(assignment);
    }
    pub fn record_archaeology_moment(&mut self, record: Record) {
        self.state.archaeology.moments.push(record);
    }
    pub fn record_archaeology_excavation(&mut self, excavation: Excavation) {
        self.state.archaeology.excavations.push(excavation);
    }
    pub fn set_archaeology_sites_generated(&mut self, water: bool, sites: Vec<Record>) {
        let data = &mut self.state.archaeology;
        if water {
            data.sea_generated = true;
        } else {
            data.land_generated = true;
        }
        data.moments.retain(|record| {
            (record.source == crate::state::archaeology::Source::Shipwreck) != water
        });
        data.sites.extend(sites);
    }
    pub fn insert_archaeology_site(&mut self, record: Record) {
        self.state.archaeology.sites.push(record);
    }
    pub fn remove_archaeology_site(&mut self, plot: c6_core::PlotId) {
        self.state.archaeology.sites.retain(|s| s.plot != plot);
    }
    pub fn record_excavation(
        &mut self,
        unit: UnitId,
        artifact: Artifact,
        excavator: PlayerId,
        incursion: Option<PlayerId>,
        shipwreck_first: bool,
    ) {
        let data = &mut self.state.archaeology;
        let assignment = data
            .assignments
            .iter_mut()
            .find(|a| a.unit == unit)
            .expect("archaeologist assignment");
        assignment.pending = Some(artifact);
        let citizen = assignment.citizen;
        data.excavations.push(Excavation {
            artifact,
            excavator,
            citizen,
        });
        if let Some(owner) = incursion {
            data.incursions.push((owner, excavator, artifact.turn));
        }
        if shipwreck_first {
            data.shipwreck_firsts.push(excavator);
        }
    }
    pub fn complete_excavation(&mut self, unit: UnitId, pending: Artifact, origin: PlayerId) {
        let data = &mut self.state.archaeology;
        data.excavations
            .iter_mut()
            .find(|row| row.artifact == pending)
            .expect("registered excavation")
            .artifact
            .origin = origin;
        data.assignments
            .iter_mut()
            .find(|a| a.unit == unit)
            .expect("archaeologist assignment")
            .pending = None;
    }
}
