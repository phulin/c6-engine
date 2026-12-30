use super::{UnitId, WorldMut};

impl WorldMut<'_> {
    /// Any ownership change ends this unit's temporary service. The
    /// provider's timer survives even if the entire cohort is lost.
    pub(super) fn detach_levy(&mut self, id: UnitId) {
        for levy in &mut self.state.diplomacy.levies {
            if let Some(pos) = levy.units.iter().position(|u| *u == id) {
                levy.units.remove(pos);
                self.state.waypoints.clear();
                self.runtime.nav.reset();
                self.runtime.changes.diplomacy_changed(
                    &mut self.state.derived,
                    levy.commander,
                    levy.city_state,
                );
            }
        }
        self.state
            .diplomacy
            .levies
            .retain(|l| l.counter_active || !l.units.is_empty());
    }

    pub fn reset_levy_counter(&mut self, index: usize) {
        let levy = &mut self.state.diplomacy.levies[index];
        if levy.units.is_empty() {
            self.remove_levy(index);
        } else {
            levy.counter_active = false;
            self.state.waypoints.clear();
            self.runtime.nav.reset();
            self.runtime.changes.diplomacy_changed(
                &mut self.state.derived,
                levy.commander,
                levy.city_state,
            );
        }
    }

    pub fn add_levy(&mut self, levy: crate::state::diplomacy::Levy) {
        self.state.waypoints.clear();
        self.runtime.nav.reset();
        self.runtime.changes.diplomacy_changed(
            &mut self.state.derived,
            levy.commander,
            levy.city_state,
        );
        self.state.diplomacy.levies.push(levy);
    }

    /// Preserve the military levy contract when an upgrade replaces a unit.
    pub fn replace_levied_unit(&mut self, previous: UnitId, replacement: UnitId) {
        for levy in &mut self.state.diplomacy.levies {
            if let Some(id) = levy.units.iter_mut().find(|id| **id == previous) {
                *id = replacement;
                self.state.waypoints.clear();
                self.runtime.nav.reset();
                self.runtime.changes.diplomacy_changed(
                    &mut self.state.derived,
                    levy.commander,
                    levy.city_state,
                );
                return;
            }
        }
    }

    pub fn remove_levy(&mut self, index: usize) -> crate::state::diplomacy::Levy {
        let levy = self.state.diplomacy.levies.remove(index);
        self.state.waypoints.clear();
        self.runtime.nav.reset();
        self.runtime.changes.diplomacy_changed(
            &mut self.state.derived,
            levy.commander,
            levy.city_state,
        );
        levy
    }
}
