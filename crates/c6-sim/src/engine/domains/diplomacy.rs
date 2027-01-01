use crate::diplomacy;
use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::state::diplomacy::{DiplomaticMission, Representation};
use c6_core::PlayerId;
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
}

impl Dispatch<'_> {
    pub(in crate::engine) fn diplomacy(self, command: &DiplomacyOrder) -> Result<(), CommandError> {
        let actor = self.actor;
        let s = self.state();

        match *command {
            DiplomacyOrder::AnswerFirstMeeting {
                sender,
                stage,
                positive,
            } => {
                let meeting = diplomacy::meetings::prepare(s, actor, sender, stage, positive)
                    .ok_or("first meeting response unavailable")?;
                if let Some(w) = &mut self.world() {
                    diplomacy::meetings::answer(w, meeting, positive);
                }
                Ok(())
            }
            DiplomacyOrder::OfferMission { target, mission } => {
                diplomacy::missions::available(s, actor, target)
                    .filter(|kind| *kind == mission)
                    .ok_or("diplomatic mission unavailable")?;
                if let Some(w) = &mut self.world() {
                    w.set_representation(actor, target, Representation::Proposed(mission));
                    if w.players().get(target).unwrap().human_difficulty.is_none()
                        && let Some(accept) =
                            w.runtime().controller.as_ref().and_then(|c| {
                                c.diplomatic_proposal(w.state(), target, actor, mission)
                            })
                    {
                        w.issue(
                            target,
                            crate::Command::Diplomacy(DiplomacyOrder::AnswerMission {
                                sender: actor,
                                accept,
                            }),
                        )?;
                    }
                }
                Ok(())
            }
            DiplomacyOrder::AnswerMission { sender, accept } => {
                let mission = diplomacy::missions::pending(s, actor, sender)
                    .ok_or("no proposed diplomatic mission")?;
                if let Some(w) = &mut self.world() {
                    diplomacy::missions::answer(w, sender, actor, mission, accept);
                }
                Ok(())
            }
            DiplomacyOrder::ProposeEmergency(key) => {
                if !diplomacy::congress::emergency::proposals(s, actor).any(|e| e == key) {
                    return Err("emergency request unavailable".into());
                }
                if let Some(w) = &mut self.world() {
                    diplomacy::congress::emergency::submit(w, actor, key);
                }
                Ok(())
            }
            DiplomacyOrder::Denounce { target } => {
                if !diplomacy::statements::can_denounce(s, actor, target) {
                    return Err("cannot denounce".into());
                }
                if let Some(w) = &mut self.world() {
                    diplomacy::statements::denounce(w, actor, target);
                }
                Ok(())
            }
            DiplomacyOrder::DeclareWar { target }
            | DiplomacyOrder::DeclareWarWithCause { target, .. } => {
                let requested = if let DiplomacyOrder::DeclareWarWithCause { cause, .. } = command {
                    Some(*cause)
                } else {
                    None
                };
                let cause = diplomacy::casus::select(s, actor, target, requested)?;
                if let Some(w) = &mut self.world() {
                    diplomacy::war::declare_with_cause(w, actor, target, cause);
                }
                Ok(())
            }
            DiplomacyOrder::RequestPromise { target, kind } => {
                if !diplomacy::statements::can_request(s, actor, target, kind) {
                    return Err("cannot request promise".into());
                }
                if let Some(w) = &mut self.world() {
                    diplomacy::statements::request(kind, w, actor, target);
                    w.react(target, crate::runtime::Signal::PromiseRequested(actor, kind));
                }
                Ok(())
            }
            DiplomacyOrder::AnswerPromise {
                requester,
                kind,
                accept,
            } => {
                if !diplomacy::statements::can_answer(s, actor, requester, kind) {
                    return Err("no promise request".into());
                }
                if let Some(w) = &mut self.world() {
                    diplomacy::statements::answer(kind, w, actor, requester, accept);
                }
                Ok(())
            }
            DiplomacyOrder::MakePeace { target } => {
                diplomacy::can_make_peace(s, actor, target)?;
                if let Some(terms) = diplomacy::conquest::peace_terms(s, actor, target) {
                    let plan = diplomacy::deals::prepare(
                        s,
                        actor,
                        diplomacy::deals::Order::Offer { to: target, terms },
                    )?;
                    if let Some(w) = &mut self.world() {
                        diplomacy::deals::apply(w, plan);
                    }
                    Ok(())
                } else {
                    if let Some(w) = &mut self.world() {
                        diplomacy::war::peace(w, actor, target);
                    }
                    Ok(())
                }
            }
            DiplomacyOrder::Levy { city_state } => {
                let cost = diplomacy::levy::prepare(s, actor, city_state)?;
                if let Some(w) = &mut self.world() {
                    diplomacy::levy::apply(w, actor, city_state, cost);
                }
                Ok(())
            }
            DiplomacyOrder::ReturnLevy { city_state } => {
                s.players().get(city_state).ok_or("unknown levy subject")?;
                if let Some(w) = &mut self.world() {
                    diplomacy::levy::return_units(w, actor, city_state);
                }
                Ok(())
            }
            DiplomacyOrder::SendEnvoy { city_state } => {
                diplomacy::can_send_envoy(s, actor, city_state)?;
                if let Some(w) = &mut self.world() {
                    diplomacy::send_envoy(w, actor, city_state);
                }
                Ok(())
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
        let s = self.state();

        let turn = s.turn();
        let (choice, count) = match order {
            IndicateDesire(wants) => {
                if let Some(w) = &mut self.world() {
                    w.set_congress_wants_meeting(id, wants);
                }
                return Ok(());
            }
            Consider => {
                if let Some(w) = &mut self.world() {
                    w.mark_congress_considered(id, turn);
                }
                return Ok(());
            }
            SubmitTurn => {
                let in_session = !s.congress().agenda.is_empty();
                if let Some(w) = &mut self.world() {
                    w.submit_congress_turn(id, turn, in_session);
                }
                return Ok(());
            }
            SelectDiscussion(key) => {
                if !congress::emergency::can_call(s) {
                    return Err("special session unavailable".into());
                }
                if let Some(w) = &mut self.world() {
                    congress::emergency::submit(w, id, key);
                }
                return Ok(());
            }
            SelectResolution(choice) | VoteResolution { choice, .. } => {
                let issue = choice.target.issue();
                if !congress::selections(s, id, issue).contains(&choice.target) {
                    return Err("unavailable resolution target".into());
                }
                let VoteResolution { votes, .. } = order else {
                    let votes = s.congress().ballot(id, issue).map_or(0, |v| v.votes);
                    if let Some(w) = &mut self.world() {
                        w.set_congress_ballot(id, Vote { choice, votes });
                    }
                    return Ok(());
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
        let limit = Vote::limit(favor, s.game_speed());
        let votes = count.unsigned_abs().min(limit) as u16;
        let mut vote = Vote { choice, votes };
        let cost = vote.cost(s.game_speed());
        // The resolution setter clamps negative votes to zero *after*
        // computing the charge. Discussion counts retain their sign.
        if count < 0 && !matches!(choice.target, Target::Emergency(_) | Target::Competition(_)) {
            vote.votes = 0;
        }

        if let Some(w) = &mut self.world() {
            w.change_diplomatic_favor(id, -cost);
            w.set_congress_ballot(id, vote);
        }
        Ok(())
    }
}
