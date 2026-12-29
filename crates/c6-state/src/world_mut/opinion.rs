use crate::diplomacy::{OpinionScore, PromiseKind, opinion::Incursion};
use c6_core::PlayerId;
use c6_rules::modifier::opinion::Opinion;
impl crate::WorldMut<'_> {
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
            }
            if alliance {
                req.alliance_on = Some(self.state.turn());
            }
            self.set_requirements(owner, other, req);
        }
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
