//! Common checks before domain-specific validation.
use super::{Command, Obligation, dispatch::Dispatch};
use crate::engine::{CommandError, Simulator};
use crate::{combat, diplomacy, progression};
use c6_core::PlayerId;
use crate::state::Phase;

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
impl Dispatch<'_> {
    pub(super) fn order(self, actor: PlayerId, command: &Command) -> Result<(), CommandError> {
        let sim = self.sim();

        if sim.state.phase() == Phase::Finished {
            if matches!(command, Command::OneMoreTurn) && sim.state.can_extend_game(actor) {
                return self.edit(|_, w, events| {
                    w.set_phase(Phase::Decisions);
                    events.push(super::GameEvent::ExtendedPlay { player: actor });
                });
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
                    return self.apply(|_, _| {});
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
                self.edit(|r, w, _| progression::great_people::apply(r, w, actor, *order))
            }
            Command::Launch(strike) => {
                combat::weapons::validate(r, ids, s, &sim.runtime, actor, *strike)?;
                self.apply(|sim, events| sim.launch_or_hold(actor, *strike, events))
            }
            Command::Air(order) => {
                let plan = combat::air::prepare(r, s, actor, *order)?;
                self.edit(|r, w, _| combat::air::apply(r, w, plan))
            }
            Command::Espionage(order) => {
                crate::espionage::validate(r, s, actor, *order)?;
                self.edit(|r, w, events| crate::espionage::apply(r, ids, w, actor, *order, events))
            }
            Command::GreatWork(order) => {
                progression::works::validate(r, s, actor, *order)?;
                self.edit(|r, w, events| progression::works::apply(r, w, *order, events))
            }
            Command::Congress(order) => {
                let op = diplomacy::congress::operations::prepare(r, s, actor, *order)?;
                self.edit(|_, w, events| {
                    diplomacy::congress::operations::apply(w, actor, op, events)
                })
            }
            Command::Vote(vote) => {
                diplomacy::congress::validate_with_rules(r, s, actor, *vote)?;
                self.edit(|_, w, _| diplomacy::congress::cast(w, actor, *vote))
            }
            Command::Deal(order) => {
                let plan = diplomacy::deals::prepare(r, ids, s, actor, order.clone())?;
                self.edit(|r, w, events| diplomacy::deals::apply(r, ids, w, plan, events))
            }
            Command::OneMoreTurn => Err("no victory to continue".into()),
            Command::ConsiderGovernors | Command::ConsiderEnvoys => {
                if player.human_difficulty.is_none() {
                    return Err("review requires a human seat".into());
                }
                self.edit(|_, w, _| {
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
                self.apply(|_, _| {})
            }
        }
    }
}
