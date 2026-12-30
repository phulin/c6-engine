//! Common checks before domain-specific validation.
use super::{Command, Obligation, dispatch::Dispatch};
use crate::engine::{CommandError, Simulator};
use crate::state::Phase;
use crate::{combat, diplomacy, progression};
use c6_core::PlayerId;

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
        use crate::state::reports::GovernmentEvent;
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
                    matches!(signal.completion, crate::state::reports::ResearchCompletion::Civic { player, civic }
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
}
impl<'a> Dispatch<'a> {
    pub(super) fn order(
        mut self,
        actor: PlayerId,
        command: &'a Command,
        cursor: Option<c6_core::StockRng>,
    ) -> Result<(), CommandError> {
        if let Self::Run(sim, _, issued) = &mut self {
            *issued = Some(super::dispatch::Issued {
                actor,
                command,
                cursor,
                pending_research: sim.awaiting_barbarian_research(actor),
            });
        }
        let sim = self.sim();

        if sim.state.phase() == Phase::Finished {
            if matches!(command, Command::OneMoreTurn) && sim.state.can_extend_game(actor) {
                if let Some((sim, events, _)) = self.commit() {
                    sim.world_mut().set_phase(Phase::Decisions);
                    events.push(super::GameEvent::ExtendedPlay { player: actor });
                    if sim.state.congress().agenda.is_empty() {
                        sim.settle_order(false, events);
                    } else {
                        sim.continue_session(events);
                    }
                }
                return Ok(());
            }
            return Err(CommandError::GameFinished);
        }
        if sim.state.active_player() != actor && !sim.may_interrupt(actor, command) {
            return Err(CommandError::NotActivePlayer);
        }
        let player = sim
            .state
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        if !player.alive {
            return Err(CommandError::PlayerEliminated);
        }

        let congress = sim.state.congress();
        if !congress.agenda.is_empty()
            && !matches!(command, Command::Vote(_) | Command::Congress(_))
        {
            if congress.submitted(actor) {
                if matches!(command, Command::EndTurn | Command::ForceEndTurn) {
                    if let Some((sim, events, _)) = self.commit() {
                        sim.continue_session(events);
                    }
                    return Ok(());
                }
                return Err("Congress is in session".into());
            }
            let required = congress
                .pending(actor)
                .next()
                .map_or(Obligation::SubmitCongress, Obligation::Vote);
            return Err(CommandError::PendingObligation(required));
        }
        if let Some(capture) = sim.state.pending_capture()
            && !(matches!(command, Command::ForceEndTurn)
                && sim.state.cities().get(capture.city).is_some_and(|c| {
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

        let (r, s, ids) = (sim.rules(), &sim.state, sim.stock_ids);
        match command {
            Command::Movement(order) => self.movement(actor, order),
            Command::Unit(order) => self.unit(actor, order),
            Command::City(order) => self.city(actor, order),
            Command::Progression(order) => self.progression(actor, order),
            Command::Religion(order) => self.religion(actor, order),
            Command::Culture(order) => self.culture(actor, order),
            Command::Diplomacy(order) => self.diplomacy(actor, order),
            Command::Raid(order) => self.raid(actor, order),
            Command::Combat(order) => self.combat(actor, order),
            Command::GreatPerson(order) => {
                progression::great_people::validate(r, s, actor, *order)?;
                self.edit(|w, _| progression::great_people::apply(w, actor, *order))
            }
            Command::Launch(strike) => {
                combat::weapons::validate(
                    crate::World::from_parts(r, s, &sim.runtime),
                    ids,
                    actor,
                    *strike,
                )?;
                self.apply(|sim, events| sim.launch_or_hold(actor, *strike, events))
            }
            Command::Air(order) => {
                let plan = combat::air::prepare(r, s, actor, *order)?;
                self.edit(|w, _| combat::air::apply(w, plan))
            }
            Command::Espionage(order) => {
                crate::espionage::validate(r, s, actor, *order)?;
                self.edit(|w, events| crate::espionage::apply(ids, w, actor, *order, events))
            }
            Command::GreatWork(order) => {
                progression::works::validate(r, s, actor, *order)?;
                self.edit(|w, events| progression::works::apply(w, *order, events))
            }
            Command::Congress(order) => {
                let op = diplomacy::congress::operations::prepare(r, s, actor, *order)?;
                self.edit(|w, events| diplomacy::congress::operations::apply(w, actor, op, events))
            }
            Command::Vote(vote) => {
                diplomacy::congress::validate_with_rules(r, s, actor, *vote)?;
                if let Some((sim, events, _)) = self.commit() {
                    diplomacy::congress::cast(&mut sim.world_mut(), actor, *vote);
                    sim.finish_action(events);
                    if sim.state.phase() != Phase::Finished {
                        sim.continue_session(events);
                    }
                }
                Ok(())
            }
            Command::Deal(order) => {
                let plan = diplomacy::deals::prepare(r, ids, s, actor, order.clone())?;
                self.edit(|w, events| diplomacy::deals::apply(ids, w, plan, events))
            }
            Command::OneMoreTurn => Err("no victory to continue".into()),
            Command::ConsiderGovernors | Command::ConsiderEnvoys => {
                if player.human_difficulty.is_none() {
                    return Err("review requires a human seat".into());
                }
                self.edit(|w, _| {
                    let mut player = w.player_mut(actor).unwrap();
                    if matches!(command, Command::ConsiderGovernors) {
                        player.consider_governors();
                    } else {
                        player.set_envoys_considered(true);
                    }
                })
            }
            Command::EndTurn | Command::ForceEndTurn => {
                if matches!(command, Command::EndTurn)
                    && let Some(ob) = sim.iter_obligations(actor).next()
                {
                    return Err(CommandError::PendingObligation(ob));
                }
                if let Some((sim, events, order)) = self.commit() {
                    if matches!(command, Command::ForceEndTurn) {
                        super::dispatch::clear_unassigned_overflow(&mut sim.world_mut(), actor);
                    }
                    if order.is_some_and(|o| o.pending_research) {
                        sim.resume_barbarians(actor, events);
                    }
                    sim.finish_activation(actor, events);
                }
                Ok(())
            }
        }
    }
}
