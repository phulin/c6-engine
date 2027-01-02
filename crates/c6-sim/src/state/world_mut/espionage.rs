//! Spy roster changes and displacement on changes of sovereignty.
use super::WorldMut;
use crate::state::espionage::{
    Espionage, Mission, MissionRecord, Outcome, Spy, SpyFact, SpyIntel, Station,
};
use c6_core::{CityId, PlayerId};

use crate::state::espionage::Assignment;
use crate::state::intelligence::CitizenId;
use c6_core::BitMask192;
impl WorldMut<'_> {
    pub(crate) fn assess_partisans(&mut self, actor: PlayerId) {
        let Some(p) = self.state().players().get(actor) else {
            return;
        };
        if p.kind == crate::state::PlayerKind::Major && !p.cities.is_empty() {
            let equipment = crate::espionage::partisan_equipment(self.state(), p);
            self.state
                .players
                .get_mut(actor)
                .unwrap()
                .espionage
                .partisans = equipment;
        }
    }

    pub fn learn_spy_fact(&mut self, player: PlayerId, city: CityId, kind: SpyFact) {
        if let Some(p) = self.state.players.get_mut(player) {
            Espionage::learn(
                &mut p.espionage.intel,
                SpyIntel {
                    turn: self.state.turn,
                    city,
                    kind,
                },
            );
        }
    }

    pub fn record_spy_mission(&mut self, player: PlayerId, record: MissionRecord) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        // A repeat replaces the previous assessment for the same agent
        // and posting. The current attempt must survive its escape choice.
        let missions = &mut p.espionage.missions;
        missions.retain(|m| {
            !(m.citizen == record.citizen
                && m.city == record.city
                && m.target == record.target
                && m.ownership_generation == record.ownership_generation
                && m.mission == record.mission
                && m.loot == record.loot
                && m.plot == record.plot)
        });
        missions.push(record);
    }

    pub fn record_spy_escape(
        &mut self,
        player: PlayerId,
        spy: Spy,
        post: Station,
        outcome: Outcome,
        level: u8,
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let Some(job) = post.assignment else { return };
        let Some(city) = self
            .state
            .cities
            .get(post.city)
            .filter(|c| c.owner == post.owner)
        else {
            return;
        };
        if let Some(record) = p.espionage.missions.iter_mut().rev().find(|record| {
            record.citizen == spy.citizen
                && record.mission == job.mission
                && record.target == post.owner
                && record.city == post.city
                && record.ownership_generation == city.ownership_generation
        }) {
            record.escape = Some(outcome);
            record.level = record.level.max(level);
        }
    }

    /// ArmyKnowledge removes an entry on the tick after it reaches age 21.
    /// Observations during production and combat do not age other entries.
    pub fn observe_armies(&mut self, player: PlayerId, ids: &[c6_core::UnitId], activation: bool) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        if !p.alive {
            return;
        }
        let reports = &mut p.espionage.armies;
        let changed = activation && !reports.is_empty();
        if changed {
            reports.retain_mut(|report| {
                if report.age >= 21 {
                    return false;
                }
                report.age += 1;
                true
            });
        }
        for &unit in ids {
            let Some(u) = self.state.units.get(unit) else {
                continue;
            };
            let report = crate::state::espionage::ArmyReport {
                unit,
                owner: u.owner,
                kind: u.kind,
                plot: u.plot,
                age: 0,
                damage: crate::state::Unit::MAX_HP - u.hp.max(0),
                formation: u.formation,
            };
            match reports
                .binary_search_by_key(&(unit, u.owner, u.kind), |r| (r.unit, r.owner, r.kind))
            {
                Ok(i) => reports[i] = report,
                Err(i) => reports.insert(i, report),
            }
        }
    }

    /// The damage signal supplies the attacker to the defender even
    /// without continuing sight. Save the event location, never a live lookup.
    pub fn record_contact(&mut self, player: PlayerId, attacker: c6_core::UnitId) {
        let Some(u) = self.state.units.get(attacker) else {
            return;
        };
        let side = self.state.players.get(u.owner).unwrap().kind;
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        if !p.alive
            || !matches!(
                p.kind,
                crate::state::PlayerKind::CityState | crate::state::PlayerKind::FreeCities
            )
        {
            return;
        }
        let items = &mut p.espionage.contacts;
        let event = crate::state::espionage::CombatContact {
            damage: crate::state::Unit::MAX_HP - u.hp.max(0),
            formation: u.formation,
            owner: u.owner,
            unit: u.id,
            kind: u.kind,
            side,
            plot: u.plot,
        };
        let key = |c: &crate::state::espionage::CombatContact| (c.owner, c.kind, c.unit);
        match items.binary_search_by_key(&key(&event), key) {
            Ok(i) if items[i] == event => return,
            Ok(i) => items[i] = event,
            Err(i) => items.insert(i, event),
        }
    }

    pub fn clear_contacts(&mut self, player: PlayerId) {
        if let Some(p) = self.state.players.get_mut(player)
            && !p.espionage.contacts.is_empty()
        {
            p.espionage.contacts.clear();
        }
    }

    pub fn forget_army(&mut self, defeated: PlayerId) {
        for (player, p) in self.state.players.iter_mut() {
            let reports = &mut p.espionage.armies;
            reports.retain(|r| r.owner != defeated && player != defeated);
            let contacts = &mut p.espionage.contacts;
            contacts.retain(|r| r.owner != defeated && player != defeated);
        }
    }

    pub fn add_spy_sources(&mut self, player: PlayerId, owner: PlayerId, city: CityId, until: u32) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        p.espionage.sources.retain(|&(_, at, _)| at != city);
        p.espionage.sources.push((owner, city, until));
    }

    pub fn expire_spy_sources(&mut self, player: PlayerId) {
        let turn = self.state.turn;
        if let Some(p) = self.state.players.get_mut(player)
            && p.espionage.needs_expiry(turn)
        {
            p.espionage.sources.retain(|&(_, _, until)| until > turn);
        }
    }

    /// PlayerDefeated clears the prison but never calls RemoveOffMapSpy.
    /// Keep the capacity charge independent of the replacement unit.
    pub fn strand_spy_record(&mut self, player: PlayerId, index: usize) {
        let p = self.state.players.get_mut(player).unwrap();
        let agent = p.espionage.spies[index].unwrap();
        debug_assert!(agent.captured_by.is_some());
        p.espionage.stranded.push(agent.citizen);
    }

    pub fn remove_stranded_records(
        &mut self,
        player: PlayerId,
        citizen: crate::state::intelligence::CitizenId,
    ) {
        let p = self.state.players.get_mut(player).unwrap();
        let records = &mut p.espionage.stranded;
        records.retain(|&name| name != Some(citizen));
    }

    pub(crate) fn forget_placed_sight(
        &mut self,
        owner: PlayerId,
        member: crate::state::UnitInstance,
    ) {
        self.state
            .placed_sight
            .retain(|p| p.owner != owner || p.member != member);
    }

    pub fn replace_placed_sight(&mut self, records: Vec<crate::state::reports::PlacedSight>) {
        self.state.placed_sight = records;
    }

    pub(super) fn spy_placement(
        &mut self,
        owner: PlayerId,
        index: u16,
        old: Option<Spy>,
        displaced: bool,
    ) {
        let new = self
            .state
            .players
            .get(owner)
            .unwrap()
            .espionage
            .spies
            .get(usize::from(index))
            .copied()
            .flatten();
        let station = |agent: Option<Spy>| agent.filter(Spy::on_map)?.station;
        let mut before = station(old);
        let after = station(new);
        if before == after {
            return;
        }
        // A city transfer has replaced the owner before ending assignments.
        if displaced
            && let Some(at) = &mut before
            && let Some(c) = self.state.cities.get(at.city)
        {
            at.owner = c.owner;
        }
        let plot = |at| crate::state::espionage::post_plot(self.state, at);
        let from = before.and_then(plot);
        let to = after.and_then(plot);
        // Counterspy starts with Placement::Set, and deactivation
        // jumps to the city center even when the spy is already there.
        let mission = |post: Option<Station>| post?.assignment.map(|a| a.mission);
        let replaces = from.is_some()
            && (mission(before).is_some() && mission(after).is_none()
                || mission(before).is_none()
                    && matches!(
                        mission(after),
                        Some(Mission::Counterspy | Mission::GuardDistrict(_))
                    ));
        if (from != to || replaces) && to.is_some() {
            self.state.placements.serial += 1;
            self.state.players.get_mut(owner).unwrap().espionage.spies[index as usize]
                .as_mut()
                .unwrap()
                .arrival = self.state.placements.serial;
        }
        if !self.runtime.is_live() {
            return;
        }
        let current = self.spy(owner, index as usize);
        self.runtime
            .contacts
            .place(owner, index, if displaced { current } else { old }, current);
        if from != to || replaces {
            if let Some(plot) = to {
                crate::engine::arrivals::arrive(self, None, from, plot);
            }
            crate::visibility::units::spy(self, owner, index, to);
        }
    }

    /// On-map spies flee immediately. Agents still in transit check their
    /// destination separately at the start of their owner's turn.
    fn displace_spies(
        &mut self,
        alliance: bool,
        mut affected: impl FnMut(PlayerId, Station) -> bool,
    ) {
        let mut displaced = Vec::new();
        for (id, player) in self.state.players.iter_mut() {
            if player.espionage.spies.is_empty() {
                continue;
            }
            // Displacement notifies in live unit order. Travelers and
            // prisoners have no unit instance to displace.
            let affected_slots: Vec<_> = player
                .spies_in_slot_order()
                .filter_map(|(index, agent)| {
                    let post = agent.station?;
                    affected(id, post).then_some((index, post.city))
                })
                .collect();
            if affected_slots.is_empty() {
                continue;
            }

            for (index, city) in affected_slots {
                let entry = &mut player.espionage.spies[usize::from(index)];
                displaced.push((id, index, *entry));
                let agent = entry.as_mut().unwrap();
                agent.escape = None;
                if player.facts.capital.is_none() {
                    let promotions = agent.promotions.count();
                    *entry = None;
                    player.place_spy_instance(usize::from(index), promotions);
                } else {
                    Espionage::learn(
                        &mut player.espionage.intel,
                        SpyIntel {
                            turn: self.state.turn,
                            city,
                            kind: SpyFact::Fled {
                                citizen: agent.citizen,
                                alliance,
                            },
                        },
                    );
                    agent.station = Some(Station {
                        city: player.facts.capital,
                        owner: id,
                        assignment: None,
                    });
                }
            }
        }
        // All displaced agents already occupy their new stations when
        // the first arrival is processed.
        if self.runtime.is_live() {
            for &(id, index, old) in &displaced {
                let new = self.spy(id, index as usize);
                self.runtime.contacts.place(id, index, old, new);
            }
        }
        for (id, index, old) in displaced {
            self.spy_placement(id, index, old, true);
        }
    }

    pub(super) fn expel_city_spies(&mut self, city: CityId) {
        self.displace_spies(false, |_, post| post.city == city);
        // Native source records use the old owner's local city ID. Our
        // stable ID must not revive them on recapture of the same plot.
        for (_, p) in self.state.players.iter_mut() {
            let sources = &mut p.espionage.sources;
            sources.retain(|&(_, site, _)| site != city);
        }
    }
    pub(super) fn expel_allied_spies(&mut self, a: PlayerId, b: PlayerId) {
        self.displace_spies(true, |id, post| {
            (id == a && post.owner == b) || (id == b && post.owner == a)
        });
    }
}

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
        self.state.touch_player(owner);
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

    pub(crate) fn disband_spy(&mut self, owner: PlayerId, index: u16) {
        self.state
            .players
            .get_mut(owner)
            .unwrap()
            .release_spy_unit(index);
        self.remove_spy(owner, usize::from(index));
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
                self.state
                    .diplomacy
                    .recheck_visibility(owner, station.owner);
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
    pub(crate) fn set_pending_spy_travel(&mut self, owner: PlayerId, index: usize, pending: bool) {
        self.state.players.get_mut(owner).unwrap().espionage.spies[index]
            .as_mut()
            .unwrap()
            .pending_travel = pending;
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
            self.state.touch_player(owner);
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
            self.state.touch_player(owner);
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
            self.state.touch_player(owner);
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
        let spend_moves =
            self.state.players.get(owner).unwrap().leader != Some(c6_rules::Leader::SimonBolivar);
        if let Some(Some(spy)) = self
            .state
            .players
            .get_mut(owner)
            .and_then(|p| p.espionage.spies.get_mut(index))
        {
            spy.promotions.insert(promotion.index());
            spy.choices = BitMask192::default();
            spy.rank = spy.rank.saturating_add(1);
            spy.moves_spent |= spend_moves;
            self.state.touch_player(owner);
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
        self.state.touch_player(observer);
        self.state.touch_player(other);
    }
    pub fn record_citizen_name(&mut self, player: PlayerId, citizen: CitizenId) {
        self.state.intelligence.name(player, citizen);
        self.state.touch_player(player);
    }
    pub fn learn_gossip(
        &mut self,
        player: PlayerId,
        fact: crate::state::intelligence::KnownGossip,
    ) {
        self.state.intelligence.learn(player, fact);
        self.state.touch_player(player);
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
        self.state.touch_player(observer);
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
        self.state.touch_player(observer);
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
                self.state.touch_player(observer);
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
                self.state.touch_player(observer);
            }
        }
    }
    pub fn assign_quest(&mut self, assignment: crate::state::quests::Assignment) {
        self.state.quests.assign(assignment);
        self.state.touch_player(assignment.actor);
        self.state.touch_player(assignment.minor);
    }
    pub fn finish_quest(&mut self, assignment: crate::state::quests::Assignment, success: bool) {
        self.state.quests.finish(assignment, success);
        self.state.touch_player(assignment.actor);
        self.state.touch_player(assignment.minor);
    }
    pub fn cleanup_quests(&mut self) {
        self.state.quests.cleanup();
    }
    pub fn cancel_quests_for(&mut self, player: PlayerId) {
        self.state.quests.cancel_for(player);
        self.state.touch_player(player);
    }
}
