use crate::state::diplomacy::{
    OpinionScore, PromiseKind,
    opinion::{Incursion, IncursionKind},
};
use c6_core::PlayerId;
use c6_rules::modifier::opinion::Opinion;
impl crate::state::WorldMut<'_> {
    /// A positive first meeting answer writes history after PlayersMet.
    /// Each subsequent contact of the visitor samples all previous hosts.
    pub fn sample_friendly_meetings(&mut self, owner: PlayerId) {
        for i in 0..self.state.players.slot_count() {
            let other = PlayerId::new(i as u32);
            let Some(player) = self.state.players.get(other) else {
                continue;
            };
            let rel = self.state.diplomacy.get(owner, other);
            if !rel.history.had_friendly_meeting
                || !rel.met
                || player.kind != crate::state::PlayerKind::Major
            {
                continue;
            }
            let mut req = self.state.diplomacy.requirements(owner, other);
            if !req.sampled_meeting {
                req.sampled_meeting = true;
                self.state.diplomacy.requirement(
                    owner,
                    other,
                    Opinion::FriendlyMeeting,
                    !rel.at_war,
                );
                self.set_requirements(owner, other, req);
            }
        }
    }

    fn friendship_opinions(&mut self, owner: PlayerId, other: PlayerId, active: bool) {
        self.state
            .diplomacy
            .requirement(owner, other, Opinion::Friendship, active);
        let kind = match self.state.players.get(owner).and_then(|p| p.leader) {
            Some(c6_rules::Leader::Tomyris) => Opinion::TomyrisFriend,
            Some(c6_rules::Leader::Gilgamesh) => Opinion::EnkiduFriend,
            _ => return,
        };
        self.state.diplomacy.requirement(owner, other, kind, active);
    }

    pub(super) fn declaration(
        &mut self,
        a: PlayerId,
        b: PlayerId,
        friendship: bool,
        alliance: bool,
    ) {
        for (owner, other) in [(a, b), (b, a)] {
            let mut req = self.state.diplomacy.requirements(owner, other);
            if friendship {
                req.friendship_on = Some(self.state.turn());
                if !req.sampled_friend {
                    req.sampled_friend = true;
                    self.friendship_opinions(owner, other, true);
                }
            }
            if alliance {
                req.alliance_on = Some(self.state.turn());
            }
            self.set_requirements(owner, other, req);
        }
    }

    /// PlayerDeclaredWar watches the particular opponent on the signal.
    /// Peace clears the comparison even if another surprise war continues.
    pub(crate) fn tomyris_surprise_war(&mut self, actor: PlayerId, declared: bool) {
        if self
            .state
            .players
            .get(actor)
            .is_none_or(|p| p.kind != crate::state::PlayerKind::Major)
        {
            return;
        }
        for (id, p) in self.state.players.iter() {
            if id != actor
                && p.alive
                && p.leader == Some(c6_rules::Leader::Tomyris)
                && self.state.diplomacy.has_met(id, actor)
            {
                self.state
                    .diplomacy
                    .requirement(id, actor, Opinion::TomyrisSurpriseWar, declared);
            }
        }
    }

    /// Ally invalidates only at the subject's turn start. DeclaredFriend
    /// listens to that signal and to declaration, but ignores expiration.
    pub fn sample_treaty_opinions(&mut self, owner: PlayerId, other: PlayerId) {
        if self
            .state
            .players
            .get(owner)
            .is_some_and(|p| p.leader == Some(c6_rules::Leader::Gilgamesh))
        {
            let denounced = self.state.players.iter().any(|(id, p)| {
                p.alive
                    && p.kind == crate::state::PlayerKind::Major
                    && self.state.diplomacy.get(owner, id).friendship
                    && self
                        .state
                        .diplomacy
                        .get(other, id)
                        .history
                        .denounced_on
                        .is_some()
            });
            self.state.diplomacy.requirement(
                owner,
                other,
                Opinion::EnkiduDenouncedFriend,
                denounced,
            );
        }
        let rel = self.state.diplomacy.get(owner, other);
        let mut req = self.state.diplomacy.requirements(owner, other);
        if req.sampled_friend == rel.friendship && req.sampled_ally == rel.alliance {
            return;
        }
        if req.sampled_friend != rel.friendship {
            req.sampled_friend = rel.friendship;
            self.friendship_opinions(owner, other, rel.friendship);
        }
        if req.sampled_ally != rel.alliance {
            req.sampled_ally = rel.alliance;
            self.state
                .diplomacy
                .requirement(owner, other, Opinion::Alliance, rel.alliance);
            self.state.diplomacy.requirement(
                owner,
                other,
                Opinion::DefensivePact,
                req.sampled_pact && !rel.alliance && !rel.at_war,
            );
        }
        self.set_requirements(owner, other, req);
    }

    pub(super) fn pact_signal(&mut self, owner: PlayerId, other: PlayerId, met: bool) {
        let mut req = self.state.diplomacy.requirements(owner, other);
        req.sampled_pact = met;
        let rel = self.state.diplomacy.get(owner, other);
        self.state.diplomacy.requirement(
            owner,
            other,
            Opinion::DefensivePact,
            met && !req.sampled_ally && !rel.at_war && rel.met,
        );
        self.set_requirements(owner, other, req);
    }

    pub fn set_requirements(
        &mut self,
        a: PlayerId,
        b: PlayerId,
        value: crate::state::diplomacy::PairRequirements,
    ) {
        let pairs = &mut self.state.diplomacy.requirements;
        if let Some(entry) = pairs.iter_mut().find(|e| (e.0, e.1) == (a, b)) {
            if entry.2 == value {
                return;
            }
            entry.2 = value;
        } else if value != Default::default() {
            pairs.push((a, b, value));
        } else {
            return;
        }
    }
    pub(crate) fn iron_confederacy(&mut self, owner: PlayerId, other: PlayerId) {
        let count = |player| {
            self.state
                .players
                .iter()
                .filter(|(id, p)| {
                    *id != player
                        && p.alive
                        && p.kind == crate::state::PlayerKind::Major
                        && self
                            .state
                            .diplomacy
                            .get(player, *id)
                            .alliance_kind
                            .is_some()
                })
                .count()
        };
        let ours = count(owner);
        let theirs = count(other);
        self.state.diplomacy.requirement(
            owner,
            other,
            Opinion::ManyAlliances,
            ours > 0 && theirs >= ours,
        );
        self.state.diplomacy.requirement(
            owner,
            other,
            Opinion::FewAlliances,
            ours > 0 && theirs < ours,
        );
    }

    pub fn set_joint_emergency_opinion(&mut self, a: PlayerId, b: PlayerId, met: bool) {
        let kind = Opinion::SharedEmergency;
        for (owner, other) in [(a, b), (b, a)] {
            self.state.diplomacy.requirement(owner, other, kind, met);
        }
    }

    pub fn set_border_requirement(&mut self, a: PlayerId, b: PlayerId, met: bool) {
        self.state
            .diplomacy
            .requirement(a, b, Opinion::NearBorder, met);
    }

    pub fn set_opinion(&mut self, a: PlayerId, b: PlayerId, kind: Opinion, score: OpinionScore) {
        if self.state().diplomacy().opinion(a, b, kind) != score {
            self.state.diplomacy.set_opinion(a, b, kind, score);
        }
    }

    /// The warning stores only the latest turn. Keep every incursion
    /// separately until its owner ages it out, including same-turn repeats.
    pub fn record_incursion(&mut self, a: PlayerId, b: PlayerId, kind: PromiseKind) {
        let turn = self.state().turn();
        if turn > 0 && kind != PromiseKind::Troops {
            self.state.diplomacy.incursions.push(Incursion {
                owner: a,
                other: b,
                kind: IncursionKind::Promise(kind),
                turn,
            });
        }
    }

    // The declaration trigger watches only the player in the current
    // signal. A peace involving the subject clears it even in another war.
    pub(crate) fn warmonger_opinion(
        &mut self,
        owner: PlayerId,
        other: PlayerId,
        declaration: Option<bool>,
    ) {
        let d = &mut self.state.diplomacy;
        if !d.has_met(owner, other)
            || !self
                .state
                .players
                .get(other)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
        {
            return;
        }
        let occupied = d.get(other, owner).occupies_original_city;
        let mut req = d.requirements(owner, other);
        if let Some(declared) = declaration {
            req.warmonger_declaration = declared;
            self.set_requirements(owner, other, req);
        }
        self.state.diplomacy.requirement(
            owner,
            other,
            Opinion::Warmonger,
            occupied || req.warmonger_declaration,
        );
    }

    pub(crate) fn record_paid_peace(&mut self, other: PlayerId) {
        for (owner, p) in self.state.players.iter() {
            if owner != other && p.leader == Some(c6_rules::Leader::Gorgo) {
                self.state.diplomacy.incursions.push(Incursion {
                    owner,
                    other,
                    kind: IncursionKind::PaidForPeace,
                    turn: self.state.turn,
                });
            }
        }
    }

    /// Gorgo samples the first current major war in player order. While at
    /// peace, use the latest transition and fade each concession separately.
    pub(crate) fn shield_score(&mut self, owner: PlayerId, other: PlayerId) -> i32 {
        use IncursionKind::{PaidForPeace, ShieldBonus};
        let turn = self.state.turn;
        let mut peace = 15;
        let mut war = None;
        for (id, p) in self.state.players.iter() {
            if id == other || p.kind != crate::state::PlayerKind::Major {
                continue;
            }
            let rel = self.state.diplomacy.get(other, id);
            let elapsed = if rel.war_initialized {
                turn.saturating_sub(rel.war_changed_turn)
            } else {
                turn + 1
            };
            if rel.at_war {
                war = Some(elapsed);
                break;
            }
            peace = peace.min(elapsed.max(1));
        }
        let log = &mut self.state.diplomacy.incursions;
        let mut bonus = false;
        let mut penalty = 0;
        for e in log.iter().filter(|e| e.owner == owner && e.other == other) {
            match e.kind {
                ShieldBonus => bonus = true,
                PaidForPeace => {
                    let remaining = 30u32.saturating_sub(turn.saturating_sub(e.turn));
                    penalty += (8 * (remaining * 256 / 30)).div_ceil(256) as i32;
                }
                _ => {}
            }
        }
        let reward = Opinion::WithYourShield.def().amount;
        let base = match war {
            Some(0..11) => 0,
            Some(_) => {
                if !bonus {
                    log.push(Incursion {
                        owner,
                        other,
                        kind: ShieldBonus,
                        turn,
                    });
                }
                reward
            }
            None => {
                let ramp = peace * 256 / 15;
                let mut value = -((4 * ramp).div_ceil(256) as i32);
                if bonus {
                    value += ((256 - ramp) * reward as u32).div_ceil(256) as i32;
                    if peace == 15 {
                        log.retain(|e| {
                            e.owner != owner || e.other != other || e.kind != ShieldBonus
                        });
                    }
                }
                value
            }
        };
        match (base - penalty).clamp(-12, 12) {
            -1..=4 => 0,
            score => score,
        }
    }

    /// Destruction clears each survivor's records about the defeated
    /// player. The defeated player's own records survive revival.
    pub fn clear_incursions_by(&mut self, other: PlayerId) {
        self.state.diplomacy.incursions.retain(|e| {
            if e.other == other && e.owner != other {
                false
            } else {
                true
            }
        });
    }

    pub fn expire_incursions(&mut self, owner: PlayerId) {
        let turn = self.state().turn();
        self.state.diplomacy.incursions.retain(|e| {
            if e.owner == owner && turn.saturating_sub(e.turn) > 50 {
                false
            } else {
                true
            }
        });
    }

    pub fn advance_opinions(&mut self, owner: PlayerId) {
        self.state.diplomacy.opinions.retain_mut(|entry| {
            let score = &mut entry.score;
            if entry.owner == owner {
                let def = entry.kind.def();
                if score.active {
                    def.accumulate(&mut score.value, &mut score.turns_since_change);
                } else {
                    def.recover(&mut score.value, &mut score.turns_since_change);
                }
            }
            score.value != 0
        });
    }
}

impl crate::state::WorldMut<'_> {
    pub(super) fn refresh_age_opinions(&mut self, other: PlayerId) {
        for i in 0..self.state.players.slot_count() {
            let owner = PlayerId::new(i as u32);
            if owner != other && self.state.diplomacy.has_met(owner, other) {
                self.age_opinion(owner, other);
            }
        }
    }

    // Unlike the relative leads, these requirements listen directly to
    // contact and age changes, with no minimum relationship duration.
    pub fn age_opinion(&mut self, owner: PlayerId, other: PlayerId) {
        use c6_rules::{OpeningAgenda, modifier::opinion::Opinion::*};
        let Some(p) = self.state.players.get(owner) else {
            return;
        };
        let kinds = match p
            .random_agendas()
            .into_iter()
            .flatten()
            .find(|a| matches!(a, OpeningAgenda::Sycophant | OpeningAgenda::Sympathizer))
        {
            Some(OpeningAgenda::Sycophant) => [SycophantGolden, SycophantDark],
            Some(OpeningAgenda::Sympathizer) => [SympathizerGolden, SympathizerDark],
            _ => return,
        };
        let Some(q) = self.state.players.get(other) else {
            return;
        };
        if !p.alive || !q.alive || q.kind != crate::state::PlayerKind::Major {
            return;
        }
        let age = q.ages.age;
        for (kind, active) in kinds
            .into_iter()
            .zip([age.is_golden(), age == c6_rules::Age::Dark])
        {
            self.set_opinion(
                owner,
                other,
                kind,
                OpinionScore {
                    active,
                    value: if active { kind.def().amount } else { 0 },
                    turns_since_change: 0,
                },
            );
        }
    }
}
