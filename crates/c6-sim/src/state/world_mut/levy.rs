use super::{UnitId, WorldMut};

impl WorldMut<'_> {
    /// Any ownership change ends this unit's temporary service. The
    /// provider's timer survives even if the entire cohort is lost.
    pub(super) fn detach_levy(&mut self, id: UnitId) {
        self.operation(|this| {
            for levy in &mut this.state.diplomacy.levies {
                if let Some(pos) = levy.units.iter().position(|u| *u == id) {
                    levy.units.remove(pos);
                    this.state.waypoints.clear();
                    this.runtime.changes.diplomacy_changed(
                        &mut this.state.derived,
                        levy.commander,
                        levy.city_state,
                    );
                }
            }
            this.state
                .diplomacy
                .levies
                .retain(|l| l.counter_active || !l.units.is_empty());
        })
    }

    pub fn reset_levy_counter(&mut self, index: usize) {
        self.operation(|this| {
            let levy = &mut this.state.diplomacy.levies[index];
            if levy.units.is_empty() {
                this.remove_levy(index);
            } else {
                levy.counter_active = false;
                this.state.waypoints.clear();
                this.runtime.changes.diplomacy_changed(
                    &mut this.state.derived,
                    levy.commander,
                    levy.city_state,
                );
            }
        })
    }

    pub fn add_levy(&mut self, levy: crate::state::diplomacy::Levy) {
        self.operation(|this| {
            this.state.waypoints.clear();
            this.runtime.changes.diplomacy_changed(
                &mut this.state.derived,
                levy.commander,
                levy.city_state,
            );
            this.state.diplomacy.levies.push(levy);
        })
    }

    /// Preserve the military levy contract when an upgrade replaces a unit.
    pub fn replace_levied_unit(&mut self, previous: UnitId, replacement: UnitId) {
        self.operation(|this| {
            for levy in &mut this.state.diplomacy.levies {
                if let Some(id) = levy.units.iter_mut().find(|id| **id == previous) {
                    *id = replacement;
                    this.state.waypoints.clear();
                    this.runtime.changes.diplomacy_changed(
                        &mut this.state.derived,
                        levy.commander,
                        levy.city_state,
                    );
                    return;
                }
            }
        })
    }

    pub fn remove_levy(&mut self, index: usize) -> crate::state::diplomacy::Levy {
        self.operation(|this| {
            let levy = this.state.diplomacy.levies.remove(index);
            this.state.waypoints.clear();
            this.runtime.changes.diplomacy_changed(
                &mut this.state.derived,
                levy.commander,
                levy.city_state,
            );
            levy
        })
    }
}
