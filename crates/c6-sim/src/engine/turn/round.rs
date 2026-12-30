//! XP2 game components run in order once per roster wrap.
use super::{GameEvent, Simulator, diplomacy, income, progression, report_expiring_dedications};

impl Simulator {
    /// One world turn, before Congress ballots or any player activation.
    pub(super) fn begin_world_turn(&mut self, events: &mut Vec<GameEvent>) {
        let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);

        diplomacy::sessions::close_all(&mut w);
        w.begin_world_turn();
        crate::climate::warming(&self.rules, &mut w);

        // Lapsed claims use the outgoing era's prices. Their quest rewards
        // can establish suzerainty and reveal new contacts in that era.
        let past = w.state().great_people().past.len();
        progression::great_people::begin_round(&self.rules, &mut w);
        if w.state().great_people().past.len() != past {
            super::align_minors(&self.rules, &mut w, events);
        }

        progression::religion::select_pantheon_founder(&mut w);
        // Completions through recruitment enter the exclusion list now.
        // Later awards, including alliance eurekas, wait until next round.
        if w.state().quests().needs_cleanup() {
            w.edit_quests(|log| log.cleanup());
        }
        income::report_progress(&mut w, events);
        crate::climate::advance_events(&self.rules, &mut w, events);
        income::report_progress(&mut w, events);
        // Climate events can alter sight while the old treaty is still
        // active. Resolve new alliances before diplomacy removes it.
        super::align_minors(&self.rules, &mut w, events);

        diplomacy::deals::start_round(&self.rules, self.stock_ids, &mut w, events);
        // Alliance boosts can complete an envoy quest after cleanup.
        // Inherited wars must cancel opposing quests before era refresh.
        super::align_minors(&self.rules, &mut w, events);
        crate::economy::luxuries::monopolies::record(&self.rules, &mut w);
        self.settle_round_boundary(events);
    }

    /// Round boundary for the world era and Congress.
    pub(super) fn settle_round_boundary(&mut self, events: &mut Vec<GameEvent>) {
        let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
        diplomacy::decay_grievances(&self.rules, &mut w);

        // Report the last outgoing awards before expiring dedications.
        income::report_progress(&mut w, events);
        let scheduled = w.state().era_transition_turn();
        if scheduled.is_some_and(|t| w.state().turn() >= t) {
            report_expiring_dedications(w.state(), events);
        }
        let ages = progression::ages::begin_round(&self.rules, &mut w);
        if scheduled.is_none()
            && let Some(transition_turn) = w.state().era_transition_turn()
        {
            events.push(GameEvent::EraCountdownStarted { transition_turn });
        }
        for (player, age) in ages {
            events.push(GameEvent::AgeStarted {
                player,
                age,
                era: w.state().world_era(),
            });
        }

        diplomacy::congress::emergency::settle(&self.rules, self.stock_ids, &mut w, events);
        diplomacy::congress::competitions::settle(&self.rules, &mut w, events);
        income::report_progress(&mut w, events);
        diplomacy::award_favor(&self.rules, &mut w);
        if w.state().world_era() >= c6_rules::Era::Medieval {
            diplomacy::congress::advance_with_rules(&self.rules, &mut w, events);
        }

        self.finish_action(events);
    }
}
