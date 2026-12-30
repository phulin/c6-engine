//! Spy roster changes and displacement on changes of sovereignty.
use super::WorldMut;
use crate::state::espionage::{
    Espionage, Mission, MissionRecord, Outcome, Spy, SpyFact, SpyIntel, Station,
};
use c6_core::{CityId, PlayerId, PlotId};

impl WorldMut<'_> {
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
        if !p.alive
            || !matches!(
                p.kind,
                crate::state::PlayerKind::Major | crate::state::PlayerKind::Barbarian
            )
        {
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
            let key = (unit, u.owner, u.kind);
            match reports.binary_search_by_key(&key, |r| (r.unit, r.owner, r.kind)) {
                Ok(i) => {
                    reports[i].plot = u.plot;
                    reports[i].age = 0;
                }
                Err(i) => {
                    reports.insert(
                        i,
                        crate::state::espionage::ArmyReport {
                            unit,
                            owner: u.owner,
                            kind: u.kind,
                            plot: u.plot,
                            age: 0,
                        },
                    );
                }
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

    pub fn retain_detection(&mut self, contributions: &[(PlayerId, PlotId)]) {
        for &(owner, plot) in contributions {
            let counts = &mut self
                .state
                .players
                .get_mut(owner)
                .unwrap()
                .retained_detection;
            match counts.binary_search_by_key(&plot.index(), |entry| entry.0.index()) {
                Ok(i) => counts[i].1 += 1,
                Err(i) => counts.insert(i, (plot, 1)),
            }
        }
    }

    pub fn replace_placed_sight(&mut self, records: Vec<crate::state::reports::PlacedSight>) {
        self.state.placed_sight = records;
    }

    fn spy_placement(&mut self, owner: PlayerId, index: u16, old: Option<Spy>, displaced: bool) {
        if !self.runtime.is_live() {
            return;
        }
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
        let plot = |at| crate::state::espionage::post_plot(self.rules, self.state, at);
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
        if from != to || replaces {
            if let Some(plot) = to {
                crate::engine::arrivals::arrive(self, None, from, plot);
            }
            crate::visibility::units::spy(self, owner, index, from, to);
        }
    }

    pub fn edit_spies(
        &mut self,
        player: PlayerId,
        update: impl FnOnce(&mut Vec<Option<crate::state::espionage::Spy>>),
    ) {
        let Some(p) = self.state.players.get_mut(player) else {
            return;
        };
        let before = p.espionage.spies.clone();
        let previous = p.spy_promotion_counts();
        update(&mut p.espionage.spies);
        for spy in p.espionage.spies.iter_mut().flatten() {
            if spy.on_map() {
                self.state.placements.register(c6_rules::UnitDef::SPY);
            } else {
                spy.damage = 0;
            }
            spy.return_plot = spy
                .station
                .filter(|s| s.assignment.is_some_and(|a| a.mission == Mission::Travel))
                .and_then(|s| {
                    self.state
                        .cities
                        .get(s.city)
                        .map(|c| c.plot)
                        .or(spy.return_plot)
                });
        }
        p.sync_spy_instances(&previous);
        let len = p.espionage.spies.len().max(before.len());
        for i in 0..len {
            self.spy_placement(player, i as u16, before.get(i).copied().flatten(), false);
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
            let previous = player.spy_promotion_counts();
            for (index, city) in affected_slots {
                let entry = &mut player.espionage.spies[usize::from(index)];
                displaced.push((id, index, *entry));
                let agent = entry.as_mut().unwrap();
                agent.escape = None;
                if player.facts.capital.is_none() {
                    *entry = None;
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
            player.sync_spy_instances(&previous);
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
