use super::{PlayerId, WorldMut};
use crate::state::diplomacy::WarCause;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TeamSetupError {
    SeatCount,
    MissingTeam,
    AlreadyStarted,
}

impl WorldMut<'_> {
    /// Envoy counts change before UpdateSuzerain resolves inherited wars.
    /// Keep the old grant through peace, then no grant during declarations.
    /// War listeners can trigger another city's transition in this scope.
    pub(crate) fn align_patronage(&mut self, minor: PlayerId, previous: Option<PlayerId>) {
        self.runtime.patron_transitions.push((minor, previous));
        crate::visibility::units::update_viewers(self, minor);
        crate::diplomacy::war::align_patronage(self, Some((minor, previous)));
        self.runtime.patron_transitions.pop();
        if self.state.players.get(minor).and_then(|p| p.city_state)
            == Some(c6_rules::CityState::Hattusa)
            && let Some(owner) = self.state.suzerain(minor)
        {
            self.update_hattusa(owner, c6_core::BitMask64(u64::MAX));
        }
        crate::visibility::units::update_viewers(self, minor);
    }

    pub fn sight_patron(&self, donor: PlayerId) -> Option<PlayerId> {
        self.runtime
            .patron_transitions
            .iter()
            .rev()
            .find(|(id, _)| *id == donor)
            .map_or_else(|| self.state.suzerain(donor), |&(_, patron)| patron)
    }

    pub fn change_shared_sight(&mut self, donor: PlayerId, viewer: PlayerId, added: bool) {
        // A blocked withdrawal still ends the registration.
        if let Some((_, patron)) = self
            .runtime
            .patron_transitions
            .iter_mut()
            .rev()
            .find(|(id, _)| *id == donor)
        {
            *patron = added.then_some(viewer);
        }
        if self.state.diplomacy.get(donor, viewer).sight_blockers != 0 {
            return;
        }
        if self.runtime.is_live() {
            crate::visibility::units::share(self, donor, viewer, added, false);
        }
    }

    pub(super) fn alliance_sight(
        &mut self,
        a: PlayerId,
        b: PlayerId,
        old: crate::state::diplomacy::Relation,
    ) {
        let speed = self.state.game_speed();
        let before = old.sight(speed);
        let after = self.state.diplomacy.get(a, b).sight(speed);
        if before != after {
            for (donor, viewer) in [(a, b), (b, a)] {
                if self
                    .state
                    .players
                    .get(viewer)
                    .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
                    && self.state.diplomacy.get(donor, viewer).sight_blockers == 0
                {
                    self.apply_alliance_sight(donor, viewer, before, after, false);
                }
            }
        }
    }

    /// Renewal resets only the alliance clock. Keep both the existing sight
    /// link and the original participants' order.
    pub fn renew_alliance(&mut self, a: PlayerId, b: PlayerId, expires: u32) {
        let deal = self
            .state
            .diplomacy
            .deals
            .iter_mut()
            .find(|d| d.active && d.between(a, b) && d.terms.alliance.is_some())
            .expect("renewal requires an active alliance");
        deal.expires = expires;
        self.declaration(a, b, false, true);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
    }

    /// Set all major team assignments together, after generating starts
    /// and before the first activation. No RNG stream participates.
    pub fn initialize_teams(&mut self, teams: &[c6_core::TeamId]) -> Result<(), TeamSetupError> {
        let ids: Vec<_> = self
            .state
            .players()
            .iter()
            .filter_map(|(id, p)| (p.kind == crate::state::PlayerKind::Major).then_some(id))
            .collect();
        if teams.len() != ids.len() {
            return Err(TeamSetupError::SeatCount);
        }
        if teams.iter().any(|t| t.is_none()) {
            return Err(TeamSetupError::MissingTeam);
        }
        if ids.iter().any(|&id| {
            self.state.players().get(id).unwrap().score_turn.is_some()
                || ids.iter().any(|&other| {
                    self.state.diplomacy().get(id, other).permanent_alliance
                        || self.state.is_at_war(id, other)
                })
        }) {
            return Err(TeamSetupError::AlreadyStarted);
        }
        for (i, &id) in ids.iter().enumerate() {
            self.state.players.get_mut(id).unwrap().team = teams[i];
            for (j, &other) in ids[..i].iter().enumerate() {
                if teams[i] == teams[j] {
                    self.state
                        .diplomacy
                        .permanent_alliance(id, other, self.state.turn);
                    self.declaration(id, other, true, false);
                    self.state.waypoints.clear();
                    self.runtime
                        .changes
                        .diplomacy_changed(&mut self.state.derived, id, other);
                }
            }
        }
        for id in ids {
            for city in self.state.players.get(id).unwrap().cities.clone() {
                self.state.redirect_pressure(city);
            }
            crate::visibility::units::update_viewers(self, id);
        }
        Ok(())
    }

    pub fn set_first_meeting(&mut self, meeting: crate::state::diplomacy::FirstMeeting) {
        let (a, b) = (meeting.human, meeting.computer);
        let sessions = &mut self.state.diplomacy.introductions;
        if let Some(active) = sessions
            .iter_mut()
            .find(|m| m.human == a && m.computer == b)
        {
            *active = meeting;
        } else {
            sessions.push(meeting);
        }
    }

    /// Close unanswered statements in both directions. Closing does not
    /// enact a refusal, return spent favor or terminate signed agreements.
    pub fn close_diplomatic_sessions(&mut self, id: PlayerId) {
        use crate::state::diplomacy::Representation;
        self.close_first_meetings(|m| m.human == id || m.computer == id);
        for i in (0..self.state.diplomacy.deals().len()).rev() {
            let d = &self.state.diplomacy.deals()[i];
            if !d.active && d.partner(id).is_some() {
                self.remove_deal(i);
            }
        }
        self.cancel_requests(|a, b| a == id || b == id);
        for i in 0..self.state.players.slot_count() {
            let other = PlayerId::new(i as u32);
            for (a, b) in [(id, other), (other, id)] {
                if matches!(
                    self.state.diplomacy.get(a, b).representation,
                    Representation::Proposed(_)
                ) {
                    self.set_representation(a, b, Representation::None);
                }
            }
        }
    }

    fn cancel_requests(&mut self, matches_pair: impl Fn(PlayerId, PlayerId) -> bool) {
        for i in (0..self.state.diplomacy.warnings().len()).rev() {
            let (a, b, kind, mut status) = self.state.diplomacy.warnings()[i];
            if status.requested && matches_pair(a, b) {
                status.requested = false;
                self.set_promise(a, b, kind, status);
            }
        }
    }

    pub fn close_first_meetings(
        &mut self,
        mut close: impl FnMut(&crate::state::diplomacy::FirstMeeting) -> bool,
    ) {
        self.state.diplomacy.introductions.retain(|m| {
            if !close(m) {
                return true;
            }

            false
        });
    }

    pub fn set_representation(
        &mut self,
        a: PlayerId,
        b: PlayerId,
        value: crate::state::diplomacy::Representation,
    ) {
        if self.state.diplomacy.get(a, b).representation != value {
            self.state.diplomacy.set_representation(a, b, value);
            self.state.waypoints.clear();
            self.runtime
                .changes
                .diplomacy_changed(&mut self.state.derived, a, b);
        }
    }
    pub fn set_promise(
        &mut self,
        a: PlayerId,
        b: PlayerId,
        kind: crate::state::diplomacy::PromiseKind,
        status: crate::state::diplomacy::PromiseStatus,
    ) {
        self.state.diplomacy.set_promise(a, b, kind, status);
    }
    pub fn set_diplomatic_history(
        &mut self,
        a: PlayerId,
        b: PlayerId,
        history: crate::state::diplomacy::DiplomaticHistory,
    ) {
        let signal = self.state.diplomacy.get(a, b).history.denounced_on != history.denounced_on;
        self.state.diplomacy.set_history(a, b, history);
        if signal {
            // Denounced and DenounceEnded are filtered by recipient only.
            // Recheck all subjects, including issuers whose notice was
            // silently removed by a declaration of war.
            use c6_rules::modifier::opinion::Opinion::Denounced;
            for i in 0..self.state.players().slot_count() {
                let other = PlayerId::new(i as u32);
                let d = &mut self.state.diplomacy;
                let active = d.get(other, b).history.denounced_on.is_some();
                d.requirement(b, other, Denounced, active);
            }
        }
    }

    pub fn set_occupation_claim(&mut self, owner: PlayerId, prior: PlayerId, value: bool) {
        if owner != prior
            && self
                .state
                .diplomacy
                .get(owner, prior)
                .occupies_original_city
                != value
        {
            self.state
                .diplomacy
                .set_occupation_claim(owner, prior, value);
            if self
                .state
                .players
                .get(prior)
                .is_some_and(|p| p.leader == Some(c6_rules::Leader::Gandhi))
            {
                self.warmonger_opinion(prior, owner, None);
            }
        }
    }

    /// XP2 refreshes this diplomatic record on transfer, not on peace.
    pub fn check_occupation_claim(&mut self, owner: PlayerId, prior: PlayerId) {
        let occupied = self.state.players().get(owner).is_some_and(|p| {
            p.cities
                .iter()
                .filter_map(|&id| self.state.cities().get(id))
                .any(|c| c.occupied && c.owner_before_occupation == Some(prior))
        });
        self.set_occupation_claim(owner, prior, occupied);
    }

    pub fn set_war(&mut self, a: PlayerId, b: PlayerId, at_war: bool) {
        if at_war {
            self.begin_war(a, b, WarCause::Formal);
        } else {
            self.end_war(a, b, true);
        }
    }

    pub fn reset_wars_on_defeat(&mut self, defeated: PlayerId) {
        self.state.ever_defeated.insert(defeated.index());
        let turns = self.state.game_speed().half(10) as u32;
        let minor = self
            .state
            .players
            .get(defeated)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState);
        for (other, p) in self.state.players.iter() {
            if other == defeated {
                continue;
            }
            self.state.derived.trade_war_changed(other, defeated);
            self.state.diplomacy.reset_war_on_defeat(
                other,
                defeated,
                self.state.turn,
                turns,
                minor && p.alive && p.kind == crate::state::PlayerKind::Major,
            );
            self.state.waypoints.clear();
            self.runtime
                .changes
                .diplomacy_changed(&mut self.state.derived, other, defeated);
        }
        self.empire_effects_changed(defeated, c6_rules::modifier::CityChange::Patronage);
        self.empire_income(defeated);
        self.state.player_trade(defeated);
    }

    // SetAtWar suspends the recipient's outgoing sight twice and the
    // caller's once. Peace removes counts in the order of the peace
    // request. A defeat reset has no living pair and leaves both intact.
    fn war_sight(&mut self, a: PlayerId, b: PlayerId, add: bool) {
        use crate::state::reports::AllianceSight;
        if a == b
            || ![a, b]
                .into_iter()
                .all(|id| self.state.players.get(id).is_some_and(|p| p.alive))
        {
            return;
        }
        for (donor, viewer, count) in [(b, a, 2), (a, b, 1)] {
            if !self
                .state
                .diplomacy
                .change_sight_blockers(donor, viewer, count, add)
                || self.state.players.get(viewer).unwrap().kind != crate::state::PlayerKind::Major
            {
                continue;
            }
            let link = if self.sight_patron(donor) == Some(viewer) {
                AllianceSight::Shared
            } else {
                self.state
                    .diplomacy
                    .get(donor, viewer)
                    .sight(self.state.game_speed())
            };
            if link != AllianceSight::None {
                self.apply_alliance_sight(
                    donor,
                    viewer,
                    if add { link } else { AllianceSight::None },
                    if add { AllianceSight::None } else { link },
                    true,
                );
            }
        }
    }

    // Geneva checks peace with every living major. Major wars also
    // start the Australian and Scottish production windows.
    fn war_output(&mut self, a: PlayerId, b: PlayerId) {
        if [a, b].into_iter().all(|id| {
            self.players()
                .get(id)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
        }) {
            self.state.player_output(a);
            self.state.player_output(b);
        }
    }

    pub fn end_war(&mut self, a: PlayerId, b: PlayerId, treaty: bool) {
        let turns = if treaty {
            self.state.game_speed().half(10) as u32
        } else {
            0
        };
        self.state
            .diplomacy
            .set_war(a, b, None, self.state.turn, turns);
        self.state.derived.trade_war_changed(a, b);
        self.war_output(a, b);
        self.war_sight(a, b, false);
        // IndividualMakePeaceWith lifts the caller's block at the recipient.
        // The direct war reset on defeat never runs this step.
        if self
            .state
            .players
            .get(b)
            .is_some_and(|p| p.alive && p.kind == crate::state::PlayerKind::CityState)
        {
            self.state.diplomacy.set_influence_blocked(a, b, false);
        }
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        self.contact_changed(a, b);
        crate::diplomacy::neighbors::war_changed(self, a, b);
        self.state.player_trade(a);
        self.state.player_trade(b);
    }

    pub fn begin_war(&mut self, a: PlayerId, b: PlayerId, cause: WarCause) {
        if a == b || (self.state.diplomacy.at_war(a, b) && !matches!(cause, WarCause::Suzerain(_)))
        {
            return;
        }

        self.war_sight(a, b, true);
        self.cancel_requests(|x, y| (x, y) == (a, b) || (x, y) == (b, a));
        for (sender, host) in [(a, b), (b, a)] {
            if let Some(objective) = self.state.quest(sender, host) {
                let assignment = crate::state::quests::Assignment {
                    actor: sender,
                    minor: host,
                    objective,
                };
                self.finish_quest(assignment, false);
            }
            if let Some(p) = self.state.players.get(sender) {
                let site = p.governor_assignments[c6_rules::GovernorKind::Amani as usize];
                if site.is_some() && self.state.cities.get(site).is_some_and(|c| c.owner == host) {
                    self.unassign_governor(sender, site);
                }
            }
        }
        if [a, b].into_iter().all(|id| {
            self.state
                .players
                .get(id)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
        }) {
            let turn = self.state.turn;
            let declarer = self.state.players.get_mut(a).unwrap();
            declarer.war_initiated_turn = turn;
            declarer.wars_declared += 1;
            match cause {
                WarCause::Surprise => {
                    declarer.surprise_wars_declared += 1;
                    declarer.surprise_war_turn = Some(turn);
                }
                WarCause::Territorial => declarer.territorial_war_turn = Some(turn),
                WarCause::Liberation => declarer.liberation_war_turn = Some(turn),
                _ => {}
            }
            self.state.players.get_mut(b).unwrap().war_received_turn = Some(turn);
            self.state.touch_player(a);
            self.state.touch_player(b);
        }
        // The attacked City-State blocks influence from the aggressor.
        if self
            .state
            .players
            .get(b)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
        {
            self.state.diplomacy.remove_envoys(a, b, u16::MAX);
            self.state.update_envoy_lead(b);
            self.state.diplomacy.set_influence_blocked(a, b, true);
        }
        let met = self.state.diplomacy.has_met(a, b);
        self.state
            .diplomacy
            .set_war(a, b, Some(cause), self.state.turn, 0);
        if !met {
            self.state.pressure_relations(a, b);
        }
        self.state.derived.trade_war_changed(a, b);
        self.war_output(a, b);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        self.contact_changed(a, b);
        crate::diplomacy::neighbors::war_changed(self, a, b);
        self.state.player_trade(a);
        self.state.player_trade(b);
    }
}
