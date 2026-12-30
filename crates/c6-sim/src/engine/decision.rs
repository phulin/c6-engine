//! A local choice advances a private copy of the gameplay RNG until its order commits.
use super::{Command, CommandError, Simulator};
use crate::state::{GameState, PlayerKind};
use c6_core::{PlayerId, StockRng};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    command: Command,
    advance: Option<Advance>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Advance {
    actor: PlayerId,
    turn: u32,
    start: StockRng,
    end: StockRng,
}

impl From<Command> for Decision {
    fn from(command: Command) -> Self {
        Self {
            command,
            advance: None,
        }
    }
}

pub struct DecisionDraws<'a> {
    cursor: StockRng,
    log: Option<&'a mut Vec<(u16, u16)>>,
}

impl DecisionDraws<'_> {
    pub fn below(&mut self, bound: u32) -> u32 {
        let result = self.cursor.below(bound);
        if let Some(log) = &mut self.log {
            log.push((bound as u16, result as u16));
        }
        result
    }

    pub fn draw_index(&mut self, len: usize) -> usize {
        assert!(len > 0);
        self.below(len as u32) as usize
    }
}

impl Decision {
    pub fn command(&self) -> &Command {
        &self.command
    }

    pub fn has_draws(&self) -> bool {
        self.advance.is_some()
    }

    pub fn preview(
        state: &GameState,
        actor: PlayerId,
        log: Option<&mut Vec<(u16, u16)>>,
        choose: impl FnOnce(&mut DecisionDraws) -> Command,
    ) -> Self {
        let start = state.rng().gameplay;
        let mut rng = DecisionDraws { cursor: start, log };
        let command = choose(&mut rng);
        let advance = (rng.cursor != start).then_some(Advance {
            actor,
            turn: state.turn(),
            start,
            end: rng.cursor,
        });
        Self { command, advance }
    }

    fn cursor(&self, state: &GameState, actor: PlayerId) -> Result<Option<StockRng>, CommandError> {
        let Some(a) = &self.advance else {
            return Ok(None);
        };
        if a.actor != actor
            || state.active_player() != actor
            || a.turn != state.turn()
            || a.start != state.rng().gameplay
            || state
                .players()
                .get(actor)
                .is_none_or(|p| p.kind == PlayerKind::Major)
        {
            return Err(CommandError::Rule("invalid or stale decision draws".into()));
        }
        Ok(Some(a.end))
    }
}

impl Simulator {
    pub fn validate_decision(
        &self,
        actor: PlayerId,
        decision: &Decision,
    ) -> Result<(), CommandError> {
        decision.cursor(&self.state, actor)?;
        self.validate(actor, decision.command())
    }

    /// Install the computed cursor only once command validation succeeds.
    pub fn execute_decision(
        &mut self,
        actor: PlayerId,
        decision: Decision,
    ) -> Result<(), CommandError> {
        let cursor = decision.cursor(&self.state, actor)?;
        self.execute_with_draws(actor, decision.command, cursor)
    }

    /// Trace one decision for deterministic replay. Ordinary play never collects these.
    pub fn trace_decision(
        &mut self,
        actor: PlayerId,
        decision: impl Into<Decision>,
    ) -> Result<Vec<crate::Observation>, CommandError> {
        self.runtime.trace = Some(Vec::new());
        let result = self.execute_decision(actor, decision.into());
        let trace = self.runtime.trace.take().unwrap();
        result.map(|_| trace)
    }
}
