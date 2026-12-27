//! Player-private diplomatic intelligence. No unfiltered incident queue
//! or foreign observation records are exposed to the observer.
use crate::PlayerView;
use c6_core::{CityId, PlayerId, PlotId};
use c6_state::intelligence::{Contact, Report, Visibility};

impl<'a> PlayerView<'a> {
    /// Operations resolved by our own agents, including lost and captive agents.
    pub fn spy_history(&self) -> &'a [c6_state::espionage::MissionRecord] {
        self.player.espionage.missions()
    }

    pub fn diplomatic_sources(&self, other: PlayerId) -> Option<Visibility> {
        (self.has_met(other) && self.player.alive && self.state.players().get(other)?.alive).then(
            || c6_sim::diplomacy::intelligence::sources(self.rules, self.state, self.actor, other),
        )
    }
    /// Last attribution as of our own deactivation. Live combat uses current sources.
    pub fn gossip_contact(&self, other: PlayerId) -> Option<Contact> {
        self.state.intelligence().contact(self.actor, other)
    }
    pub fn gossip_reports(&self) -> &'a [Report] {
        self.state.intelligence().reports(self.actor)
    }

    /// Surveyed city centers in plot order. Amani may be posted under fog.
    /// Keep the last known owner and city ID until the plot is seen again.
    pub fn remembered_city_state_centers(
        &self,
        minor: PlayerId,
    ) -> impl Iterator<Item = (PlotId, CityId)> + '_ {
        let known = self.city_state(minor).is_some();
        self.player.discovered.iter_ones().filter_map(move |i| {
            let plot = self.player.remembered[i];
            (known
                && plot.owner() == Some(minor)
                && plot.district_kind == self.stock_ids.city_center)
                .then_some((PlotId::new(i as u32), plot.district_city?))
        })
    }
}
