use super::WorldMut;
use crate::state::espionage::{Assignment, Spy, Station};
use crate::state::intelligence::CitizenId;
use c6_core::{BitMask192, CityId, PlayerId};
impl WorldMut<'_> {
    fn spy(&self, owner: PlayerId, index: usize) -> Option<Spy> {
        *self.state.players.get(owner)?.espionage.spies.get(index)?
    }

    pub(crate) fn post_spy(&mut self, owner: PlayerId, index: usize, mut agent: Option<Spy>) {
        let Some(player) = self.state.players.get_mut(owner) else {
            return;
        };
        let Some(slot) = player.espionage.spies.get_mut(index) else {
            return;
        };
        if let Some(spy) = &mut agent {
            if spy.on_map() {
                self.state.placements.register(c6_rules::UnitDef::SPY);
            } else {
                spy.damage = 0;
            }
            spy.return_plot = spy
                .station
                .filter(|s| {
                    s.assignment
                        .is_some_and(|a| a.mission == crate::state::espionage::Mission::Travel)
                })
                .and_then(|s| {
                    self.state
                        .cities
                        .get(s.city)
                        .map(|c| c.plot)
                        .or(spy.return_plot)
                });
        }
        let old = std::mem::replace(slot, agent);
        player.place_spy_instance(index, old.map_or(0, |a| a.promotions.count()));
        self.spy_placement(owner, index as u16, old, false);
        self.refresh_player_effects(owner);
    }

    pub fn recruit_spy(&mut self, owner: PlayerId, spy: Spy) -> usize {
        let spies = &mut self
            .state
            .players
            .get_mut(owner)
            .expect("spy owner")
            .espionage
            .spies;
        let index = spies
            .iter()
            .position(Option::is_none)
            .unwrap_or(spies.len());
        if index == spies.len() {
            spies.push(None);
        }
        self.post_spy(owner, index, Some(spy));
        index
    }

    pub fn clear_spies(&mut self, owner: PlayerId) {
        let Some(p) = self.state.players.get(owner) else {
            return;
        };
        for i in 0..p.espionage.spies.len() {
            self.remove_spy(owner, i);
        }
    }

    pub fn remove_spy(&mut self, owner: PlayerId, index: usize) {
        if self.spy(owner, index).is_some() {
            self.post_spy(owner, index, None);
        }
    }
    pub fn set_spy_station(&mut self, owner: PlayerId, index: usize, station: Option<Station>) {
        if let Some(mut spy) = self.spy(owner, index) {
            spy.station = station;

            self.post_spy(owner, index, Some(spy));
        }
    }
    pub fn set_spy_assignment(
        &mut self,
        owner: PlayerId,
        index: usize,
        assignment: Option<Assignment>,
    ) {
        if let Some(mut spy) = self.spy(owner, index) {
            if let Some(station) = &mut spy.station {
                station.assignment = assignment;
            }

            self.post_spy(owner, index, Some(spy));
        }
    }
    pub fn set_spy_damage(&mut self, owner: PlayerId, index: usize, damage: i16) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.damage = if spy.on_map() { damage } else { 0 };
        }
    }
    pub fn set_spy_moves_spent(&mut self, owner: PlayerId, index: usize, moves_spent: bool) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.moves_spent = moves_spent;
        }
    }
    pub fn set_spy_escape(
        &mut self,
        owner: PlayerId,
        index: usize,
        escape: Option<crate::state::espionage::Escape>,
    ) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.escape = escape;
        }
    }
    pub fn set_spy_captured_by(
        &mut self,
        owner: PlayerId,
        index: usize,
        captured_by: Option<PlayerId>,
    ) {
        if let Some(mut spy) = self.spy(owner, index) {
            spy.captured_by = captured_by;

            self.post_spy(owner, index, Some(spy));
        }
    }
    pub fn set_spy_rank(&mut self, owner: PlayerId, index: usize, rank: u8) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.rank = rank;
            self.refresh_player_effects(owner);
        }
    }
    pub fn set_spy_citizen(&mut self, owner: PlayerId, index: usize, citizen: Option<CitizenId>) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.citizen = citizen;
        }
    }
    pub fn add_spy_promotion_choice(
        &mut self,
        owner: PlayerId,
        index: usize,
        promotion: c6_core::PromotionKind,
    ) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.promotions.insert(promotion.index());
            self.refresh_player_effects(owner);
        }
    }
    pub fn add_spy_promotion_choice_index(
        &mut self,
        owner: PlayerId,
        index: usize,
        promotion: usize,
    ) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.promotions.insert(promotion);
            self.refresh_player_effects(owner);
        }
    }
    pub fn add_spy_choice(
        &mut self,
        owner: PlayerId,
        index: usize,
        promotion: c6_core::PromotionKind,
    ) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.choices.insert(promotion.index());
        }
    }
    pub fn add_spy_choice_index(&mut self, owner: PlayerId, index: usize, choice: usize) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.choices.insert(choice);
        }
    }
    pub fn move_spy_station_city(&mut self, owner: PlayerId, index: usize, city: CityId) {
        if let Some(mut spy) = self.spy(owner, index) {
            if let Some(station) = &mut spy.station {
                station.city = city;
            }

            self.post_spy(owner, index, Some(spy));
        }
    }
    pub fn set_spy_choices(&mut self, owner: PlayerId, index: usize, choices: BitMask192) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.choices = choices;
        }
    }
    pub fn add_spy_promotion(
        &mut self,
        owner: PlayerId,
        index: usize,
        promotion: c6_core::PromotionKind,
    ) {
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.promotions.insert(promotion.index());
            spy.choices = BitMask192::default();
            spy.rank = spy.rank.saturating_add(1);
            spy.moves_spent = true;
            self.refresh_player_effects(owner);
        }
    }
    pub fn remove_captured_spies_named(
        &mut self,
        owner: PlayerId,
        citizen: CitizenId,
        captor: PlayerId,
    ) {
        let Some(player) = self.state.players.get_mut(owner) else {
            return;
        };
        for i in 0..player.espionage.spies.len() {
            if self.spy(owner, i).is_some_and(|a| {
                !a.on_map()
                    && a.citizen == Some(citizen)
                    && (a.captured_by.is_none() || a.captured_by == Some(captor))
            }) {
                self.remove_spy(owner, i);
            }
        }
    }
    pub fn clear_captured_spies(&mut self, owner: PlayerId) {
        let Some(player) = self.state.players.get_mut(owner) else {
            return;
        };
        for i in 0..player.espionage.spies.len() {
            if self
                .spy(owner, i)
                .is_some_and(|spy| spy.on_map() || spy.captured_by.is_some())
            {
                self.remove_spy(owner, i);
            }
        }
    }

    pub fn record_contact_knowledge(
        &mut self,
        observer: PlayerId,
        other: PlayerId,
        contact: crate::state::intelligence::Contact,
    ) {
        self.state.intelligence.record(observer, other, contact);
        self.refresh_player_effects(observer);
        self.refresh_player_effects(other);
    }
    pub fn record_citizen_name(&mut self, player: PlayerId, citizen: CitizenId) {
        self.state.intelligence.name(player, citizen);
        self.refresh_player_effects(player);
    }
    pub fn learn_gossip(
        &mut self,
        player: PlayerId,
        fact: crate::state::intelligence::KnownGossip,
    ) {
        self.state.intelligence.learn(player, fact);
        self.refresh_player_effects(player);
    }
    pub(crate) fn queue_gossip_candidate(
        &mut self,
        incident: crate::state::intelligence::Incident,
    ) {
        self.state.intelligence.candidates.push(incident);
    }
    pub fn clear_gossip_candidates(&mut self) {
        self.state.intelligence.candidates.clear();
    }
    pub fn record_wonder_sighting(
        &mut self,
        observer: PlayerId,
        fact: crate::state::intelligence::KnownWonder,
    ) {
        self.state
            .intelligence
            .observer_mut(observer)
            .wonders
            .push(fact);
        self.refresh_player_effects(observer);
    }
    pub fn record_disaster_sighting(
        &mut self,
        observer: PlayerId,
        fact: crate::state::intelligence::KnownDisaster,
    ) {
        let knowledge = self.state.intelligence.observer_mut(observer);
        if let Some(old) = knowledge
            .disasters
            .iter_mut()
            .find(|d| d.event.plot == fact.event.plot && d.event.source == fact.event.source)
        {
            *old = fact;
        } else {
            knowledge.disasters.push(fact);
        }
        self.refresh_player_effects(observer);
    }
    pub fn record_volcanic_activity(&mut self, plot: c6_core::PlotId, active: bool) {
        for i in 0..self.state.players.slot_count() {
            let observer = PlayerId::new(i as u32);
            if self.state.players.get(observer).is_some_and(|p| {
                p.alive
                    && p.kind == crate::state::PlayerKind::Major
                    && p.discovered.contains(plot.index())
            }) {
                let k = self.state.intelligence.observer_mut(observer);
                k.volcanic_activity.retain(|(p, _)| *p != plot);
                k.volcanic_activity.push((plot, active));
                self.refresh_player_effects(observer);
            }
        }
    }
    pub fn record_flood_protection(
        &mut self,
        plot: c6_core::PlotId,
        owner: PlayerId,
        severity: c6_rules::disasters::Severity,
    ) {
        for i in 0..self.state.players.slot_count() {
            let observer = PlayerId::new(i as u32);
            if self.state.players.get(observer).is_some_and(|p| {
                p.alive
                    && p.kind == crate::state::PlayerKind::Major
                    && p.discovered.contains(plot.index())
            }) {
                let k = self.state.intelligence.observer_mut(observer);
                k.flood_protection.retain(|(p, _, _)| *p != plot);
                k.flood_protection.push((plot, owner, severity));
                self.refresh_player_effects(observer);
            }
        }
    }
    pub fn assign_quest(&mut self, assignment: crate::state::quests::Assignment) {
        self.state.quests.assign(assignment);
        self.refresh_player_effects(assignment.actor);
        self.refresh_player_effects(assignment.minor);
    }
    pub fn finish_quest(&mut self, assignment: crate::state::quests::Assignment, success: bool) {
        self.state.quests.finish(assignment, success);
        self.refresh_player_effects(assignment.actor);
        self.refresh_player_effects(assignment.minor);
    }
    pub fn cleanup_quests(&mut self) {
        self.state.quests.cleanup();
    }
    pub fn cancel_quests_for(&mut self, player: PlayerId) {
        self.state.quests.cancel_for(player);
        self.refresh_player_effects(player);
    }
}
