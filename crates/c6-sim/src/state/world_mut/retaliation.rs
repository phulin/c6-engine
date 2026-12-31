//! Incident latches for the current period of independence.
use super::*;
use crate::state::entities::Retaliation;

impl Retaliation {
    pub const LIMIT: usize = 10;
}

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
            // The signal visits layer zero in placement order and
            // retains the last occupant, even on a reoccupied plot.
            .filter(|(_, u)| u.plot == plot && self.state.rules().unit(u.kind).on_primary_layer())
            .max_by_key(|(id, _)| self.state.arrival_order(*id))
            .map(|(_, u)| u.owner);
        if let Some(owner) = owner {
            self.record_aggressor(plot, owner);
        }
    }

    // Transfer replaces the target district component even if the city
    // changes back before the next activation. Preserve the incident latch.
    pub(super) fn cancel_retaliation_targets(&mut self, target: CityId) {
        let homes = self
            .state
            .cities()
            .iter()
            .filter_map(|(id, c)| {
                (c.identity.independent.as_ref()?.retaliation.as_ref()?.city == target)
                    .then_some(id)
            })
            .collect::<Vec<_>>();
        for home in homes {
            self.clear_city_independent_retaliation(home);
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
        if origin
            .identity
            .independent
            .as_ref()
            .is_none_or(|f| f.retaliation.is_some())
        {
            return;
        }
        // Free Cities Raid has EnemyType WAR. Without a target plot,
        // StartMilitaryOperation cannot match the presumed enemy to a
        // war evaluator, even when allowInvalidStart is set.
        let Some(city) = self
            .state
            .players
            .get(attacker)
            .filter(|p| p.alive && self.state.is_at_war(origin.owner, attacker))
            .and_then(|p| p.cities_in_slot_order().next())
            .and_then(|id| self.state.cities.get(id))
        else {
            return;
        };
        let (city, plot) = (city.id, city.plot);
        // StartMilitaryOperation checks the FreeCitiesOperationLimits
        // CITY_ASSAULT capacity at the incident, before recruiting anyone.
        // A rejected trigger leaves this city's latch open.
        if self.state.players.get(origin.owner).is_some_and(|p| {
            p.cities
                .iter()
                .filter_map(|&id| {
                    self.state
                        .cities
                        .get(id)?
                        .identity
                        .independent
                        .as_ref()?
                        .retaliation
                        .as_ref()
                })
                .filter(|r| !r.cancelled)
                .count()
                >= Retaliation::LIMIT
        }) {
            return;
        }
        let rally = origin.plot;
        self.state.placements.independent_sequence += 1;
        let sequence = self.state.placements.independent_sequence;
        self.set_city_independent_retaliation(
            home,
            Some(Retaliation {
                sequence,
                attacker,
                city,
                plot,
                cancelled: false,
                rally,
                deployed: false,
                members: Vec::new(),
            }),
        );
    }
}
