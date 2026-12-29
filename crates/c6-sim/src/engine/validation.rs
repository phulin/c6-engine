//! Common checks before domain-specific validation.
use super::{Command, Obligation, commands::Plan};
use crate::engine::{CommandError, Simulator};
use crate::{combat, diplomacy, progression};
use c6_core::PlayerId;
use c6_state::Phase;

#[cfg(feature = "native-replay")]
#[derive(PartialEq)]
pub(super) enum ProgressionResponse {
    Technology(PlayerId),
    Civic(PlayerId, c6_core::CivicKind),
    Policies(PlayerId),
}

impl Simulator {
    // An inspiration during another seat's move can complete a civic.
    // XP2 reviews the government immediately, then fills its new slots
    // (Standard 102333). Only the preceding order can open a response.
    #[cfg(feature = "native-replay")]
    pub(super) fn record_progression_responses(&mut self, events: &[super::GameEvent]) {
        use super::GameEvent;
        use c6_state::delta::GovernmentEvent;
        self.progression_responses.clear();
        for event in events {
            match *event {
                GameEvent::TechCompleted { player, .. } => self
                    .progression_responses
                    .push(ProgressionResponse::Technology(player)),
                GameEvent::CivicCompleted { player, civic } => self
                    .progression_responses
                    .push(ProgressionResponse::Civic(player, civic)),
                GameEvent::Government {
                    player,
                    event: GovernmentEvent::GovernmentChanged(_),
                } => self
                    .progression_responses
                    .push(ProgressionResponse::Policies(player)),
                _ => {}
            }
        }
    }

    fn may_interrupt(&self, actor: PlayerId, command: &Command) -> bool {
        #[cfg(feature = "native-replay")]
        if self.external_ai
            && let Command::Progression(order) = command
            && let Some(p) = self.state.players().get(actor)
            && p.human_difficulty.is_none()
        {
            use super::ProgressionOrder;
            return match order {
                // A defensive kill can finish Bronze Working by eureka.
                // XP2 chooses the next technology during combat (Standard 46, 115315).
                ProgressionOrder::ChooseTech { .. } => {
                    p.current_tech.is_none()
                        && self
                            .progression_responses
                            .contains(&ProgressionResponse::Technology(actor))
                }
                ProgressionOrder::QueueCivic {
                    mode: super::ResearchMode::CivicCompletion { report },
                    ..
                } => p.research_reports.get(*report).is_some_and(|signal| {
                    matches!(signal.completion, c6_state::delta::ResearchCompletion::Civic { player, civic }
                        if player == actor && self.progression_responses.contains(&ProgressionResponse::Civic(actor, civic)))
                }),
                ProgressionOrder::SetGovernment { .. } => {
                    progression::government::needs_review(&self.state, p)
                        && self
                            .progression_responses
                            .iter().any(|response| matches!(response, ProgressionResponse::Civic(id, _) if *id == actor))
                }
                ProgressionOrder::SetPolicies { .. } | ProgressionOrder::EditPolicySlots { .. } => {
                    p.policy_unlocked_this_turn
                        && self
                            .progression_responses
                            .contains(&ProgressionResponse::Policies(actor))
                }
                _ => false,
            };
        }
        diplomacy::sessions::reply(&self.state, actor, command)
    }

    pub(super) fn prepare(&self, actor: PlayerId, command: &Command) -> Result<Plan, CommandError> {
        if self.state.phase() == Phase::Finished {
            if matches!(command, Command::OneMoreTurn) && self.state.can_extend_game(actor) {
                return Ok(Plan::OneMoreTurn);
            }
            return Err(CommandError::GameFinished);
        }
        if self.state.active_player() != actor && !self.may_interrupt(actor, command) {
            return Err(CommandError::NotActivePlayer);
        }
        let player = self
            .state
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        if !player.alive {
            return Err(CommandError::PlayerEliminated);
        }

        let congress = self.state.congress();
        if !congress.agenda.is_empty()
            && !matches!(command, Command::Vote(_) | Command::Congress(_))
        {
            if congress.submitted(actor) {
                if matches!(command, Command::EndTurn | Command::ForceEndTurn) {
                    return Ok(Plan::EndCongress);
                }
                return Err(CommandError::Rule("Congress is in session".into()));
            }
            let required = congress
                .pending(actor)
                .next()
                .map_or(Obligation::SubmitCongress, Obligation::Vote);
            return Err(CommandError::PendingObligation(required));
        }
        if let Some(capture) = self.state.pending_capture()
            && !(matches!(command, Command::ForceEndTurn)
                && self.state.cities().get(capture.city).is_some_and(|c| {
                    c.owner == actor
                        && (c.identity.rebelled_from.is_some() || c.identity.gifted_from.is_some())
                }))
            && !matches!(
                command,
                Command::City(super::CityOrder::ResolveCapture { .. })
            )
        {
            return Err(CommandError::PendingObligation(Obligation::ResolveCapture(
                capture.city,
            )));
        }
        match command {
            Command::Movement(order) => self.prepare_movement(actor, order).map(Plan::Movement),
            Command::Combat(order) => self.prepare_combat(actor, order).map(Plan::Combat),
            Command::Unit(order) => self.prepare_unit(actor, order).map(Plan::Unit),
            Command::City(order) => self.prepare_city(actor, order, player).map(Plan::City),
            Command::Progression(order) => self
                .prepare_progression(actor, order, player)
                .map(Plan::Progression),
            Command::Religion(order) => self.prepare_religion(actor, order).map(Plan::Religion),
            Command::Culture(order) => self.prepare_culture(actor, order).map(Plan::Culture),
            Command::Diplomacy(order) => self.prepare_diplomacy(actor, order).map(Plan::Diplomacy),
            Command::Raid(order) => self.prepare_raid(actor, order).map(Plan::Raid),
            Command::GreatPerson(order) => {
                progression::great_people::validate(&self.rules, &self.state, actor, *order)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::GreatPerson(*order))
            }
            Command::Launch(strike) => {
                combat::weapons::validate(
                    &self.rules,
                    self.stock_ids,
                    &self.state,
                    &self.runtime,
                    actor,
                    *strike,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Launch(*strike))
            }
            Command::Air(order) => combat::air::prepare(&self.rules, &self.state, actor, *order)
                .map(Plan::Air)
                .map_err(|m| CommandError::Rule(m.into())),
            Command::Espionage(order) => {
                crate::espionage::validate(&self.rules, &self.state, actor, *order)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Espionage(*order))
            }
            Command::GreatWork(order) => {
                progression::works::validate(&self.rules, &self.state, actor, *order)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::GreatWork(*order))
            }
            Command::Congress(order) => {
                diplomacy::congress::operations::prepare(&self.rules, &self.state, actor, *order)
                    .map(Plan::Congress)
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            Command::Vote(vote) => {
                diplomacy::congress::validate_with_rules(&self.rules, &self.state, actor, *vote)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Vote(*vote))
            }
            Command::Deal(order) => diplomacy::deals::prepare(
                &self.rules,
                self.stock_ids,
                &self.state,
                actor,
                order.clone(),
            )
            .map(Plan::Deal)
            .map_err(|m| CommandError::Rule(m.into())),
            Command::OneMoreTurn => Err(CommandError::Rule("no victory to continue".into())),
            Command::ConsiderGovernors if player.human_difficulty.is_some() => {
                Ok(Plan::ConsiderGovernors)
            }
            Command::ConsiderEnvoys if player.human_difficulty.is_some() => {
                Ok(Plan::ConsiderEnvoys)
            }
            Command::ConsiderGovernors | Command::ConsiderEnvoys => {
                Err(CommandError::Rule("review requires a human seat".into()))
            }
            Command::ForceEndTurn => Ok(Plan::EndTurn { forced: true }),
            Command::EndTurn => {
                if let Some(ob) = self.iter_obligations(actor).next() {
                    return Err(CommandError::PendingObligation(ob));
                }
                Ok(Plan::EndTurn { forced: false })
            }
        }
    }
}
