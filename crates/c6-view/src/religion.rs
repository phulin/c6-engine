use super::PlayerView;
use c6_core::BeliefId;
use c6_sim::progression;

impl<'a> PlayerView<'a> {
    pub fn pending_religions(&self) -> impl Iterator<Item = c6_rules::ReligionKind> + '_ {
        let selecting = progression::religion::can_define_religion(self.sim.state(), self.actor);
        self.sim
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
                    self.sim.state(),
                    self.actor,
                    id,
                )
                .is_ok()
            })
    }

    /// Minimum Faith in hundredths for founding a pantheon on this game speed.
    pub fn pantheon_cost(&self) -> i64 {
        progression::religion::pantheon_cost(self.sim.state())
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
                    self.sim.state(),
                    self.actor,
                    b.id,
                )
                .is_ok()
            })
            .map(|b| b.id)
            .collect()
    }
}
