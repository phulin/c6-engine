use super::{Delta, UnitId, WorldMut};

impl WorldMut<'_> {
    /// Any ownership change ends this unit's temporary service. The
    /// provider's timer survives even if the entire cohort is lost.
    pub(super) fn detach_levy(&mut self, id: UnitId) {
        for levy in &mut self.state.diplomacy.levies {
            if let Some(pos) = levy.units.iter().position(|u| *u == id) {
                levy.units.remove(pos);
                self.deltas.push(Delta::DiplomacyChanged {
                    a: levy.commander,
                    b: levy.city_state,
                });
            }
        }
    }

    pub fn add_levy(&mut self, levy: crate::diplomacy::Levy) {
        self.deltas.push(Delta::DiplomacyChanged {
            a: levy.commander,
            b: levy.city_state,
        });
        self.state.diplomacy.levies.push(levy);
    }

    /// Preserve the military levy contract when an upgrade replaces a unit.
    pub fn replace_levied_unit(&mut self, previous: UnitId, replacement: UnitId) {
        for levy in &mut self.state.diplomacy.levies {
            if let Some(id) = levy.units.iter_mut().find(|id| **id == previous) {
                *id = replacement;
                self.deltas.push(Delta::DiplomacyChanged {
                    a: levy.commander,
                    b: levy.city_state,
                });
                return;
            }
        }
    }

    pub fn remove_levy(&mut self, index: usize) -> crate::diplomacy::Levy {
        let levy = self.state.diplomacy.levies.remove(index);
        self.deltas.push(Delta::DiplomacyChanged {
            a: levy.commander,
            b: levy.city_state,
        });
        levy
    }
}
