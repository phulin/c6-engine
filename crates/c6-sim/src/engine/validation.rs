//! Common checks before domain-specific validation.
use super::{Command, Obligation, dispatch::Dispatch};
use crate::engine::CommandError;
use crate::state::Phase;
use crate::{combat, diplomacy, progression};
use progression::works;

impl Dispatch<'_> {
    pub(super) fn order(self) -> Result<bool, CommandError> {
        let (actor, command) = (self.actor, self.command);
        let s = self.state();
        let nested = self.nested();
        if nested
            && matches!(
                command,
                Command::EndTurn | Command::ForceEndTurn | Command::Vote(_) | Command::OneMoreTurn
            )
        {
            return Err("cannot advance the turn from a reaction".into());
        }

        if !nested && s.phase() == Phase::Starting {
            return Err("player activation pending".into());
        }
        if s.phase() == Phase::Finished {
            if matches!(command, Command::OneMoreTurn) && s.can_extend_game(actor) {
                if let Some(sim) = self.commit() {
                    sim.world_mut().resume_after_victory();

                    if sim.state.congress().agenda.is_empty() {
                        sim.finish_command(false);
                    } else {
                        sim.continue_session();
                    }
                }
                return Ok(true);
            }
            return Err(CommandError::GameFinished);
        }
        if !nested && s.active_player() != actor && !diplomacy::sessions::reply(s, actor, command) {
            return Err(CommandError::NotActivePlayer);
        }
        let player = s
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        if !player.alive {
            if matches!(command, Command::EndTurn | Command::ForceEndTurn)
                && s.phase() == Phase::Decisions
            {
                if let Some(sim) = self.commit() {
                    sim.finish_activation(actor);
                }
                return Ok(true);
            }
            return Err(CommandError::PlayerEliminated);
        }

        let congress = s.congress();
        if !nested
            && !congress.agenda.is_empty()
            && !matches!(command, Command::Vote(_) | Command::Congress(_))
        {
            if congress.submitted(actor) {
                if matches!(command, Command::EndTurn | Command::ForceEndTurn) {
                    if let Some(sim) = self.commit() {
                        sim.continue_session();
                    }
                    return Ok(true);
                }
                return Err("Congress is in session".into());
            }
            let required = congress
                .pending(actor)
                .next()
                .map_or(Obligation::SubmitCongress, Obligation::Vote);
            return Err(CommandError::PendingObligation(required));
        }
        if !nested
            && let Some(capture) = s.pending_capture()
            && !matches!(command, Command::ForceEndTurn)
            && !matches!(
                command,
                Command::City(super::CityOrder::ResolveCapture { .. })
            )
        {
            return Err(CommandError::PendingObligation(Obligation::ResolveCapture(
                capture.city,
            )));
        }

        if !self.checking()
            && let Some((id, kind)) = command.operation(s)
        {
            let unit = s.units().get(id).ok_or("unknown unit")?;
            if unit.owner != actor || unit.hp <= 0 {
                return Err("unit cannot accept operations".into());
            }
            return self
                .world()
                .unwrap()
                .submit_operation(actor, id, kind, command);
        }
        // Like MoveTo, a travel request can occupy the front without
        // starting. CanStart still reports false to validation and the UI.
        if !self.checking()
            && let Command::Espionage(crate::espionage::Order::Dispatch { spy, .. }) = command
            && let Some(Some(agent)) = s
                .players()
                .get(actor)
                .unwrap()
                .espionage
                .spies
                .get(usize::from(*spy))
            && agent.on_map()
            && agent.escape.is_none()
            && agent.station.is_none_or(|s| s.assignment.is_none())
            && (agent.moves_spent || agent.pending_travel)
        {
            let pending = agent.moves_spent;
            self.world()
                .unwrap()
                .set_pending_spy_travel(actor, usize::from(*spy), pending);
            return Ok(false);
        }
        self.domain().map(|()| true)
    }

    pub(super) fn domain(self) -> Result<(), CommandError> {
        let (actor, command) = (self.actor, self.command);
        let s = self.state();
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
                let cost = order.cost(s, actor)?;
                if let Some(w) = &mut self.world() {
                    order.apply(w, actor, cost);
                }
                Ok(())
            }
            Command::Launch(strike) => {
                combat::weapons::validate(s, actor, *strike)?;
                if let Some(mut w) = self.world() {
                    w.launch_or_hold(actor, *strike);
                }
                Ok(())
            }
            Command::Air(order) => {
                if let Some(placement) = combat::air::prepare(s, actor, *order, false)?
                    && let Some(w) = &mut self.world()
                {
                    combat::air::apply(w, placement);
                }
                Ok(())
            }
            Command::Espionage(order) => {
                crate::espionage::validate(s, actor, *order)?;
                if let Some(w) = &mut self.world() {
                    crate::espionage::apply(w, actor, *order);
                }
                Ok(())
            }
            Command::GreatWork(works::Order::Create { creator, slot }) => {
                let work = works::creation(s, actor, *creator)
                    .filter(|work| work.slot == *slot)
                    .ok_or("no compatible creation here")?;
                if let Some(w) = &mut self.world() {
                    works::create(w, work);
                }
                Ok(())
            }
            Command::GreatWork(works::Order::Move { from, to }) => {
                let transfer = works::prepare_move(s, actor, *from, *to)?;
                if let Some(w) = &mut self.world() {
                    transfer.apply(w);
                }
                Ok(())
            }
            Command::Congress(order) => self.congress(*order),
            Command::Vote(vote) => {
                diplomacy::congress::validate(s, actor, *vote)?;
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
                let plan = diplomacy::deals::prepare(s, actor, order.clone())?;
                if let Some(w) = &mut self.world() {
                    diplomacy::deals::apply(w, plan);
                }
                Ok(())
            }
            Command::OneMoreTurn => Err("no victory to continue".into()),
            Command::ConsiderGovernors | Command::ConsiderEnvoys => {
                if s.players().get(actor).unwrap().human_difficulty.is_none() {
                    return Err("review requires a human seat".into());
                }
                if let Some(w) = &mut self.world() {
                    if matches!(command, Command::ConsiderGovernors) {
                        w.consider_governors(actor);
                    } else {
                        w.set_envoys_considered(actor, true);
                    }
                }
                Ok(())
            }
            Command::EndTurn | Command::ForceEndTurn => {
                if matches!(command, Command::EndTurn)
                    && let Some(ob) = super::iter_obligations(s, actor).next()
                {
                    return Err(CommandError::PendingObligation(ob));
                }
                if let Some(sim) = self.commit() {
                    if matches!(command, Command::ForceEndTurn) {
                        super::dispatch::clear_unassigned_overflow(&mut sim.world_mut(), actor);
                    }
                    sim.finish_activation(actor);
                }
                Ok(())
            }
        }
    }
}
