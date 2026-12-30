//! Common checks before domain-specific validation.
use super::{Command, Obligation, dispatch::Dispatch};
use crate::engine::{CommandError, Simulator};
use crate::state::Phase;
use crate::{combat, diplomacy, progression};
use c6_core::PlayerId;
use progression::works;

impl Simulator {
    // Only the preceding order can open an off-turn research or policy choice.
    fn can_respond(&self, actor: PlayerId, command: &Command) -> bool {
        if self.state.external_controller(actor)
            && let Command::Progression(order) = command
            && let Some(p) = self.state.players().get(actor)
            && p.human_difficulty.is_none()
        {
            use super::ProgressionOrder;

            use crate::state::PendingChoice::*;
            let choices = self.state.pending_choices();
            return match order {
                // A defensive kill can finish Bronze Working by eureka.
                // XP2 chooses the next technology during combat (Standard 46, 115315).
                ProgressionOrder::ChooseTech { .. } => {
                    p.current_tech.is_none()
                        && choices.contains(&Technology(actor))
                }
                ProgressionOrder::QueueCivic {
                    mode: super::ResearchMode::CivicCompletion { report },
                    ..
                } => p.research_reports.get(*report).is_some_and(|signal| {
                    matches!(signal.completion, crate::state::reports::ResearchCompletion::Civic { player, civic }
                        if player == actor && choices.contains(&Civic(actor,civic)))
                }),
                ProgressionOrder::SetGovernment { .. } => {
                    progression::government::needs_review(&self.state, p)
                        && choices.iter().any(|c|matches!(c,Civic(id,_) if *id==actor))
                }
                ProgressionOrder::SetPolicies { .. } | ProgressionOrder::EditPolicySlots { .. } => {
                    p.policy_unlocked_this_turn
                        && choices.contains(&Policies(actor))
                }
                _ => false,
            };
        }
        diplomacy::sessions::reply(&self.state, actor, command)
    }
}
impl Dispatch<'_> {
    pub(super) fn order(self) -> Result<(), CommandError> {
        let (actor, command) = (self.actor, self.command);
        let sim = self.sim();

        if sim.state.phase() == Phase::Finished {
            if matches!(command, Command::OneMoreTurn) && sim.state.can_extend_game(actor) {
                if let Some(sim) = self.commit() {
                    sim.world_mut().set_phase(Phase::Decisions);

                    if sim.state.congress().agenda.is_empty() {
                        sim.settle_order(false);
                    } else {
                        sim.continue_session();
                    }
                }
                return Ok(());
            }
            return Err(CommandError::GameFinished);
        }
        if sim.state.active_player() != actor && !sim.can_respond(actor, command) {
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

        if matches!(sim.state.phase(), Phase::PolicyReview { .. })
            && actor == sim.state.active_player()
        {
            use super::ProgressionOrder::*;
            if !matches!(
                command,
                Command::FinishPolicyReview
                    | Command::Progression(
                        SetGovernment { .. }
                            | SetPolicies { .. }
                            | EditPolicySlots { .. }
                            | SetPolicySlots { .. }
                            | ConsiderGovernment
                    )
            ) {
                return Err("finish policy review before giving orders".into());
            }
        }
        // Activation grants precede unit refresh and camp recruitment. Until
        // research is resolved there is no valid board for unit orders.
        if sim.state.phase() == Phase::BarbarianResearch
            && sim.state.active_player() == actor
            && !matches!(
                command,
                Command::EndTurn
                    | Command::ForceEndTurn
                    | Command::Progression(
                        super::ProgressionOrder::ChooseTech { .. }
                            | super::ProgressionOrder::QueueTech { .. }
                    )
            )
        {
            return Err(CommandError::PendingObligation(Obligation::ChooseTech));
        }
        if matches!(
            sim.state.phase(),
            Phase::Automation { .. } | Phase::OrdersComplete
        ) && actor == sim.state.active_player()
            && !matches!(command, Command::EndTurn | Command::ForceEndTurn)
        {
            return Err("seat is closing".into());
        }
        let congress = sim.state.congress();
        if !congress.agenda.is_empty()
            && !matches!(command, Command::Vote(_) | Command::Congress(_))
        {
            if congress.submitted(actor) {
                if matches!(command, Command::EndTurn | Command::ForceEndTurn) {
                    if let Some(sim) = self.commit() {
                        sim.continue_session();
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

        let (r, s) = (sim.rules(), &sim.state);
        match command {
            Command::Movement(order) => self.movement(order),
            Command::Unit(order) => self.unit(order),
            Command::City(order) => self.city(order),
            Command::Progression(order) => self.progression(order),
            Command::Religion(order) => self.religion(order),
            Command::Culture(order) => self.culture(order),
            Command::Diplomacy(order) => self.diplomacy(order),
            Command::Raid(order) => self.raid(order),
            Command::Combat(order) => self.combat(order),
            Command::GreatPerson(order) => {
                let cost = order.cost(r, s, actor)?;
                self.edit(|w| order.apply(w, actor, cost))
            }
            Command::Launch(strike) => {
                combat::weapons::validate(sim.world(), actor, *strike)?;
                self.apply(|sim| sim.launch_or_hold(actor, *strike))
            }
            Command::Air(order) => {
                let placement = combat::air::prepare(r, s, actor, *order, false)?;
                self.edit(|w| combat::air::apply(w, placement))
            }
            Command::Espionage(order) => {
                crate::espionage::validate(r, s, actor, *order)?;
                self.edit(|w| crate::espionage::apply(w, actor, *order))
            }
            Command::GreatWork(works::Order::Create { creator, slot }) => {
                let work = works::creation(r, s, actor, *creator)
                    .filter(|work| work.slot == *slot)
                    .ok_or("no compatible creation here")?;
                self.edit(|w| works::create(w, work))
            }
            Command::GreatWork(works::Order::Move { from, to }) => {
                let transfer = works::prepare_move(r, s, actor, *from, *to)?;
                self.edit(|w| transfer.apply(w))
            }
            Command::Congress(order) => self.congress(*order),
            Command::Vote(vote) => {
                diplomacy::congress::validate_with_rules(r, s, actor, *vote)?;
                if let Some(sim) = self.commit() {
                    diplomacy::congress::cast(&mut sim.world_mut(), actor, *vote);
                    sim.finish_action();
                    if sim.state.phase() != Phase::Finished {
                        sim.continue_session();
                    }
                }
                Ok(())
            }
            Command::Deal(order) => {
                let plan = diplomacy::deals::prepare(r, s, actor, order.clone())?;
                self.edit(|w| diplomacy::deals::apply(w, plan))
            }
            Command::OneMoreTurn => Err("no victory to continue".into()),
            Command::ConsiderGovernors | Command::ConsiderEnvoys => {
                if player.human_difficulty.is_none() {
                    return Err("review requires a human seat".into());
                }
                self.edit(|w| {
                    let player = w.player_mut(actor).unwrap();
                    if matches!(command, Command::ConsiderGovernors) {
                        player.consider_governors();
                    } else {
                        player.envoys_considered = true;
                    }
                })
            }
            Command::FinishPolicyReview => {
                let Phase::PolicyReview { city } = s.phase() else {
                    return Err("no policy review".into());
                };
                if let Some(sim) = self.commit() {
                    super::turn::income::resume(&mut sim.world_mut(), actor, city);
                    if sim.state.phase() == Phase::Decisions {
                        sim.continue_activation(actor);
                    }
                }
                Ok(())
            }
            Command::EndTurn | Command::ForceEndTurn => {
                if matches!(command, Command::EndTurn)
                    && let Some(ob) = sim.iter_obligations(actor).next()
                {
                    return Err(CommandError::PendingObligation(ob));
                }
                if let Some(sim) = self.commit() {
                    if matches!(command, Command::ForceEndTurn) {
                        super::dispatch::clear_unassigned_overflow(&mut sim.world_mut(), actor);
                    }
                    if sim.state.phase() == Phase::BarbarianResearch {
                        sim.resume_barbarians(actor);
                    }
                    sim.finish_activation(actor);
                }
                Ok(())
            }
        }
    }
}
