use super::PlayerView;
use c6_core::{BeliefId, ReligionId, UnitId};
use c6_sim::progression;

impl<'a> PlayerView<'a> {
    /// Founded beliefs are public. The choices still owed and the nominated
    /// holy city before founding are private to the activating player.
    pub fn religion_beliefs(&self, id: ReligionId) -> impl Iterator<Item = BeliefId> + '_ {
        self.world
            .state()
            .religions()
            .get(id)
            .into_iter()
            .flat_map(|r| {
                self.world
                    .state()
                    .players()
                    .get(r.founder)
                    .into_iter()
                    .flat_map(move |p| {
                        p.religion_progress
                            .belief_order
                            .into_iter()
                            .flatten()
                            .filter_map(move |class| r.belief(class))
                    })
            })
    }

    pub fn pending_religions(&self) -> impl Iterator<Item = c6_rules::ReligionKind> + '_ {
        let selecting = progression::religion::can_define_religion(self.world.state(), self.actor);
        self.world
            .state()
            .available_religions()
            .filter(move |_| selecting)
    }

    pub fn pending_beliefs(&self) -> impl Iterator<Item = BeliefId> + '_ {
        self.rules()
            .beliefs
            .iter()
            .map(|b| b.id)
            .filter(move |&id| {
                progression::religion::can_add_belief(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    id,
                )
                .is_ok()
            })
    }

    pub fn can_evangelize(&self, apostle: UnitId) -> bool {
        progression::religion::can_earn_belief(
            self.rules(),
            self.world.state(),
            self.actor,
            apostle,
        )
        .is_ok()
    }

    pub fn religion_identity(
        &self,
        id: c6_core::ReligionId,
    ) -> Option<&'a c6_rules::ReligionIdentity> {
        self.world.state().religion_identity(id)
    }

    /// Free icons in selection order for this player's eligible Prophet.
    pub fn founding_religions(
        &self,
        prophet: UnitId,
    ) -> impl Iterator<Item = c6_rules::ReligionKind> + '_ {
        let eligible = progression::religion::founding_site(
            self.rules(),
            self.world.state(),
            self.actor,
            prophet,
        )
        .is_ok();
        self.world
            .state()
            .available_religions()
            .filter(move |_| eligible)
    }

    /// One follower and one other non-pantheon class are required at founding.
    pub fn founding_beliefs(&self, prophet: UnitId) -> impl Iterator<Item = BeliefId> + '_ {
        let eligible = progression::religion::founding_site(
            self.rules(),
            self.world.state(),
            self.actor,
            prophet,
        )
        .is_ok();
        self.rules()
            .beliefs
            .iter()
            .filter(move |b| {
                eligible
                    && b.kind != c6_rules::BeliefKind::Pantheon
                    && !progression::religion::belief_claimed(self.world.state(), b.id)
            })
            .map(|b| b.id)
    }

    pub fn can_launch_inquisition(&self, apostle: UnitId) -> bool {
        progression::religion::can_launch_inquisition(
            self.rules(),
            self.world.state(),
            self.actor,
            apostle,
        )
    }

    /// The last city religion estimate, including a pending refresh.
    /// The foreign sources that contributed to the total remain private.
    pub fn next_religion(&self, city: c6_core::CityId) -> Option<c6_sim::state::NextReligion> {
        Some(self.own_city(city)?.next_religion)
    }

    pub fn forecast_spread(&self, unit: UnitId) -> Option<progression::religion::SpreadForecast> {
        progression::religion::forecast_spread(self.rules(), self.world.state(), self.actor, unit)
    }

    pub fn evangelizable_beliefs(&self, apostle: UnitId) -> impl Iterator<Item = BeliefId> + '_ {
        self.rules()
            .beliefs
            .iter()
            .map(|b| b.id)
            .filter(move |&id| {
                progression::religion::can_evangelize(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    apostle,
                    id,
                )
                .is_ok()
            })
    }

    /// Minimum Faith in hundredths for founding a pantheon on this game speed.
    pub fn pantheon_cost(&self) -> i64 {
        progression::religion::pantheon_cost(self.world.state())
    }

    pub fn available_pantheons(&self) -> Vec<BeliefId> {
        if self.player.pantheon.is_some() || self.player.faith < self.pantheon_cost() {
            return Vec::new();
        }
        self.rules()
            .beliefs
            .iter()
            .filter(|b| {
                progression::religion::can_found_pantheon(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    b.id,
                )
                .is_ok()
            })
            .map(|b| b.id)
            .collect()
    }
}
