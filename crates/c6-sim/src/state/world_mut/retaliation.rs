//! Incident latches for the current period of independence.
use super::*;
use crate::state::entities::Retaliation;

impl Retaliation {
    pub const LIMIT: usize = 10;
}

impl WorldMut<'_> {
    pub fn edit_free_city_research<T>(
        &mut self,
        edit: impl FnOnce(&mut crate::state::game::FreeCityResearch) -> T,
    ) -> T {
        edit(&mut self.state.free_city_research)
    }

    pub fn activate_free_city_research(&mut self, owner: PlayerId) {
        self.operation(|this| {
            assert_eq!(
                this.state.players.get(owner).unwrap().kind,
                crate::state::PlayerKind::FreeCities
            );
            let progress = this.edit_free_city_research(std::mem::take);
            this.edit_player(owner, |p| {
                for (tech, amount) in progress.technologies {
                    p.set_tech_progress_precise(tech.index(), amount);
                }
                for (civic, amount) in progress.civics {
                    p.set_civic_progress_precise(civic.index(), amount);
                }
                let culture = p.lifetime_culture_precise() + progress.lifetime_culture;
                p.set_lifetime_culture_precise(culture);
            });
        })
    }

    /// XP2 considers the occupant on the improvement or district when
    /// pillaged. For a building the event carries the city center.
    pub(super) fn pillage_incident(&mut self, plot: PlotId) {
        self.operation(|this| {
            let Some(city) = this.state.board.city_owner(plot) else {
                return;
            };
            if this
                .state
                .cities
                .get(city)
                .is_none_or(|c| c.identity.independent.is_none())
            {
                return;
            }
            let owner = this
                .state
                .units
                .iter()
                // The signal visits layer zero in placement order and
                // retains the last occupant, even on a reoccupied plot.
                .filter(|(_, u)| u.plot == plot && this.rules.unit(u.kind).on_primary_layer())
                .max_by_key(|(id, _)| this.state.arrival_order(*id))
                .map(|(_, u)| u.owner);
            if let Some(owner) = owner {
                this.record_aggressor(plot, owner);
            }
        })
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
            self.edit_city(home, |c| {
                let raid = c
                    .identity
                    .independent
                    .as_mut()
                    .unwrap()
                    .retaliation
                    .as_mut()
                    .unwrap();
                raid.cancelled = true;
                raid.waiting = None;
                raid.members = Some(Vec::new());
            });
        }
    }

    /// Remember the aggressor's first city at the incident, even when it
    /// lies in fog. Recruitment and movement are subsequent NPC commands.
    pub fn record_aggressor(&mut self, plot: PlotId, attacker: PlayerId) {
        self.operation(|this| {
            let Some(home) = this.state.board.city_owner(plot) else {
                return;
            };
            let Some(origin) = this.state.cities.get(home) else {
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
            // StartMilitaryOperation checks the FreeCitiesOperationLimits
            // CITY_ASSAULT capacity at the incident, before recruiting anyone.
            // A rejected trigger leaves this city's latch open.
            if this.state.players.get(origin.owner).is_some_and(|p| {
                p.cities
                    .iter()
                    .filter_map(|&id| {
                        this.state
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
            let Some(city) = this
                .state
                .players
                .get(attacker)
                .and_then(|p| p.cities_in_slot_order().next())
            else {
                return;
            };
            let Some(plot) = this.state.cities.get(city).map(|c| c.plot) else {
                return;
            };
            this.state.placements.independent_sequence += 1;
            let sequence = this.state.placements.independent_sequence;
            this.edit_city(home, |c| {
                c.identity.independent.as_mut().unwrap().retaliation = Some(Retaliation {
                    sequence,
                    attacker,
                    city,
                    plot,
                    cancelled: false,
                    waiting: None,
                    members: None,
                });
            });
        })
    }
}
