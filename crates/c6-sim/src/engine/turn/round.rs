//! XP2 game components run in order once per roster wrap.
use super::{GameEvent, Simulator, diplomacy, progression, report_expiring_dedications};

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
            w.edit_quests(|log| log.cleanup());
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

        // Report the last outgoing awards before expiring dedications.

        let scheduled = w.state().era_transition_turn();
        if scheduled.is_some_and(|t| w.state().turn() >= t) {
            report_expiring_dedications(&mut w);
        }
        let ages = progression::ages::begin_round(&mut w);
        if scheduled.is_none()
            && let Some(transition_turn) = w.state().era_transition_turn()
        {
            w.notify(GameEvent::EraCountdownStarted { transition_turn });
        }
        for (player, age) in ages {
            w.notify(GameEvent::AgeStarted {
                player,
                age,
                era: w.state().world_era(),
            });
        }

        diplomacy::congress::emergency::settle(&mut w);
        diplomacy::congress::competitions::settle(&mut w);

        diplomacy::award_favor(&mut w);
        if w.state().world_era() >= c6_rules::Era::Medieval {
            diplomacy::congress::advance(&mut w);
        }

        self.finish_action();
    }
}
