//! Player-private diplomatic intelligence. No unfiltered incident queue
//! or foreign observation records are exposed to the observer.
use crate::PlayerView;
use c6_core::PlayerId;
use c6_state::intelligence::{Contact, Report, Visibility};

impl<'a> PlayerView<'a> {
    pub fn diplomatic_sources(&self, other: PlayerId) -> Option<Visibility> {
        self.has_met(other).then(|| {
            c6_sim::diplomacy::intelligence::sources(self.rules, self.state, self.actor, other)
        })
    }
    /// Last attribution as of our own deactivation. Live combat uses current sources.
    pub fn gossip_contact(&self, other: PlayerId) -> Option<Contact> {
        self.state.intelligence().contact(self.actor, other)
    }
    pub fn gossip_reports(&self) -> &'a [Report] {
        self.state.intelligence().reports(self.actor)
    }
}
