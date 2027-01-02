use super::*;
use crate::state::congress::{
    Competition, Emergency, EmergencyKey, EmergencyKind, EmergencyReward, Entrant, Issue,
    Resolution, Stage, Vote,
};
use c6_core::{PlayerId, PlotId, ResourceKind};
use c6_rules::CompetitionKind;
fn trade_members(e: &Emergency) -> BitMask64 {
    let mut members = BitMask64::EMPTY;
    if e.stage == Stage::Active && e.key.kind == EmergencyKind::Betrayal {
        for p in &e.entrants {
            members.insert(p.player.index());
        }
    }
    members
}

impl WorldMut<'_> {
    fn betrayal_trade(&mut self, members: BitMask64) {
        if members.count() > 1 {
            self.state.reprice_routes(|a, b| {
                a.id != b.id && members.contains(a.id.index()) && members.contains(b.id.index())
            });
        }
    }

    pub fn set_emergency_objective_and_key(
        &mut self,
        index: usize,
        key: EmergencyKey,
        objective: Option<PlotId>,
    ) {
        self.state.congress.emergencies[index].objective = objective;
        self.set_emergency_key_at(index, key);
    }
    pub fn score_armed_emergency(&mut self, actor: PlayerId, target: PlayerId) {
        for e in &mut self.state.congress.emergencies {
            if e.key.target == target
                && e.key.kind.armed()
                && e.accepting_scores()
                && let Some(p) = e.entrants.iter_mut().find(|p| p.player == actor)
            {
                p.score = p.score.saturating_add(5);
            }
        }
    }
    pub fn set_congress_agenda(&mut self, agenda: Vec<Issue>) {
        self.state.congress.agenda = agenda;
    }
    pub(crate) fn schedule_congress(&mut self, session: Option<crate::state::congress::Segment>) {
        self.state.congress.scheduled = session;
    }
    pub fn set_congress_next_session(&mut self, turn: u32) {
        self.state.congress.next_session = turn;
    }
    pub fn set_congress_last_special_session(&mut self, turn: Option<u32>) {
        self.state.congress.last_special_session = turn;
    }
    pub fn clear_congress_resolutions(&mut self) {
        self.take_congress_resolutions();
    }
    pub fn set_congress_resolutions(&mut self, values: Vec<Resolution>) {
        self.clear_congress_resolutions();
        for resolution in values {
            self.add_congress_resolution(resolution);
        }
    }
    fn resolution_changed(&mut self, resolution: Resolution) {
        use crate::state::congress::Target;
        match resolution.target {
            Target::CityStates(category) => {
                for i in 0..self.state.players.slot_count() {
                    let id = PlayerId::from_index(i);
                    if self
                        .state
                        .players
                        .get(id)
                        .and_then(|p| p.city_state)
                        .is_some_and(|k| k.category() == category)
                        && let Some(patron) = self.state.suzerain(id)
                    {
                        self.patron_bonus(patron, id);
                    }
                }
                self.state
                    .reprice_routes(|_, b| b.city_state.is_some_and(|k| k.category() == category));
            }
            Target::Trade(partner) => self
                .state
                .reprice_routes(|a, b| a.id != b.id && b.id == partner),
            _ => {}
        }
    }

    pub fn add_competition_entrant_at(&mut self, index: usize, entrant: Entrant) {
        self.state.congress.competitions[index]
            .entrants
            .push(entrant);
    }
    pub fn set_competition_stage_at(&mut self, index: usize, stage: Stage) {
        self.state.congress.competitions[index].stage = stage;
    }
    pub fn add_emergency_entrant_at(&mut self, index: usize, entrant: Entrant) {
        let e = &mut self.state.congress.emergencies[index];
        e.entrants.push(entrant);
        let members = trade_members(e);
        self.betrayal_trade(members);
    }
    pub fn set_emergency_key_at(&mut self, index: usize, key: EmergencyKey) {
        let e = &mut self.state.congress.emergencies[index];
        let before = trade_members(e);
        e.key = key;
        let after = trade_members(e);
        if before != after {
            self.betrayal_trade(BitMask64(before.0 | after.0));
        }
    }

    pub fn set_emergency_progress(&mut self, key: EmergencyKey, progress: u8) {
        self.state
            .congress
            .emergencies
            .iter_mut()
            .find(|e| e.key == key)
            .unwrap()
            .progress = progress;
    }

    pub(super) fn preserve_emergency_sites(&mut self, plot: PlotId, old: PlayerId, new: PlayerId) {
        if old == new
            || self.state.congress.emergencies.is_empty()
            || !self.state.has_any_unit(plot)
        {
            return;
        }
        let units: Vec<_> = self.state.units_at(plot).collect();
        let c = &mut self.state.congress;
        for e in &c.emergencies {
            if e.stage != Stage::Active
                || !e.key.kind.grants_movement()
                || (e.key.target != old && e.key.target != new)
            {
                continue;
            }
            for &id in &units {
                if e.score(self.state.units.get(id).unwrap().owner).is_some()
                    && !c
                        .movement_sites
                        .iter()
                        .any(|&(u, k, _)| u == id && k == e.key)
                {
                    c.movement_sites.push((id, e.key, e.key.target == old));
                }
            }
        }
    }

    pub fn set_emergencies(&mut self, values: Vec<Emergency>) {
        self.state.congress.movement_sites.clear();
        let old = std::mem::replace(&mut self.state.congress.emergencies, values);
        for e in old
            .iter()
            .chain(&self.state.congress.emergencies)
            .map(trade_members)
            .collect::<Vec<_>>()
        {
            self.betrayal_trade(e);
        }
    }
    pub fn push_emergencies(&mut self, values: impl IntoIterator<Item = Emergency>) {
        for e in values {
            self.propose_emergency(e);
        }
    }

    pub fn set_congress_wants_meeting(&mut self, player: PlayerId, wants: bool) {
        self.state.congress.delegate_mut(player).wants_meeting = wants;
    }

    pub fn mark_congress_considered(&mut self, player: PlayerId, turn: u32) {
        self.state.congress.delegate_mut(player).considered = Some(turn);
    }

    pub fn submit_congress_turn(&mut self, player: PlayerId, turn: u32, in_session: bool) {
        let d = self.state.congress.delegate_mut(player);
        d.completed = Some(turn);
        d.submitted = in_session;
    }

    pub fn mark_emergency_review(&mut self, player: PlayerId, turn: u32) {
        self.state.congress.delegate_mut(player).review_notice = Some(turn);
    }

    pub fn set_entering_diplomatic_favor(&mut self, balances: &[(PlayerId, i32)]) {
        for &(id, favor) in balances {
            self.state.congress.delegate_mut(id).entering_favor = favor;
        }
    }

    pub fn cast_congress_ballot(&mut self, player: PlayerId, vote: Vote, turn: u32) {
        self.state.congress.set_ballot(player, vote);
        if self.state.congress.pending(player).next().is_none() {
            let d = self.state.congress.delegate_mut(player);
            d.submitted = true;
            d.completed = Some(turn);
        }
    }

    pub fn set_congress_ballot(&mut self, player: PlayerId, vote: Vote) {
        self.state.congress.set_ballot(player, vote);
    }

    pub fn take_congress_ballots(&mut self) -> Vec<(PlayerId, Vote)> {
        let ballots = std::mem::take(&mut self.state.congress.ballots);

        ballots
    }

    pub fn take_congress_resolutions(&mut self) -> Vec<Resolution> {
        let out = std::mem::take(&mut self.state.congress.resolutions);
        for &r in &out {
            self.resolution_changed(r);
        }
        out
    }

    pub fn take_congress_agenda(&mut self) -> Vec<Issue> {
        let c = &mut self.state.congress;
        c.selections.clear();
        for (_, d) in &mut c.delegates {
            d.submitted = false;
        }
        let agenda = std::mem::take(&mut c.agenda);

        agenda
    }

    pub fn begin_regular_congress(&mut self, turn: u32, interval: u32, agenda: Vec<Issue>) {
        let active: Vec<_> = self
            .state
            .congress
            .emergencies
            .iter()
            .filter(|e| e.accepting_scores())
            .map(|e| e.key)
            .collect();
        let c = &mut self.state.congress;
        c.begin_regular(turn);
        // Manager keeps live discussions whose ePassed is nonzero. That
        // includes undecided requests (-1) filed before the regular ballot.
        c.proposals.retain(|(_, key)| {
            c.emergencies
                .iter()
                .any(|e| e.key == *key && e.stage == Stage::Proposed)
        });
        c.decided_proposals.retain(|(_, key)| active.contains(key));
        c.next_session = turn + interval;
        c.agenda = agenda;
    }

    pub fn set_congress_luxury_targets(&mut self, kinds: Vec<ResourceKind>) {
        self.state.congress.luxury_targets = Some(kinds);
    }

    pub fn record_congress_resolution(
        &mut self,
        turn: u32,
        winner: Resolution,
        ballots: &[(PlayerId, Vote)],
    ) {
        self.state.congress.record_decision(turn, winner, ballots);
    }

    pub fn add_congress_resolution(&mut self, resolution: Resolution) {
        let rates = if !resolution.support
            && matches!(
                resolution.target,
                crate::state::congress::Target::CityStates(_)
            ) {
            crate::diplomacy::influence::rate_bonuses(self.state())
        } else {
            Vec::new()
        };
        self.state.congress.resolutions.push(resolution);
        for (minor, kind, prior) in rates {
            crate::diplomacy::influence::retract_lost(self, minor, kind, prior);
        }
        self.resolution_changed(resolution);
    }

    pub fn clear_congress_holy_majority(&mut self, plot: PlotId) {
        self.state
            .congress
            .last_holy_majorities
            .retain(|e| e.0 != plot);
    }

    pub fn record_congress_holy_majority(&mut self, plot: PlotId, religion: c6_core::ReligionId) {
        self.state
            .congress
            .last_holy_majorities
            .retain(|e| e.0 != plot);
        self.state
            .congress
            .last_holy_majorities
            .push((plot, religion));
    }

    pub fn add_congress_agenda_issue(&mut self, issue: Issue) {
        self.state.congress.agenda.push(issue);
    }

    pub fn score_competition(&mut self, actor: PlayerId, kind: CompetitionKind, points: i32) {
        if points <= 0 {
            return;
        }
        let Some(event) = self
            .state
            .congress
            .competitions
            .iter_mut()
            .find(|e| e.kind == kind && e.accepting_scores())
        else {
            return;
        };
        let Some(entrant) = event.entrants.iter_mut().find(|e| e.player == actor) else {
            return;
        };
        entrant.score = entrant.score.saturating_add(points);
    }

    pub fn propose_competition(&mut self, mut competition: Competition) {
        competition.preceding_emergencies = self.state.congress.emergencies.len();
        self.state.congress.competitions.push(competition);
    }

    pub fn resolve_competition(
        &mut self,
        kind: CompetitionKind,
        turn: u32,
        duration: u32,
        entrants: Option<Vec<Entrant>>,
    ) {
        let event = self
            .state
            .congress
            .competitions
            .iter_mut()
            .find(|e| e.kind == kind)
            .unwrap();
        if let Some(entrants) = entrants {
            event.stage = Stage::Approved;
            event.start = turn;
            event.end = turn + duration;
            event.entrants = entrants;
        } else {
            event.stage = Stage::Rejected;
            event.end = event.start;
        }
    }

    pub fn remove_player_from_competitions(&mut self, player: PlayerId) {
        for event in &mut self.state.congress.competitions {
            event.entrants.retain(|e| e.player != player);
        }
    }

    pub fn remove_competition(&mut self, kind: CompetitionKind) {
        self.state.congress.competitions.retain(|e| e.kind != kind);
    }

    pub fn replace_competition(&mut self, competition: Competition) {
        let event = self
            .state
            .congress
            .competitions
            .iter_mut()
            .find(|e| e.kind == competition.kind)
            .unwrap();
        *event = competition;
    }

    pub fn set_competition_stage(&mut self, kind: CompetitionKind, stage: Stage) {
        self.state
            .congress
            .competitions
            .iter_mut()
            .find(|e| e.kind == kind)
            .unwrap()
            .stage = stage;
    }

    pub fn reject_competition(&mut self, kind: CompetitionKind) {
        let event = self
            .state
            .congress
            .competitions
            .iter_mut()
            .find(|e| e.kind == kind)
            .unwrap();
        event.stage = Stage::Rejected;
        event.end = event.start;
    }

    pub fn propose_emergency(&mut self, emergency: Emergency) {
        let members = trade_members(&emergency);
        self.state.congress.emergencies.push(emergency);
        self.betrayal_trade(members);
    }

    pub fn reject_invalid_emergencies(&mut self, invalid: &[usize]) {
        for &i in invalid {
            self.reject_emergency(i);
            let key = self.state.congress.emergencies[i].key;
            let mut moved = Vec::new();
            self.state.congress.proposals.retain(|proposal| {
                if proposal.1 == key {
                    moved.push(*proposal);
                    false
                } else {
                    true
                }
            });
            self.state.congress.decided_proposals.extend(moved);
        }
    }

    pub fn submit_emergency_discussion(&mut self, player: PlayerId, key: EmergencyKey) {
        self.state.congress.proposals.push((player, key));
    }

    pub fn prune_duplicate_emergency_proposals(&mut self) {
        let mut seen = Vec::new();
        self.state.congress.proposals.retain(|&(_, key)| {
            if seen.contains(&key) {
                false
            } else {
                seen.push(key);
                true
            }
        });
    }

    pub fn open_emergency_session(&mut self, key: EmergencyKey, entrants: Vec<Entrant>, turn: u32) {
        self.state
            .congress
            .emergencies
            .iter_mut()
            .find(|e| e.key == key)
            .unwrap()
            .entrants = entrants;
        self.state.congress.agenda.push(Issue::Emergency(key));
        self.state.congress.last_special_session = Some(turn);
    }

    pub fn resolve_emergency(
        &mut self,
        key: EmergencyKey,
        turn: u32,
        duration: u32,
        entrants: Option<Vec<Entrant>>,
    ) {
        if let Some(i) = self
            .state
            .congress
            .proposals
            .iter()
            .position(|&(_, k)| k == key)
        {
            let proposal = self.state.congress.proposals.remove(i);
            self.state.congress.decided_proposals.push(proposal);
        }
        let e = self
            .state
            .congress
            .emergencies
            .iter_mut()
            .find(|e| e.key == key)
            .unwrap();
        let members = trade_members(e);
        if let Some(entrants) = entrants {
            e.stage = Stage::Approved;
            e.start = turn;
            e.end = turn + duration + 1;
            e.entrants = entrants;
        } else {
            e.stage = Stage::Rejected;
            e.end = e.start;
        }
        self.betrayal_trade(members);
    }

    pub fn remove_player_from_emergencies(&mut self, player: PlayerId) {
        self.state
            .congress
            .proposals
            .retain(|&(_, key)| key.target != player);
        let mut members = BitMask64::EMPTY;
        for e in &mut self.state.congress.emergencies {
            if e.score(player).is_some() {
                members.0 |= trade_members(e).0;
            }
            e.entrants.retain(|p| p.player != player);
            if e.stage == Stage::Proposed && e.key.target == player {
                e.stage = Stage::Rejected;
                e.end = e.start;
            }
        }
        self.betrayal_trade(members);
    }

    pub fn remove_emergency(&mut self, index: usize) -> Emergency {
        let removed = self.state.congress.emergencies.remove(index);
        self.state
            .congress
            .movement_sites
            .retain(|&(_, k, _)| k != removed.key);
        for competition in &mut self.state.congress.competitions {
            if competition.preceding_emergencies > index {
                competition.preceding_emergencies -= 1;
            }
        }
        self.betrayal_trade(trade_members(&removed));
        removed
    }

    pub fn reject_emergency(&mut self, index: usize) {
        let e = &mut self.state.congress.emergencies[index];
        let members = trade_members(e);
        e.stage = Stage::Rejected;
        e.end = e.start;
        self.betrayal_trade(members);
    }

    pub fn activate_emergency(&mut self, index: usize, objective: Option<PlotId>) {
        let e = &mut self.state.congress.emergencies[index];
        e.stage = Stage::Active;
        e.objective = objective;
        e.success = false;
        let members = trade_members(e);
        self.betrayal_trade(members);
    }

    pub fn complete_emergency(&mut self, index: usize, turn: u32, success: bool) {
        let e = &mut self.state.congress.emergencies[index];
        let members = trade_members(e);
        self.state
            .congress
            .movement_sites
            .retain(|&(_, k, _)| k != e.key);
        e.stage = Stage::Completed;
        e.end = turn.saturating_sub(1);
        e.success = success;
        self.betrayal_trade(members);
    }

    pub fn apply_emergency_progress(
        &mut self,
        religious: &[(usize, bool)],
        scores: &[(usize, usize, i32)],
    ) {
        for &(i, converted) in religious {
            let e = &mut self.state.congress.emergencies[i];
            if converted {
                e.progress += 1;
            } else {
                e.forced_failure = true;
            }
        }
        for &(i, j, n) in scores {
            let p = &mut self.state.congress.emergencies[i].entrants[j];
            p.score = p.score.saturating_add(n);
        }
    }

    pub fn award_aid_emergency_scores(
        &mut self,
        actor: PlayerId,
        target: Option<PlayerId>,
        lump: i32,
        per_turn: i32,
        turn: u32,
    ) {
        for e in &mut self.state.congress.emergencies {
            if e.key.kind.aid()
                && e.accepting_scores()
                && target.is_none_or(|id| e.key.target == id)
                && let Some(p) = e.entrants.iter_mut().find(|p| p.player == actor)
            {
                let duration = e
                    .end
                    .saturating_sub(turn)
                    .min(crate::diplomacy::deals::DURATION);
                p.score = p
                    .score
                    .saturating_add(lump)
                    .saturating_add(per_turn * duration as i32);
            }
        }
    }

    pub fn mark_conquest_emergency_success(&mut self, previous: PlayerId, plot: PlotId) {
        for e in &mut self.state.congress.emergencies {
            if e.stage == Stage::Active
                && e.key.target == previous
                && e.objective == Some(plot)
                && matches!(
                    e.key.kind,
                    crate::state::congress::EmergencyKind::Military
                        | crate::state::congress::EmergencyKind::Betrayal
                        | crate::state::congress::EmergencyKind::Nuclear
                )
            {
                e.success = true;
            }
        }
    }

    pub fn mark_liberation_emergency_success(&mut self, plot: PlotId) {
        for e in &mut self.state.congress.emergencies {
            if e.stage == Stage::Active
                && e.key.kind == crate::state::congress::EmergencyKind::CityState
                && e.objective == Some(plot)
            {
                e.success = true;
            }
        }
    }

    pub fn add_emergency_reward(&mut self, reward: EmergencyReward) {
        let target = reward.key.target;
        let gold = !reward.success && reward.key.kind == EmergencyKind::CityState;
        let mut nuclear = BitMask64::EMPTY;
        if !reward.success && reward.key.kind == EmergencyKind::Nuclear {
            for member in &reward.members {
                nuclear.insert(member.player.index());
            }
        }
        self.state.congress.emergency_rewards.push(reward);
        for player in nuclear.iter_ones() {
            self.state.empire_pressure(PlayerId::from_index(player));
        }
        if gold {
            self.state.reprice_routes(|a, b| {
                a.id == target && b.kind == crate::state::PlayerKind::CityState
            });
        }
    }
}
