//! Only sampled effects and effects that can outlive their requirements need
//! authoritative storage. Keep these sparse, outside the hot relation matrix.
use super::{DiplomacyMatrix, DiplomaticMission, PromiseKind, Representation};
use c6_core::PlayerId;
use c6_rules::modifier::opinion::Opinion::{self, *};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpinionScore {
    pub value: i32,
    pub active: bool,
    pub turns_since_change: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct Entry {
    pub owner: PlayerId,
    pub other: PlayerId,
    pub kind: Opinion,
    pub score: OpinionScore,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) enum IncursionKind {
    Promise(PromiseKind),
    PaidForPeace,
    ShieldBonus,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct Incursion {
    pub owner: PlayerId,
    pub other: PlayerId,
    pub kind: IncursionKind,
    pub turn: u32,
}

/// Requirement states can outlive a score of zero. Never expose them
/// through Relation (in particular the other leader's warning timer).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequirements {
    /// Player Stats signals observed since meeting, independent of agenda assignment.
    pub feature_removals: i32,
    pub parks_constructed: i32,
    /// An alliance can outlive the original friendship. Renewal changes
    /// only the alliance date. The relation determines which remain active.
    pub friendship_on: Option<u32>,
    pub alliance_on: Option<u32>,
    /// Subject-turn samples can differ from the current treaties and from
    /// the tracker's active flag after a same-value reapplication.
    pub sampled_friend: bool,
    pub sampled_ally: bool,
    /// Last directed DefensivePact signal. Never used to join a war.
    pub sampled_pact: bool,
    /// HadFriendlyMeeting at the last PlayersMet signal involving the owner.
    pub sampled_meeting: bool,
    /// Once contact matures, only city changes resample geography.
    pub geography_contact_mature: bool,
    /// City Planner samples the subject on city and district events.
    pub district_lead: Option<c6_rules::modifier::opinion::AgendaLead>,
    pub district_contact_mature: bool,
    /// Fun Loving keeps the last structure signal even before first contact.
    pub happiness_lead: Option<c6_rules::modifier::opinion::AgendaLead>,
    /// PlayerMetXTurnsAgo becomes permanent at the observer's activation.
    pub agenda_contact_mature: bool,
    /// Wonder, Great Person and research comparisons open after ten turns.
    pub comparison_contact_mature: bool,
    pub minor_contact_mature: bool,
    pub walls_contact_mature: bool,
    pub religion_contact_mature: bool,
    pub population_contact_mature: bool,
    pub peacekeeper_contact_mature: bool,
    pub warmonger_declaration: bool,
    pub same_government: Option<bool>,
    pub liberated_on: Option<u32>,
    pub ignore_border: bool,
    pub near_border: bool,
    pub border_applied: bool,
    pub warned_on: u32,
    pub ignored_pledges: u32,
}

impl DiplomacyMatrix {
    pub fn requirements(&self, owner: PlayerId, other: PlayerId) -> PairRequirements {
        self.requirements
            .iter()
            .find(|e| (e.0, e.1) == (owner, other))
            .map_or_else(Default::default, |e| e.2)
    }

    pub fn tracked_pairs(&self) -> &[(PlayerId, PlayerId, PairRequirements)] {
        &self.requirements
    }

    /// Opinion held by owner concerning other. Instant effects use the
    /// incoming direction of access and representation.
    pub fn opinion(&self, owner: PlayerId, other: PlayerId, kind: Opinion) -> OpinionScore {
        let r = self.get(owner, other);
        let incoming = self.get(other, owner);
        let active = match kind {
            OpenBorders => !r.at_war && self.has_open_borders(other, owner),
            Delegation => {
                !r.at_war
                    && incoming.representation
                        == Representation::Present(DiplomaticMission::Delegation)
            }
            Embassy => {
                !r.at_war
                    && incoming.representation
                        == Representation::Present(DiplomaticMission::Embassy)
            }
            Occupation => incoming.occupies_original_city,
            Conversion => r.history.converted_on.is_some(),
            Peace => false,
            Demand => {
                return OpinionScore {
                    value: r.history.demands.value,
                    turns_since_change: r.history.demands.turns_since_change,
                    active: false,
                };
            }
            _ => {
                return self
                    .opinions
                    .iter()
                    .find(|e| (e.owner, e.other, e.kind) == (owner, other, kind))
                    .map_or_else(Default::default, |e| e.score);
            }
        };
        OpinionScore {
            value: if active { kind.def().amount } else { 0 },
            active,
            turns_since_change: 0,
        }
    }

    pub fn incursions(&self, owner: PlayerId, other: PlayerId, kind: PromiseKind) -> i32 {
        self.incursion_turns(owner, other, kind).count() as i32
    }

    pub fn incursion_turns(
        &self,
        owner: PlayerId,
        other: PlayerId,
        kind: PromiseKind,
    ) -> impl Iterator<Item = u32> + '_ {
        self.incursions
            .iter()
            .filter(move |e| {
                e.owner == owner && e.other == other && e.kind == IncursionKind::Promise(kind)
            })
            .map(|e| e.turn)
    }

    pub(in crate::state) fn set_opinion(
        &mut self,
        owner: PlayerId,
        other: PlayerId,
        kind: Opinion,
        score: OpinionScore,
    ) {
        if let Some(i) = self
            .opinions
            .iter()
            .position(|e| (e.owner, e.other, e.kind) == (owner, other, kind))
        {
            if score.value == 0 {
                self.opinions.remove(i);
            } else {
                self.opinions[i].score = score;
            }
        } else if score.value != 0 {
            self.opinions.push(Entry {
                owner,
                other,
                kind,
                score,
            });
        }
    }

    pub(in crate::state) fn requirement(
        &mut self,
        owner: PlayerId,
        other: PlayerId,
        kind: Opinion,
        met: bool,
    ) {
        let old = self.opinion(owner, other, kind);
        let value = kind.def().amount;
        // A simple effect only calls Activate on a change of value.
        if met && old.value != value {
            self.set_opinion(
                owner,
                other,
                kind,
                OpinionScore {
                    value,
                    active: true,
                    turns_since_change: 0,
                },
            );
        } else if !met && old.active && kind.def().recovery == 0 {
            self.set_opinion(owner, other, kind, OpinionScore::default());
        } else if !met && old.active {
            self.set_opinion(
                owner,
                other,
                kind,
                OpinionScore {
                    active: false,
                    ..old
                },
            );
        }
    }

    pub(super) fn treaties(&mut self, a: PlayerId, b: PlayerId) {
        let rel = self.get(a, b);
        let joint = self.joint_war_target(a, b).is_some();
        for (owner, other) in [(a, b), (b, a)] {
            self.requirement(owner, other, JointWar, joint);
            if rel.at_war {
                self.requirement(owner, other, Friendship, false);
                self.requirement(owner, other, TomyrisFriend, false);
                self.requirement(owner, other, EnkiduFriend, false);
                self.requirement(owner, other, Alliance, false);
                self.requirement(owner, other, DefensivePact, false);
                self.requirement(owner, other, NearBorder, false);
                self.requirement(owner, other, FriendlyMeeting, false);
                if let Some(entry) = self
                    .requirements
                    .iter_mut()
                    .find(|e| (e.0, e.1) == (owner, other))
                {
                    entry.2.border_applied = false;
                }
            }
        }
    }
}
