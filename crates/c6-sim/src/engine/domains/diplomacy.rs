use crate::diplomacy;
use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, GameEvent};
use c6_core::{PlayerId, PlotId};
use crate::state::diplomacy::{DiplomaticMission, Representation};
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
    pub(in crate::engine) fn diplomacy(
        self,
        actor: PlayerId,
        command: &DiplomacyOrder,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let (r, s, ids) = (sim.rules(), &sim.state, sim.stock_ids);
        match *command {
            DiplomacyOrder::AnswerFirstMeeting {
                sender,
                stage,
                positive,
            } => {
                let meeting = diplomacy::meetings::prepare(s, actor, sender, stage, positive)
                    .ok_or("first meeting response unavailable")?;
                self.edit(|r, w, _| diplomacy::meetings::answer(r, w, meeting, positive))
            }
            DiplomacyOrder::OfferMission { target, mission } => {
                diplomacy::missions::available(ids, s, actor, target)
                    .filter(|kind| *kind == mission)
                    .ok_or("diplomatic mission unavailable")?;
                self.edit(|_, w, events| {
                    w.set_representation(actor, target, Representation::Proposed(mission));
                    events.push(GameEvent::MissionOffered {
                        sender: actor,
                        host: target,
                        mission,
                    });
                })
            }
            DiplomacyOrder::AnswerMission { sender, accept } => {
                let mission = diplomacy::missions::pending(s, actor, sender)
                    .ok_or("no proposed diplomatic mission")?;
                self.edit(|r, w, events| {
                    let established =
                        diplomacy::missions::answer(r, w, sender, actor, mission, accept);
                    events.push(GameEvent::MissionResolved {
                        sender,
                        host: actor,
                        mission,
                        established,
                    });
                })
            }
            DiplomacyOrder::ProposeEmergency(key) => {
                if !diplomacy::congress::emergency::proposals(s, actor).any(|e| e == key) {
                    return Err("emergency request unavailable".into());
                }
                self.edit(|_, w, events| {
                    diplomacy::congress::emergency::submit(w, actor, key, events)
                })
            }
            DiplomacyOrder::Denounce { target } => {
                if !diplomacy::statements::can_denounce(s, actor, target) {
                    return Err("cannot denounce".into());
                }
                self.edit(|_, w, events| diplomacy::statements::denounce(w, actor, target, events))
            }
            DiplomacyOrder::DeclareWar { target }
            | DiplomacyOrder::DeclareWarWithCause { target, .. } => {
                let requested = if let DiplomacyOrder::DeclareWarWithCause { cause, .. } = command {
                    Some(*cause)
                } else {
                    None
                };
                let cause = diplomacy::casus::select(r, ids, s, actor, target, requested)?;
                self.edit(|r, w, events| {
                    diplomacy::war::declare_with_cause(r, ids, w, actor, target, cause, events);
                })
            }
            DiplomacyOrder::RequestPromise { target, kind } => {
                if !diplomacy::statements::can_request_kind(s, actor, target, kind) {
                    return Err("cannot request promise".into());
                }
                self.edit(|_, w, events| {
                    diplomacy::statements::request(kind, w, actor, target, events)
                })
            }
            DiplomacyOrder::RequestConversionPromise { target } => {
                if !diplomacy::statements::can_request(s, actor, target) {
                    return Err("cannot request promise".into());
                }
                self.edit(|_, w, events| {
                    diplomacy::statements::request(
                        crate::state::diplomacy::PromiseKind::Conversion,
                        w,
                        actor,
                        target,
                        events,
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
                self.edit(|_, w, events| {
                    diplomacy::statements::answer(kind, w, actor, requester, accept, events)
                })
            }
            DiplomacyOrder::AnswerConversionPromise { requester, accept } => {
                if !diplomacy::statements::can_answer(s, actor, requester) {
                    return Err("no conversion request".into());
                }
                self.edit(|_, w, events| {
                    diplomacy::statements::answer(
                        crate::state::diplomacy::PromiseKind::Conversion,
                        w,
                        actor,
                        requester,
                        accept,
                        events,
                    )
                })
            }
            DiplomacyOrder::MakePeace { target } => {
                diplomacy::can_make_peace(s, actor, target)?;
                if let Some(terms) = diplomacy::conquest::peace_terms(s, actor, target) {
                    let plan = diplomacy::deals::prepare(
                        r,
                        ids,
                        s,
                        actor,
                        diplomacy::deals::Order::Offer { to: target, terms },
                    )?;
                    self.edit(|r, w, events| diplomacy::deals::apply(r, ids, w, plan, events))
                } else {
                    self.edit(|r, w, events| {
                        diplomacy::war::peace(r, w, actor, target, events);
                    })
                }
            }
            DiplomacyOrder::Levy { city_state } => {
                let cost = diplomacy::levy::prepare(r, s, actor, city_state)?;
                self.edit(|r, w, _| {
                    diplomacy::levy::apply(r, w, actor, city_state, cost);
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
                self.edit(|_, w, _| {
                    w.dismiss_usurpation(actor, city_state, location);
                })
            }
            DiplomacyOrder::ReturnLevy { city_state } => {
                s.players().get(city_state).ok_or("unknown levy subject")?;
                self.edit(|r, w, _| {
                    diplomacy::levy::return_units(r, w, actor, city_state);
                })
            }
            DiplomacyOrder::SendEnvoy { city_state } => {
                diplomacy::can_send_envoy(s, actor, city_state)?;
                self.edit(|r, w, _| {
                    diplomacy::send_envoy(r, w, actor, city_state);
                })
            }
        }
    }
}
