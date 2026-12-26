//! Incident latches for the current period of independence.
use super::*;
use crate::entities::Retaliation;

impl WorldMut<'_> {
    /// XP2 considers the occupant on the improvement or district when
    /// pillaged. For a building the event carries the city center.
    pub(super) fn pillage_incident(&mut self, plot: PlotId) {
        let Some(city) = self.state.board.city_owner(plot) else {
            return;
        };
        if self
            .state
            .cities
            .get(city)
            .is_none_or(|c| c.identity.independent.is_none())
        {
            return;
        }
        let owner = self
            .state
            .units
            .iter()
            .filter(|(_, u)| u.plot == plot)
            .map(|(_, u)| u.owner)
            .last();
        if let Some(owner) = owner {
            self.record_aggressor(plot, owner);
        }
    }

    /// Remember the aggressor's first city at the incident, even when it
    /// lies in fog. Recruitment and movement are subsequent NPC commands.
    pub fn record_aggressor(&mut self, plot: PlotId, attacker: PlayerId) {
        let Some(home) = self.state.board.city_owner(plot) else {
            return;
        };
        let Some(origin) = self.state.cities.get(home) else {
            return;
        };
        if origin.owner == attacker
            || origin
                .identity
                .independent
                .as_ref()
                .is_none_or(|f| f.retaliation.is_some())
        {
            return;
        }
        let Some(&city) = self
            .state
            .players
            .get(attacker)
            .and_then(|p| p.cities.first())
        else {
            return;
        };
        let Some(plot) = self.state.cities.get(city).map(|c| c.plot) else {
            return;
        };
        self.edit_city(home, |c| {
            c.identity.independent.as_mut().unwrap().retaliation = Some(Retaliation {
                attacker,
                city,
                plot,
                members: None,
            });
        });
    }
}
