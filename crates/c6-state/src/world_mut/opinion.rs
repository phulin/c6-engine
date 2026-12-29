use crate::diplomacy::{OpinionScore, PromiseKind, opinion::Incursion};
use c6_core::PlayerId;
use c6_rules::modifier::opinion::Opinion;
impl crate::WorldMut<'_> {
    pub fn edit_age(&mut self, id: PlayerId, update: impl FnOnce(&mut crate::AgeProgress)) {
        let Some(p) = self.state.players.get_mut(id) else {
            return;
        };
        let old = p.ages.age;
        update(&mut p.ages);
        if old != p.ages.age {
            self.refresh_age_opinions(id);
        }
        self.deltas.push(crate::Delta::AgeChanged { player: id });
    }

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
                || player.kind != crate::PlayerKind::Major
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
                    self.state
                        .diplomacy
                        .requirement(owner, other, Opinion::Friendship, true);
                }
            }
            if alliance {
                req.alliance_on = Some(self.state.turn());
            }
            self.set_requirements(owner, other, req);
        }
    }

    /// Ally invalidates only at the subject's turn start. DeclaredFriend
    /// listens to that signal and to declaration, but ignores expiration.
    pub fn sample_treaty_opinions(&mut self, owner: PlayerId, other: PlayerId) {
        let rel = self.state.diplomacy.get(owner, other);
        let mut req = self.state.diplomacy.requirements(owner, other);
        if req.sampled_friend == rel.friendship && req.sampled_ally == rel.alliance {
            return;
        }
        if req.sampled_friend != rel.friendship {
            req.sampled_friend = rel.friendship;
            self.state
                .diplomacy
                .requirement(owner, other, Opinion::Friendship, rel.friendship);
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
        value: crate::diplomacy::PairRequirements,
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
        self.deltas
            .push(crate::Delta::DiplomaticOpinionChanged { a, b });
    }
    pub fn set_joint_emergency_opinion(&mut self, a: PlayerId, b: PlayerId, met: bool) {
        let kind = Opinion::SharedEmergency;
        for (owner, other) in [(a, b), (b, a)] {
            let old = self.state.diplomacy.opinion(owner, other, kind);
            self.state.diplomacy.requirement(owner, other, kind, met);
            if old != self.state.diplomacy.opinion(owner, other, kind) {
                self.deltas
                    .push(crate::Delta::DiplomaticOpinionChanged { a: owner, b: other });
            }
        }
    }

    pub fn set_border_requirement(&mut self, a: PlayerId, b: PlayerId, met: bool) {
        self.state
            .diplomacy
            .requirement(a, b, Opinion::NearBorder, met);
        self.deltas
            .push(crate::Delta::DiplomaticOpinionChanged { a, b });
    }

    pub fn set_opinion(&mut self, a: PlayerId, b: PlayerId, kind: Opinion, score: OpinionScore) {
        if self.state().diplomacy().opinion(a, b, kind) != score {
            self.state.diplomacy.set_opinion(a, b, kind, score);
            self.deltas
                .push(crate::Delta::DiplomaticOpinionChanged { a, b });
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
                kind,
                turn,
            });
            self.deltas
                .push(crate::Delta::DiplomaticOpinionChanged { a, b });
        }
    }

    /// Destruction clears each survivor's records about the defeated
    /// player. The defeated player's own records survive revival.
    pub fn clear_incursions_by(&mut self, other: PlayerId) {
        self.state.diplomacy.incursions.retain(|e| {
            if e.other == other && e.owner != other {
                self.deltas.push(crate::Delta::DiplomaticOpinionChanged {
                    a: e.owner,
                    b: other,
                });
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
                self.deltas.push(crate::Delta::DiplomaticOpinionChanged {
                    a: owner,
                    b: e.other,
                });
                false
            } else {
                true
            }
        });
    }

    pub fn recover_opinions(&mut self, owner: PlayerId) {
        self.state.diplomacy.opinions.retain_mut(|entry| {
            let score = &mut entry.score;
            if entry.owner == owner && !score.active {
                entry
                    .kind
                    .def()
                    .recover(&mut score.value, &mut score.recovery_turns);
                self.deltas.push(crate::Delta::DiplomaticOpinionChanged {
                    a: owner,
                    b: entry.other,
                });
            }
            score.value != 0
        });
    }
}

impl crate::WorldMut<'_> {
    fn refresh_age_opinions(&mut self, other: PlayerId) {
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
        if !p.alive || !q.alive || q.kind != crate::PlayerKind::Major {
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
                    recovery_turns: 0,
                },
            );
        }
    }
}
