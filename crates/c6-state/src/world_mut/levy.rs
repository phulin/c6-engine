use super::{GameState, PlayerId, UnitId, WorldMut};
use c6_core::PlotId;

impl GameState {
    pub fn usurpation_notices(
        &self,
        owner: PlayerId,
    ) -> impl Iterator<Item = (PlayerId, Option<PlotId>)> + '_ {
        self.usurpations
            .iter()
            .filter_map(move |&(player, target, location)| {
                (owner == player).then_some((target, location))
            })
    }
}

impl<S: crate::WorldSystems> WorldMut<'_, S> {
    /// UpdateSuzerain targets the minor itself, even without a capital.
    /// Instance::IsDuplicate compares both target and original location.
    pub fn report_usurpation(&mut self, player: PlayerId, minor: PlayerId) {
        if !self
            .state
            .players()
            .get(player)
            .is_some_and(|p| p.human_difficulty.is_some())
        {
            return;
        }
        let location = self
            .state
            .players()
            .get(minor)
            .and_then(|p| self.state.cities().get(p.capital))
            .map(|c| c.plot);
        let notice = (player, minor, location);
        if !self.state.usurpations.contains(&notice) {
            self.state.usurpations.push(notice);
            self.systems.invalidate_navigation();
        }
    }

    pub fn dismiss_usurpation(
        &mut self,
        player: PlayerId,
        minor: PlayerId,
        location: Option<PlotId>,
    ) {
        if let Some(index) = self
            .state
            .usurpations
            .iter()
            .position(|&notice| notice == (player, minor, location))
        {
            self.state.usurpations.remove(index);
            self.systems.invalidate_navigation();
        }
    }
}

impl<S: crate::WorldSystems> WorldMut<'_, S> {
    /// Any ownership change ends this unit's temporary service. The
    /// provider's timer survives even if the entire cohort is lost.
    pub(super) fn detach_levy(&mut self, id: UnitId) {
        for levy in &mut self.state.diplomacy.levies {
            if let Some(pos) = levy.units.iter().position(|u| *u == id) {
                levy.units.remove(pos);
                self.state.waypoints.clear();
                self.systems.invalidate_navigation();
                self.systems
                    .output()
                    .diplomacy_changed(levy.commander, levy.city_state);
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
            self.systems.invalidate_navigation();
            self.systems
                .output()
                .diplomacy_changed(levy.commander, levy.city_state);
        }
    }

    pub fn add_levy(&mut self, levy: crate::diplomacy::Levy) {
        self.state.waypoints.clear();
        self.systems.invalidate_navigation();
        self.systems
            .output()
            .diplomacy_changed(levy.commander, levy.city_state);
        self.state.diplomacy.levies.push(levy);
    }

    /// Preserve the military levy contract when an upgrade replaces a unit.
    pub fn replace_levied_unit(&mut self, previous: UnitId, replacement: UnitId) {
        for levy in &mut self.state.diplomacy.levies {
            if let Some(id) = levy.units.iter_mut().find(|id| **id == previous) {
                *id = replacement;
                self.state.waypoints.clear();
                self.systems.invalidate_navigation();
                self.systems
                    .output()
                    .diplomacy_changed(levy.commander, levy.city_state);
                return;
            }
        }
    }

    pub fn remove_levy(&mut self, index: usize) -> crate::diplomacy::Levy {
        let levy = self.state.diplomacy.levies.remove(index);
        self.state.waypoints.clear();
        self.systems.invalidate_navigation();
        self.systems
            .output()
            .diplomacy_changed(levy.commander, levy.city_state);
        levy
    }
}
