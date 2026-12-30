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
    pub fn with_patron_transition(
        &mut self,
        minor: PlayerId,
        previous: Option<PlayerId>,
        align: impl FnOnce(&mut Self),
    ) {
        self.patron_transitions.push((minor, previous));
        align(self);
        self.patron_transitions.pop();
    }

    pub fn sight_patron(&self, donor: PlayerId) -> Option<PlayerId> {
        self.patron_transitions
            .iter()
            .rev()
            .find(|(id, _)| *id == donor)
            .map_or_else(|| self.state.suzerain(donor), |&(_, patron)| patron)
    }

    pub fn change_shared_sight(&mut self, donor: PlayerId, viewer: PlayerId, added: bool) {
        // A blocked withdrawal still ends the registration.
        if let Some((_, patron)) = self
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
        self.operation(|this| {
            let deal = this
                .state
                .diplomacy
                .deals
                .iter_mut()
                .find(|d| d.active && d.between(a, b) && d.terms.alliance.is_some())
                .expect("renewal requires an active alliance");
            deal.expires = expires;
            this.declaration(a, b, false, true);
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, a, b);
        })
    }

    /// Set all major team assignments together, after generating starts
    /// and before the first activation. No RNG stream participates.
    pub fn initialize_teams(&mut self, teams: &[c6_core::TeamId]) -> Result<(), TeamSetupError> {
        self.operation(|this| {
            let ids: Vec<_> = this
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
                this.state.players().get(id).unwrap().score_turn.is_some()
                    || ids.iter().any(|&other| {
                        this.state.diplomacy().get(id, other).permanent_alliance
                            || this.state.is_at_war(id, other)
                    })
            }) {
                return Err(TeamSetupError::AlreadyStarted);
            }
            for (i, &id) in ids.iter().enumerate() {
                this.state.players.get_mut(id).unwrap().team = teams[i];
                for (j, &other) in ids[..i].iter().enumerate() {
                    if teams[i] == teams[j] {
                        this.state
                            .diplomacy
                            .permanent_alliance(id, other, this.state.turn);
                        this.declaration(id, other, true, false);
                        this.state.waypoints.clear();
                        this.runtime
                            .changes
                            .diplomacy_changed(&mut this.state.derived, id, other);
                    }
                }
            }
            Ok(())
        })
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
        self.operation(|this| {
            use crate::state::diplomacy::Representation;
            this.close_first_meetings(|m| m.human == id || m.computer == id);
            for i in (0..this.state.diplomacy.deals().len()).rev() {
                let d = &this.state.diplomacy.deals()[i];
                if !d.active && d.partner(id).is_some() {
                    this.remove_deal(i);
                }
            }
            this.cancel_requests(|a, b| a == id || b == id);
            for i in 0..this.state.players.slot_count() {
                let other = PlayerId::new(i as u32);
                for (a, b) in [(id, other), (other, id)] {
                    if matches!(
                        this.state.diplomacy.get(a, b).representation,
                        Representation::Proposed(_)
                    ) {
                        this.set_representation(a, b, Representation::None);
                    }
                }
            }
        })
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
        self.operation(|this| {
            if this.state.diplomacy.get(a, b).representation != value {
                this.state.diplomacy.set_representation(a, b, value);
                this.state.waypoints.clear();
                this.runtime
                    .changes
                    .diplomacy_changed(&mut this.state.derived, a, b);
            }
        })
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
        self.operation(|this| {
            if at_war {
                this.begin_war(a, b, WarCause::Formal);
            } else {
                this.end_war(a, b, true);
            }
        })
    }

    pub fn reset_wars_on_defeat(&mut self, defeated: PlayerId) {
        self.operation(|this| {
            let turns = this.state.game_speed().half(10) as u32;
            let minor = this
                .state
                .players
                .get(defeated)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState);
            for (other, p) in this.state.players.iter() {
                if other == defeated {
                    continue;
                }
                this.state.diplomacy.reset_war_on_defeat(
                    other,
                    defeated,
                    this.state.turn,
                    turns,
                    minor && p.alive && p.kind == crate::state::PlayerKind::Major,
                );
                this.state.waypoints.clear();
                this.runtime
                    .changes
                    .diplomacy_changed(&mut this.state.derived, other, defeated);
            }
        })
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

    pub fn end_war(&mut self, a: PlayerId, b: PlayerId, treaty: bool) {
        self.operation(|this| {
            let turns = if treaty {
                this.state.game_speed().half(10) as u32
            } else {
                0
            };
            this.state
                .diplomacy
                .set_war(a, b, None, this.state.turn, turns);
            this.war_sight(a, b, false);
            // IndividualMakePeaceWith lifts the caller's block at the recipient.
            // The direct war reset on defeat never runs this step.
            if this
                .state
                .players
                .get(b)
                .is_some_and(|p| p.alive && p.kind == crate::state::PlayerKind::CityState)
            {
                this.state.diplomacy.set_influence_blocked(a, b, false);
            }
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, a, b);
        })
    }

    pub fn begin_war(&mut self, a: PlayerId, b: PlayerId, cause: WarCause) {
        self.operation(|this| {
            if a == b
                || (this.state.diplomacy.at_war(a, b) && !matches!(cause, WarCause::Suzerain(_)))
            {
                return;
            }

            this.war_sight(a, b, true);
            this.cancel_requests(|x, y| (x, y) == (a, b) || (x, y) == (b, a));
            for (sender, host) in [(a, b), (b, a)] {
                if let Some(objective) = this.state.quest(sender, host) {
                    let assignment = crate::state::quests::Assignment {
                        actor: sender,
                        minor: host,
                        objective,
                    };
                    this.quests_mut().finish(assignment, false);
                }
                if let Some(p) = this.state.players.get(sender) {
                    let site = p.governor_assignments[c6_rules::GovernorKind::Amani as usize];
                    if site.is_some()
                        && this.state.cities.get(site).is_some_and(|c| c.owner == host)
                    {
                        this.unassign_governor(sender, site);
                    }
                }
            }
            if [a, b].into_iter().all(|id| {
                this.state
                    .players
                    .get(id)
                    .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
            }) {
                let turn = this.state.turn;
                if cause == WarCause::Surprise {
                    this.edit_player(a, |player| player.surprise_war_turn = Some(turn));
                }
                this.edit_player(b, |player| player.war_received_turn = Some(turn));
            }
            // The attacked City-State blocks influence from the aggressor.
            if this
                .state
                .players
                .get(b)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
            {
                this.state.diplomacy.remove_envoys(a, b, u16::MAX);
                this.state.diplomacy.set_influence_blocked(a, b, true);
            }
            this.state
                .diplomacy
                .set_war(a, b, Some(cause), this.state.turn, 0);
            this.state.waypoints.clear();
            this.runtime
                .changes
                .diplomacy_changed(&mut this.state.derived, a, b);
        })
    }
}
