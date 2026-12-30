use super::*;
use crate::state::congress::{
    Competition, Emergency, EmergencyKey, EmergencyReward, Entrant, Issue, Resolution, Stage, Vote,
};
use c6_core::{CivicKind, PlayerId, PlotId, ResourceKind, TechKind, TradeRouteId};
use c6_rules::CompetitionKind;
impl WorldMut<'_> {
    fn congress_written(&mut self) {
        self.runtime.changes.supply_changed = true;
        self.state.refresh_bonuses();
    }

    pub fn set_congress_ballots(&mut self, ballots: Vec<(PlayerId, Vote)>) {
        self.state.congress.ballots = ballots;
        self.congress_written();
    }
    pub fn push_congress_resolution(&mut self, resolution: Resolution) {
        self.state.congress.resolutions.push(resolution);
        self.congress_written();
    }
    pub fn set_congress_next_session_and_agenda(&mut self, turn: u32, agenda: Vec<Issue>) {
        self.state.congress.next_session = turn;
        self.state.congress.agenda = agenda;
        self.congress_written();
    }
    pub fn set_emergency_stage_and_end(&mut self, index: usize, stage: Stage, end: u32) {
        let e = &mut self.state.congress.emergencies[index];
        e.stage = stage;
        e.end = end;
        self.congress_written();
    }
    pub fn set_emergency_stage_and_start(&mut self, index: usize, stage: Stage) {
        let e = &mut self.state.congress.emergencies[index];
        e.stage = stage;
        e.end = e.start;
        self.congress_written();
    }
    pub fn set_emergency_objective_and_key(
        &mut self,
        index: usize,
        key: EmergencyKey,
        objective: Option<PlotId>,
    ) {
        let e = &mut self.state.congress.emergencies[index];
        e.key = key;
        e.objective = objective;
        self.congress_written();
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
        self.congress_written();
    }
    pub fn set_congress_agenda(&mut self, agenda: Vec<Issue>) {
        self.state.congress.agenda = agenda;
        self.congress_written();
    }
    pub fn set_congress_next_session(&mut self, turn: u32) {
        self.state.congress.next_session = turn;
        self.congress_written();
    }
    pub fn set_congress_last_special_session(&mut self, turn: Option<u32>) {
        self.state.congress.last_special_session = turn;
        self.congress_written();
    }
    pub fn clear_congress_resolutions(&mut self) {
        self.state.congress.resolutions.clear();
        self.congress_written();
    }
    pub fn set_congress_resolutions(&mut self, values: Vec<Resolution>) {
        self.state.congress.resolutions = values;
        self.congress_written();
    }
    pub fn set_competitions(&mut self, values: Vec<Competition>) {
        self.state.congress.competitions = values;
        self.congress_written();
    }
    pub fn add_competition_entrant_at(&mut self, index: usize, entrant: Entrant) {
        self.state.congress.competitions[index]
            .entrants
            .push(entrant);
        self.congress_written();
    }
    pub fn set_competition_stage_at(&mut self, index: usize, stage: Stage) {
        self.state.congress.competitions[index].stage = stage;
        self.congress_written();
    }
    pub fn add_emergency_entrant_at(&mut self, index: usize, entrant: Entrant) {
        self.state.congress.emergencies[index]
            .entrants
            .push(entrant);
        self.congress_written();
    }
    pub fn set_emergency_key_at(&mut self, index: usize, key: EmergencyKey) {
        self.state.congress.emergencies[index].key = key;
        self.congress_written();
    }
    pub fn set_emergency_progress_at(&mut self, index: usize, progress: u8) {
        self.state.congress.emergencies[index].progress = progress;
        self.congress_written();
    }
    pub fn set_congress_proposals(&mut self, proposals: Vec<(PlayerId, EmergencyKey)>) {
        self.state.congress.proposals = proposals;
        self.congress_written();
    }
    pub fn add_competition_entrant(&mut self, kind: CompetitionKind, entrant: Entrant) {
        self.state
            .congress
            .competitions
            .iter_mut()
            .find(|e| e.kind == kind)
            .unwrap()
            .entrants
            .push(entrant);
        self.congress_written();
    }
    pub fn add_emergency_entrant(&mut self, key: EmergencyKey, entrant: Entrant) {
        self.state
            .congress
            .emergencies
            .iter_mut()
            .find(|e| e.key == key)
            .unwrap()
            .entrants
            .push(entrant);
        self.congress_written();
    }
    pub fn set_emergency_key(&mut self, index: usize, key: EmergencyKey) {
        self.state.congress.emergencies[index].key = key;
        self.congress_written();
    }
    pub fn set_emergency_progress(&mut self, key: EmergencyKey, progress: u8) {
        self.state
            .congress
            .emergencies
            .iter_mut()
            .find(|e| e.key == key)
            .unwrap()
            .progress = progress;
        self.congress_written();
    }
    pub fn set_emergency_objective(
        &mut self,
        index: usize,
        key: EmergencyKey,
        objective: Option<PlotId>,
    ) {
        let e = &mut self.state.congress.emergencies[index];
        e.key = key;
        e.objective = objective;
        self.congress_written();
    }
    pub fn set_emergencies(&mut self, values: Vec<Emergency>) {
        self.state.congress.emergencies = values;
        self.congress_written();
    }
    pub fn push_emergencies(&mut self, values: impl IntoIterator<Item = Emergency>) {
        self.state.congress.emergencies.extend(values);
        self.congress_written();
    }
    pub fn push_emergency(&mut self, value: Emergency) {
        self.state.congress.emergencies.push(value);
        self.congress_written();
    }
    pub fn push_competitions(&mut self, values: impl IntoIterator<Item = Competition>) {
        self.state.congress.competitions.extend(values);
        self.congress_written();
    }

    pub fn set_congress_wants_meeting(&mut self, player: PlayerId, wants: bool) {
        self.state.congress.delegate_mut(player).wants_meeting = wants;
        self.congress_written();
    }

    pub fn mark_congress_considered(&mut self, player: PlayerId, turn: u32) {
        self.state.congress.delegate_mut(player).considered = Some(turn);
        self.congress_written();
    }

    pub fn submit_congress_turn(&mut self, player: PlayerId, turn: u32, in_session: bool) {
        let d = self.state.congress.delegate_mut(player);
        d.completed = Some(turn);
        d.submitted = in_session;
        self.congress_written();
    }

    pub fn mark_emergency_review(&mut self, player: PlayerId, turn: u32) {
        self.state.congress.delegate_mut(player).review_notice = Some(turn);
        self.congress_written();
    }

    pub fn set_entering_diplomatic_favor(&mut self, balances: &[(PlayerId, i32)]) {
        for &(id, favor) in balances {
            self.state.congress.delegate_mut(id).entering_favor = favor;
        }
        self.congress_written();
    }

    pub fn cast_congress_ballot(&mut self, player: PlayerId, vote: Vote, turn: u32) {
        self.state.congress.set_ballot(player, vote);
        if self.state.congress.pending(player).next().is_none() {
            let d = self.state.congress.delegate_mut(player);
            d.submitted = true;
            d.completed = Some(turn);
        }
        self.congress_written();
    }

    pub fn set_congress_ballot(&mut self, player: PlayerId, vote: Vote) {
        self.state.congress.set_ballot(player, vote);
        self.congress_written();
    }

    pub fn take_congress_ballots(&mut self) -> Vec<(PlayerId, Vote)> {
        let ballots = std::mem::take(&mut self.state.congress.ballots);
        self.congress_written();
        ballots
    }

    pub fn take_congress_resolutions(&mut self) -> Vec<Resolution> {
        let out = std::mem::take(&mut self.state.congress.resolutions);
        self.congress_written();
        out
    }

    pub fn take_congress_agenda(&mut self) -> Vec<Issue> {
        let c = &mut self.state.congress;
        c.selections.clear();
        for (_, d) in &mut c.delegates {
            d.submitted = false;
        }
        let agenda = std::mem::take(&mut c.agenda);
        self.congress_written();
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
        c.proposals.clear();
        c.decided_proposals.retain(|(_, key)| active.contains(key));
        c.next_session = turn + interval;
        c.agenda = agenda;
        self.congress_written();
    }

    pub fn set_congress_luxury_targets(&mut self, kinds: Vec<ResourceKind>) {
        self.state.congress.luxury_targets = Some(kinds);
        self.congress_written();
    }

    pub fn record_congress_resolution(
        &mut self,
        turn: u32,
        winner: Resolution,
        ballots: &[(PlayerId, Vote)],
    ) {
        self.state.congress.record_decision(turn, winner, ballots);
        self.congress_written();
    }

    pub fn add_congress_resolution(&mut self, resolution: Resolution) {
        self.state.congress.resolutions.push(resolution);
        self.congress_written();
    }

    pub fn clear_congress_holy_majority(&mut self, plot: PlotId) {
        self.state
            .congress
            .last_holy_majorities
            .retain(|e| e.0 != plot);
        self.congress_written();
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
        self.congress_written();
    }

    pub fn add_congress_agenda_issue(&mut self, issue: Issue) {
        self.state.congress.agenda.push(issue);
        self.congress_written();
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
        self.congress_written();
    }

    pub fn propose_competition(&mut self, competition: Competition) {
        self.state.congress.competitions.push(competition);
        self.congress_written();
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
        self.congress_written();
    }

    pub fn remove_player_from_competitions(&mut self, player: PlayerId) {
        for event in &mut self.state.congress.competitions {
            event.entrants.retain(|e| e.player != player);
        }
        self.congress_written();
    }

    pub fn remove_competition(&mut self, kind: CompetitionKind) {
        self.state.congress.competitions.retain(|e| e.kind != kind);
        self.congress_written();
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
        self.congress_written();
    }

    pub fn set_competition_stage(&mut self, kind: CompetitionKind, stage: Stage) {
        self.state
            .congress
            .competitions
            .iter_mut()
            .find(|e| e.kind == kind)
            .unwrap()
            .stage = stage;
        self.congress_written();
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
        self.congress_written();
    }

    pub fn propose_emergency(&mut self, emergency: Emergency) {
        self.state.congress.emergencies.push(emergency);
        self.congress_written();
    }

    pub fn reject_invalid_emergencies(&mut self, invalid: &[usize]) {
        for &i in invalid {
            let key = {
                let event = &mut self.state.congress.emergencies[i];
                event.stage = Stage::Rejected;
                event.end = event.start;
                event.key
            };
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
        self.congress_written();
    }

    pub fn submit_emergency_discussion(&mut self, player: PlayerId, key: EmergencyKey) {
        self.state.congress.proposals.push((player, key));
        self.congress_written();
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
        self.congress_written();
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
        self.congress_written();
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
        if let Some(entrants) = entrants {
            e.stage = Stage::Approved;
            e.start = turn;
            e.end = turn + duration + 1;
            e.entrants = entrants;
        } else {
            e.stage = Stage::Rejected;
            e.end = e.start;
        }
        self.congress_written();
    }

    pub fn remove_player_from_emergencies(&mut self, player: PlayerId) {
        self.state
            .congress
            .proposals
            .retain(|&(_, key)| key.target != player);
        for e in &mut self.state.congress.emergencies {
            e.entrants.retain(|p| p.player != player);
            if e.stage == Stage::Proposed && e.key.target == player {
                e.stage = Stage::Rejected;
                e.end = e.start;
            }
        }
        self.congress_written();
    }

    pub fn remove_emergency(&mut self, index: usize) -> Emergency {
        let removed = self.state.congress.emergencies.remove(index);
        self.congress_written();
        removed
    }

    pub fn reject_emergency(&mut self, index: usize) {
        let e = &mut self.state.congress.emergencies[index];
        e.stage = Stage::Rejected;
        e.end = e.start;
        self.congress_written();
    }

    pub fn activate_emergency(&mut self, index: usize, objective: Option<PlotId>) {
        let e = &mut self.state.congress.emergencies[index];
        e.stage = Stage::Active;
        e.objective = objective;
        e.success = false;
        self.congress_written();
    }

    pub fn complete_emergency(&mut self, index: usize, turn: u32, success: bool) {
        let e = &mut self.state.congress.emergencies[index];
        e.stage = Stage::Completed;
        e.end = turn.saturating_sub(1);
        e.success = success;
        self.congress_written();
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
        self.congress_written();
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
        self.congress_written();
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
        self.congress_written();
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
        self.congress_written();
    }

    pub fn add_emergency_reward(&mut self, reward: EmergencyReward) {
        self.state.congress.emergency_rewards.push(reward);
        self.congress_written();
    }

    pub fn set_weapon_counts(&mut self, player: PlayerId, counts: [u16; 2]) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapons = counts;
        }
    }
    pub fn set_weapon_program(
        &mut self,
        player: PlayerId,
        device: c6_rules::Device,
        enabled: bool,
    ) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapon_programs[device as usize] = enabled;
        }
    }

    pub fn set_weapon_count(&mut self, player: PlayerId, device: c6_rules::Device, count: u16) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapons[device as usize] = count;
        }
    }
    pub fn consume_weapon(&mut self, player: PlayerId, device: c6_rules::Device) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapons[device as usize] =
                p.arsenal.weapons[device as usize].saturating_sub(1);
        }
    }
    pub fn grant_weapon(&mut self, player: PlayerId, device: c6_rules::Device) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapons[device as usize] =
                p.arsenal.weapons[device as usize].saturating_add(1);
        }
    }
    pub fn unlock_weapon_program(&mut self, player: PlayerId, device: c6_rules::Device) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.weapon_programs[device as usize] = true;
        }
    }
    pub fn add_nuclear_city_hits(&mut self, player: PlayerId, hits: u32) {
        if let Some(p) = self.state.players.get_mut(player) {
            p.arsenal.city_hits += hits;
        }
    }

    pub(crate) fn expire_deal_payment(&mut self, index: usize, payer: PlayerId, preceding: usize) {
        let d = &mut self.state.diplomacy.deals[index];
        let payment = if payer == d.from {
            &mut d.terms.give
        } else {
            &mut d.terms.request
        };
        payment.gold_per_turn = 0;
        payment.resources.drain(..preceding);
        let (a, b) = (d.from, d.to);
        self.state.diplomacy.refresh_agreements(a, b);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        self.state.refresh_bonuses();
    }

    pub(crate) fn revoke_deal_open_borders(&mut self, index: usize, payer: PlayerId) {
        let d = &mut self.state.diplomacy.deals[index];
        if payer == d.from {
            d.terms.give.open_borders = false;
        } else {
            d.terms.request.open_borders = false;
        }
        let (a, b) = (d.from, d.to);
        self.state.diplomacy.refresh_agreements(a, b);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        self.state.refresh_bonuses();
    }

    pub(crate) fn append_deal_item(
        &mut self,
        index: usize,
        payer: PlayerId,
        kind: Option<crate::state::diplomacy::Exchange>,
        item: crate::diplomacy::assets::Item,
    ) {
        use crate::diplomacy::assets::Item;
        let d = &mut self.state.diplomacy.deals[index];
        assert!(d.active && (payer == d.from || payer == d.to));
        d.terms.exchange_order.extend(kind);
        let payment = if payer == d.from {
            &mut d.terms.give
        } else {
            &mut d.terms.request
        };
        match item {
            Item::Income(n) => payment.gold_per_turn = n,
            Item::Access => payment.open_borders = true,
            Item::Resource(k, n) => payment.resources.push((k, n)),
            _ => unreachable!("instant item is not a recurring payment"),
        }
        let (a, b) = (d.from, d.to);
        self.state.diplomacy.refresh_agreements(a, b);
        self.state.waypoints.clear();
        self.runtime
            .changes
            .diplomacy_changed(&mut self.state.derived, a, b);
        self.state.refresh_bonuses();
    }

    pub(crate) fn resume_trade_route(&mut self, id: TradeRouteId, path: Vec<PlotId>, turn: u32) {
        let Some(route) = self.state.trade_routes.get(id) else {
            return;
        };
        let old = (route.owner, route.path.clone());
        if let Some(route) = self.state.trade_routes.get_mut(id) {
            route.turns_remaining = 0;
            route.path = path.clone();
            route.started_turn = turn;
        }
        self.update_trade_traffic(old.0, &old.1, false);
        self.update_trade_traffic(old.0, &path, true);
        self.state.refresh_trade(old.0);
    }

    pub(crate) fn clear_last_holy_majority(&mut self, plot: PlotId) {
        self.clear_congress_holy_majority(plot);
    }

    pub(crate) fn take_free_city_research(&mut self) -> crate::state::game::FreeCityResearch {
        std::mem::take(&mut self.state.free_city_research)
    }
    pub(crate) fn share_free_city_tech_progress(&mut self, kind: TechKind, amount: i64) {
        let values = &mut self.state.free_city_research.technologies;
        if let Some((_, old)) = values.iter_mut().find(|(k, _)| *k == kind) {
            *old = amount;
        } else {
            values.push((kind, amount));
        }
    }
    pub(crate) fn share_free_city_civic_progress(&mut self, kind: CivicKind, amount: i64) {
        let values = &mut self.state.free_city_research.civics;
        let delta = if let Some((_, old)) = values.iter_mut().find(|(k, _)| *k == kind) {
            (amount - std::mem::replace(old, amount)).max(0)
        } else {
            values.push((kind, amount));
            amount
        };
        self.state.free_city_research.lifetime_culture += delta;
    }
}
