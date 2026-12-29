use crate::diplomacy;
use crate::engine::{CommandError, GameEvent, Simulator};
use c6_core::{PlayerId, PlotId};
use c6_state::diplomacy::{DiplomaticMission, Representation};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DiplomacyOrder {
    AnswerFirstMeeting {
        sender: PlayerId,
        stage: c6_state::diplomacy::FirstMeetingStage,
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
    ProposeEmergency(c6_state::congress::EmergencyKey),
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
        cause: c6_state::diplomacy::WarCause,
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
        kind: c6_state::diplomacy::PromiseKind,
    },
    AnswerPromise {
        requester: PlayerId,
        kind: c6_state::diplomacy::PromiseKind,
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

pub(in crate::engine) enum Plan {
    AnswerFirstMeeting(c6_state::diplomacy::FirstMeeting, bool),
    OfferMission(PlayerId, DiplomaticMission),
    AnswerMission(PlayerId, DiplomaticMission, bool),
    ProposeEmergency(c6_state::congress::EmergencyKey),
    DeclareWar(PlayerId, c6_state::diplomacy::WarCause),
    Denounce(PlayerId),
    RequestPromise(PlayerId, c6_state::diplomacy::PromiseKind),
    AnswerPromise(PlayerId, c6_state::diplomacy::PromiseKind, bool),
    MakePeace(PlayerId),
    OfferPeace(diplomacy::deals::Plan),
    Levy(PlayerId, i64),
    ReturnLevy(PlayerId),
    DismissUsurpation(PlayerId, Option<PlotId>),
    SendEnvoy(PlayerId),
}

impl Simulator {
    pub(in crate::engine) fn prepare_diplomacy(
        &self,
        actor: PlayerId,
        command: &DiplomacyOrder,
    ) -> Result<Plan, CommandError> {
        match command {
            DiplomacyOrder::AnswerFirstMeeting {
                sender,
                stage,
                positive,
            } => diplomacy::meetings::prepare(&self.state, actor, *sender, *stage, *positive)
                .map(|meeting| Plan::AnswerFirstMeeting(meeting, *positive))
                .ok_or_else(|| CommandError::Rule("first meeting response unavailable".into())),
            DiplomacyOrder::OfferMission { target, mission } => {
                diplomacy::missions::available(self.stock_ids, &self.state, actor, *target)
                    .filter(|kind| kind == mission)
                    .map(|kind| Plan::OfferMission(*target, kind))
                    .ok_or_else(|| CommandError::Rule("diplomatic mission unavailable".into()))
            }
            DiplomacyOrder::AnswerMission { sender, accept } => {
                diplomacy::missions::pending(&self.state, actor, *sender)
                    .map(|kind| Plan::AnswerMission(*sender, kind, *accept))
                    .ok_or_else(|| CommandError::Rule("no proposed diplomatic mission".into()))
            }
            DiplomacyOrder::ProposeEmergency(key) => {
                diplomacy::congress::emergency::proposals(&self.state, actor)
                    .any(|e| e == *key)
                    .then_some(Plan::ProposeEmergency(*key))
                    .ok_or_else(|| CommandError::Rule("emergency request unavailable".into()))
            }
            DiplomacyOrder::DeclareWar { target }
            | DiplomacyOrder::DeclareWarWithCause { target, .. } => {
                let requested = if let DiplomacyOrder::DeclareWarWithCause { cause, .. } = command {
                    Some(*cause)
                } else {
                    None
                };
                diplomacy::casus::select(
                    &self.rules,
                    self.stock_ids,
                    &self.state,
                    actor,
                    *target,
                    requested,
                )
                .map(|cause| Plan::DeclareWar(*target, cause))
                .map_err(|m| CommandError::Rule(m.into()))
            }
            DiplomacyOrder::Denounce { target } => {
                diplomacy::statements::can_denounce(&self.state, actor, *target)
                    .then_some(Plan::Denounce(*target))
                    .ok_or_else(|| CommandError::Rule("cannot denounce".into()))
            }
            DiplomacyOrder::RequestPromise { target, kind } => {
                diplomacy::statements::can_request_kind(&self.state, actor, *target, *kind)
                    .then_some(Plan::RequestPromise(*target, *kind))
                    .ok_or_else(|| CommandError::Rule("cannot request promise".into()))
            }
            DiplomacyOrder::AnswerPromise {
                requester,
                kind,
                accept,
            } => diplomacy::statements::can_answer_kind(&self.state, actor, *requester, *kind)
                .then_some(Plan::AnswerPromise(*requester, *kind, *accept))
                .ok_or_else(|| CommandError::Rule("no promise request".into())),
            DiplomacyOrder::RequestConversionPromise { target } => {
                diplomacy::statements::can_request(&self.state, actor, *target)
                    .then_some(Plan::RequestPromise(
                        *target,
                        c6_state::diplomacy::PromiseKind::Conversion,
                    ))
                    .ok_or_else(|| CommandError::Rule("cannot request promise".into()))
            }
            DiplomacyOrder::AnswerConversionPromise { requester, accept } => {
                diplomacy::statements::can_answer(&self.state, actor, *requester)
                    .then_some(Plan::AnswerPromise(
                        *requester,
                        c6_state::diplomacy::PromiseKind::Conversion,
                        *accept,
                    ))
                    .ok_or_else(|| CommandError::Rule("no conversion request".into()))
            }
            DiplomacyOrder::MakePeace { target } => {
                diplomacy::can_make_peace(&self.state, actor, *target)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                if let Some(terms) = diplomacy::conquest::peace_terms(&self.state, actor, *target) {
                    diplomacy::deals::prepare(
                        &self.rules,
                        self.stock_ids,
                        &self.state,
                        actor,
                        diplomacy::deals::Order::Offer { to: *target, terms },
                    )
                    .map(Plan::OfferPeace)
                    .map_err(|m| CommandError::Rule(m.into()))
                } else {
                    Ok(Plan::MakePeace(*target))
                }
            }
            DiplomacyOrder::Levy { city_state } => {
                diplomacy::levy::prepare(&self.rules, &self.state, actor, *city_state)
                    .map(|cost| Plan::Levy(*city_state, cost))
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            DiplomacyOrder::DismissUsurpation {
                city_state,
                location,
            } => self
                .state
                .usurpation_notices(actor)
                .any(|entry| entry == (*city_state, *location))
                .then_some(Plan::DismissUsurpation(*city_state, *location))
                .ok_or_else(|| CommandError::Rule("no matching usurpation notice".into())),
            DiplomacyOrder::ReturnLevy { city_state } => self
                .state
                .players()
                .get(*city_state)
                .map(|_| Plan::ReturnLevy(*city_state))
                .ok_or_else(|| CommandError::Rule("unknown levy subject".into())),
            DiplomacyOrder::SendEnvoy { city_state } => {
                diplomacy::can_send_envoy(&self.state, actor, *city_state)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SendEnvoy(*city_state))
            }
        }
    }

    pub(in crate::engine) fn apply_diplomacy(
        &mut self,
        actor: PlayerId,
        plan: Plan,
        events: &mut Vec<GameEvent>,
    ) {
        match plan {
            Plan::AnswerFirstMeeting(meeting, positive) => diplomacy::meetings::answer(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                meeting,
                positive,
            ),
            Plan::OfferMission(host, mission) => {
                self.state.world_mut(&mut self.deltas).set_representation(
                    actor,
                    host,
                    Representation::Proposed(mission),
                );
                events.push(GameEvent::MissionOffered {
                    sender: actor,
                    host,
                    mission,
                });
            }
            Plan::AnswerMission(sender, mission, accept) => {
                let established = diplomacy::missions::answer(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    sender,
                    actor,
                    mission,
                    accept,
                );
                events.push(GameEvent::MissionResolved {
                    sender,
                    host: actor,
                    mission,
                    established,
                });
            }
            Plan::ProposeEmergency(key) => diplomacy::congress::emergency::submit(
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                key,
                events,
            ),
            Plan::Denounce(target) => diplomacy::statements::denounce(
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                target,
                events,
            ),
            Plan::RequestPromise(target, kind) => diplomacy::statements::request(
                kind,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                target,
                events,
            ),
            Plan::AnswerPromise(requester, kind, accept) => diplomacy::statements::answer(
                kind,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                requester,
                accept,
                events,
            ),
            Plan::DeclareWar(target, cause) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::war::declare_with_cause(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                    target,
                    cause,
                    events,
                );
            }
            Plan::OfferPeace(plan) => diplomacy::deals::apply(
                &self.rules,
                self.stock_ids,
                &mut self.state.world_mut(&mut self.deltas),
                plan,
                events,
            ),
            Plan::MakePeace(target) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::war::peace(&self.rules, &mut world, actor, target, events);
            }
            Plan::Levy(cs, cost) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::levy::apply(&self.rules, &mut world, actor, cs, cost);
            }
            Plan::DismissUsurpation(subject, location) => {
                self.state
                    .world_mut(&mut self.deltas)
                    .dismiss_usurpation(actor, subject, location);
            }
            Plan::ReturnLevy(subject) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::levy::return_units(&self.rules, &mut world, actor, subject);
            }
            Plan::SendEnvoy(cs) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::send_envoy(&self.rules, &mut world, actor, cs);
            }
        }
    }
}
