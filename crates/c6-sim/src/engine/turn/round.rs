//! XP2 game components run in order once per roster wrap.
use super::{GameEvent, Simulator, diplomacy, income, progression, report_expiring_dedications};

impl Simulator {
    /// One world turn, before Congress ballots or any player activation.
    pub(super) fn begin_world_turn(&mut self, events: &mut Vec<GameEvent>) {
        let mut world = self.state.world_mut(&mut self.deltas);
        diplomacy::sessions::close_all(&mut world);
        world.begin_world_turn();
        crate::climate::warming(&self.rules, &mut world);

        // Lapsed claims use the outgoing era's prices. Their quest rewards
        // can establish suzerainty and reveal new contacts in that era.
        let past = world.state().great_people().past.len();
        progression::great_people::begin_round(&self.rules, &mut world);
        if world.state().great_people().past.len() != past {
            self.align_minor_changes(0, false, events);
            self.resolve_arrivals();
            self.runtime
                .sync_spatial(&self.rules, &self.state, &mut self.deltas);
            self.publish_contact_effects(events);
        }

        let after_claims = self.deltas.entries().len();
        let mut world = self.state.world_mut(&mut self.deltas);
        progression::religion::select_pantheon_founder(&mut world);
        // Completions through recruitment enter the exclusion list now.
        // Later awards, including alliance eurekas, wait until next round.
        if world.state().quests().needs_cleanup() {
            world.edit_quests(|log| log.cleanup());
        }
        income::report_progress(&mut world, events);
        crate::climate::advance_events(&self.rules, &mut world, events);
        income::report_progress(&mut world, events);
        // Climate events can alter sight while the old treaty is still
        // active. Publish them before the diplomacy component removes it.
        self.align_minor_changes(after_claims, false, events);
        self.resolve_arrivals();
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
        self.publish_contact_effects(events);
        let before_deals = self.deltas.entries().len();
        let mut world = self.state.world_mut(&mut self.deltas);
        diplomacy::deals::start_round(&self.rules, self.stock_ids, &mut world, events);
        // Alliance boosts can complete an envoy quest after cleanup.
        // Inherited wars must cancel opposing quests before era refresh.
        self.align_minor_changes(before_deals, false, events);
        self.resolve_arrivals();
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
        self.publish_contact_effects(events);
        crate::economy::luxuries::monopolies::record(
            &self.rules,
            &mut self.state.world_mut(&mut self.deltas),
        );
        self.settle_round_boundary(events);
    }

    /// Round boundary for the world era and Congress.
    pub(super) fn settle_round_boundary(&mut self, events: &mut Vec<GameEvent>) {
        diplomacy::decay_grievances(&self.rules, &mut self.state.world_mut(&mut self.deltas));
        let mut world = self.state.world_mut(&mut self.deltas);
        // Publish the last outgoing awards before expiring dedications.
        income::report_progress(&mut world, events);
        let scheduled = world.state().era_transition_turn();
        if scheduled.is_some_and(|t| world.state().turn() >= t) {
            report_expiring_dedications(world.state(), events);
        }
        let ages = progression::ages::begin_round(&self.rules, &mut world);
        if scheduled.is_none()
            && let Some(transition_turn) = world.state().era_transition_turn()
        {
            events.push(GameEvent::EraCountdownStarted { transition_turn });
        }
        for (player, age) in ages {
            events.push(GameEvent::AgeStarted {
                player,
                age,
                era: world.state().world_era(),
            });
        }

        diplomacy::congress::emergency::settle(&self.rules, self.stock_ids, &mut world, events);
        diplomacy::congress::competitions::settle(&self.rules, &mut world, events);
        income::report_progress(&mut world, events);
        diplomacy::award_favor(&self.rules, &mut world);
        if self.state.world_era() >= c6_rules::Era::Medieval {
            let mut world = self.state.world_mut(&mut self.deltas);
            diplomacy::congress::advance_with_rules(&self.rules, &mut world, events);
        }

        self.settle_after_action(events);
    }
}
