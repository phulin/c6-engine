use crate::diplomacy;
use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::state::diplomacy::{DiplomaticMission, Representation};
use c6_core::{PlayerId, PlotId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiplomacyOrder {
    AnswerFirstMeeting {
        sender: PlayerId,
        stage: crate::state::diplomacy::FirstMeetingStage,
        positive: bool,
    },
    OfferMission {
        target: PlayerId,
        mission: DiplomaticMission,
    },
    AnswerMission {
        sender: PlayerId,
        accept: bool,
    },
    ProposeEmergency(crate::state::congress::EmergencyKey),
    DeclareWar {
        target: PlayerId,
    },
    /// Offer default peace terms to a major. The other seat responds with
    /// a deal order. A city-state settles immediately.
    MakePeace {
        target: PlayerId,
    },
    Levy {
        city_state: PlayerId,
    },
    SendEnvoy {
        city_state: PlayerId,
    },
    Denounce {
        target: PlayerId,
    },
    DeclareWarWithCause {
        target: PlayerId,
        cause: crate::state::diplomacy::WarCause,
    },
    RequestConversionPromise {
        target: PlayerId,
    },
    AnswerConversionPromise {
        requester: PlayerId,
        accept: bool,
    },
    RequestPromise {
        target: PlayerId,
        kind: crate::state::diplomacy::PromiseKind,
    },
    AnswerPromise {
        requester: PlayerId,
        kind: crate::state::diplomacy::PromiseKind,
        accept: bool,
    },
    /// Return the caller's levied units and reset the provider's counter.
    ReturnLevy {
        city_state: PlayerId,
    },
    DismissUsurpation {
        city_state: PlayerId,
        location: Option<PlotId>,
    },
}

impl Dispatch<'_> {
    pub(in crate::engine) fn diplomacy(self, command: &DiplomacyOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        match *command {
            DiplomacyOrder::AnswerFirstMeeting {
                sender,
                stage,
                positive,
            } => {
                let meeting = diplomacy::meetings::prepare(s, actor, sender, stage, positive)
                    .ok_or("first meeting response unavailable")?;
                self.edit(|w| diplomacy::meetings::answer(w, meeting, positive))
            }
            DiplomacyOrder::OfferMission { target, mission } => {
                diplomacy::missions::available(s, actor, target)
                    .filter(|kind| *kind == mission)
                    .ok_or("diplomatic mission unavailable")?;
                self.edit(|w| {
                    w.set_representation(actor, target, Representation::Proposed(mission));
                })
            }
            DiplomacyOrder::AnswerMission { sender, accept } => {
                let mission = diplomacy::missions::pending(s, actor, sender)
                    .ok_or("no proposed diplomatic mission")?;
                self.edit(|w| {
                    diplomacy::missions::answer(w, sender, actor, mission, accept);
                })
            }
            DiplomacyOrder::ProposeEmergency(key) => {
                if !diplomacy::congress::emergency::proposals(s, actor).any(|e| e == key) {
                    return Err("emergency request unavailable".into());
                }
                self.edit(|w| diplomacy::congress::emergency::submit(w, actor, key))
            }
            DiplomacyOrder::Denounce { target } => {
                if !diplomacy::statements::can_denounce(s, actor, target) {
                    return Err("cannot denounce".into());
                }
                self.edit(|w| diplomacy::statements::denounce(w, actor, target))
            }
            DiplomacyOrder::DeclareWar { target }
            | DiplomacyOrder::DeclareWarWithCause { target, .. } => {
                let requested = if let DiplomacyOrder::DeclareWarWithCause { cause, .. } = command {
                    Some(*cause)
                } else {
                    None
                };
                let cause = diplomacy::casus::select(r, s, actor, target, requested)?;
                self.edit(|w| {
                    diplomacy::war::declare_with_cause(w, actor, target, cause);
                })
            }
            DiplomacyOrder::RequestPromise { target, kind } => {
                if !diplomacy::statements::can_request_kind(s, actor, target, kind) {
                    return Err("cannot request promise".into());
                }
                self.edit(|w| diplomacy::statements::request(kind, w, actor, target))
            }
            DiplomacyOrder::RequestConversionPromise { target } => {
                if !diplomacy::statements::can_request(s, actor, target) {
                    return Err("cannot request promise".into());
                }
                self.edit(|w| {
                    diplomacy::statements::request(
                        crate::state::diplomacy::PromiseKind::Conversion,
                        w,
                        actor,
                        target,
                    )
                })
            }
            DiplomacyOrder::AnswerPromise {
                requester,
                kind,
                accept,
            } => {
                if !diplomacy::statements::can_answer_kind(s, actor, requester, kind) {
                    return Err("no promise request".into());
                }
                self.edit(|w| diplomacy::statements::answer(kind, w, actor, requester, accept))
            }
            DiplomacyOrder::AnswerConversionPromise { requester, accept } => {
                if !diplomacy::statements::can_answer(s, actor, requester) {
                    return Err("no conversion request".into());
                }
                self.edit(|w| {
                    diplomacy::statements::answer(
                        crate::state::diplomacy::PromiseKind::Conversion,
                        w,
                        actor,
                        requester,
                        accept,
                    )
                })
            }
            DiplomacyOrder::MakePeace { target } => {
                diplomacy::can_make_peace(s, actor, target)?;
                if let Some(terms) = diplomacy::conquest::peace_terms(s, actor, target) {
                    let plan = diplomacy::deals::prepare(
                        r,
                        s,
                        actor,
                        diplomacy::deals::Order::Offer { to: target, terms },
                    )?;
                    self.edit(|w| diplomacy::deals::apply(w, plan))
                } else {
                    self.edit(|w| {
                        diplomacy::war::peace(w, actor, target);
                    })
                }
            }
            DiplomacyOrder::Levy { city_state } => {
                let cost = diplomacy::levy::prepare(r, s, actor, city_state)?;
                self.edit(|w| {
                    diplomacy::levy::apply(w, actor, city_state, cost);
                })
            }
            DiplomacyOrder::DismissUsurpation {
                city_state,
                location,
            } => {
                if !(s
                    .usurpation_notices(actor)
                    .any(|entry| entry == (city_state, location)))
                {
                    return Err("no matching usurpation notice".into());
                }
                self.edit(|w| {
                    w.dismiss_usurpation(actor, city_state, location);
                })
            }
            DiplomacyOrder::ReturnLevy { city_state } => {
                s.players().get(city_state).ok_or("unknown levy subject")?;
                self.edit(|w| {
                    diplomacy::levy::return_units(w, actor, city_state);
                })
            }
            DiplomacyOrder::SendEnvoy { city_state } => {
                diplomacy::can_send_envoy(s, actor, city_state)?;
                self.edit(|w| {
                    diplomacy::send_envoy(w, actor, city_state);
                })
            }
        }
    }
}

impl Dispatch<'_> {
    pub(in crate::engine) fn congress(
        self,
        order: crate::CongressOrder,
    ) -> Result<(), CommandError> {
        use crate::state::congress::{Resolution, Target, Vote};
        use diplomacy::congress::{self, Order::*};
        let id = self.actor;
        let sim = self.sim();
        let s = sim.state();
        let turn = s.turn();
        let (choice, count) = match order {
            IndicateDesire(wants) => {
                return self.edit(|w| w.congress_mut().delegate_mut(id).wants_meeting = wants);
            }
            Consider => {
                return self.edit(|w| w.congress_mut().delegate_mut(id).considered = Some(turn));
            }
            SubmitTurn => {
                let in_session = !s.congress().agenda.is_empty();
                return self.edit(|w| {
                    let d = w.congress_mut().delegate_mut(id);
                    d.completed = Some(turn);
                    d.submitted = in_session;
                });
            }
            SelectDiscussion(key) => {
                if !congress::emergency::can_call(s) {
                    return Err("special session unavailable".into());
                }
                return self.edit(|w| congress::emergency::submit(w, id, key));
            }
            SelectResolution(choice) | VoteResolution { choice, .. } => {
                let issue = choice.target.issue();
                if !congress::selections(sim.rules(), s, id, issue).contains(&choice.target) {
                    return Err("unavailable resolution target".into());
                }
                let VoteResolution { votes, .. } = order else {
                    let votes = s.congress().ballot(id, issue).map_or(0, |v| v.votes);
                    return self.edit(|w| w.congress_mut().set_ballot(id, Vote { choice, votes }));
                };
                (choice, votes)
            }
            VoteDiscussion {
                participants,
                votes,
            } => {
                let target = congress::operations::discussion(s, participants)
                    .ok_or("unknown discussion")?;
                (
                    Resolution {
                        target,
                        support: votes > 0,
                    },
                    votes,
                )
            }
        };
        let favor = s.players().get(id).unwrap().diplomatic_favor;
        let scale = s.game_speed().adjust(5);
        let limit = (((4.0 * favor.max(0) as f32 / scale as f32 + 1.0).sqrt() + 1.0) * 0.5) as u32;
        let votes = count.unsigned_abs().min(limit) as u16;
        let mut vote = Vote { choice, votes };
        let cost = vote.cost(s.game_speed());
        // The resolution setter clamps negative votes to zero *after*
        // computing the charge. Discussion counts retain their sign.
        if count < 0 && !matches!(choice.target, Target::Emergency(_) | Target::Competition(_)) {
            vote.votes = 0;
        }

        self.edit(|w| {
            w.player_mut(id).unwrap().change_diplomatic_favor(-cost);
            w.congress_mut().set_ballot(id, vote);
        })
    }
}
