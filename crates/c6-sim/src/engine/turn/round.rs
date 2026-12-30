//! XP2 game components run in order once per roster wrap.
use super::{Simulator, diplomacy, progression};

impl Simulator {
    /// One world turn, before Congress ballots or any player activation.
    pub(super) fn begin_world_turn(&mut self) {
        let mut w = self.world_mut();

        diplomacy::sessions::close_all(&mut w);
        w.begin_world_turn();
        crate::climate::warming(&mut w);

        // Lapsed claims use the outgoing era's prices. Their quest rewards
        // can establish suzerainty and reveal new contacts in that era.
        let past = w.state().great_people().past.len();
        progression::great_people::begin_round(&mut w);
        if w.state().great_people().past.len() != past {
            super::align_minors(&mut w);
        }

        progression::religion::select_pantheon_founder(&mut w);
        // Completions through recruitment enter the exclusion list now.
        // Later awards, including alliance eurekas, wait until next round.
        if w.state().quests().needs_cleanup() {
            w.quests_mut().cleanup();
        }

        crate::climate::advance_events(&mut w);

        // Climate events can alter sight while the old treaty is still
        // active. Resolve new alliances before diplomacy removes it.
        super::align_minors(&mut w);

        diplomacy::deals::start_round(&mut w);
        // Alliance boosts can complete an envoy quest after cleanup.
        // Inherited wars must cancel opposing quests before era refresh.
        super::align_minors(&mut w);
        crate::economy::luxuries::monopolies::record(&mut w);
        self.settle_round_boundary();
    }

    /// Round boundary for the world era and Congress.
    pub(super) fn settle_round_boundary(&mut self) {
        let mut w = self.world_mut();
        diplomacy::decay_grievances(&mut w);

        progression::ages::begin_round(&mut w);
        diplomacy::congress::emergency::settle(&mut w);
        diplomacy::congress::competitions::settle(&mut w);

        diplomacy::award_favor(&mut w);
        if w.state().world_era() >= c6_rules::Era::Medieval {
            diplomacy::congress::advance(&mut w);
        }

        self.finish_action();
    }
}
