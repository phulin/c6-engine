//! Replayable controller decisions. A preview changes neither the stream nor the game.
use super::{Command, CommandError, Simulator};
use crate::state::{GameState, PlayerKind};
use c6_core::{PlayerId, StockRng};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    command: Command,
    receipt: Option<Box<Receipt>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Receipt {
    actor: PlayerId,
    turn: u32,
    position: u32,
    draws: Vec<(u16, u16)>,
}

impl From<Command> for Decision {
    fn from(command: Command) -> Self {
        Self {
            command,
            receipt: None,
        }
    }
}

/// Only a scoped decision can record a draw. There is no state setter,
/// skip operation, or independently executable random action.
pub struct DecisionDraws {
    cursor: StockRng,
    draws: Vec<(u16, u16)>,
}

impl DecisionDraws {
    pub fn below(&mut self, bound: u32) -> u32 {
        let result = self.cursor.below(bound);
        self.draws.push((bound as u16, result as u16));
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

    /// Synchronized (range, result) pairs, in issue order.
    pub fn draws(&self) -> &[(u16, u16)] {
        self.receipt.as_ref().map_or(&[], |r| &r.draws)
    }

    pub fn preview(
        state: &GameState,
        actor: PlayerId,
        choose: impl FnOnce(&mut DecisionDraws) -> Command,
    ) -> Self {
        let mut draws = DecisionDraws {
            cursor: state.rng().gameplay,
            draws: Vec::new(),
        };
        let command = choose(&mut draws);
        let receipt = (!draws.draws.is_empty()).then(|| {
            Box::new(Receipt {
                actor,
                turn: state.turn(),
                position: state.rng().gameplay.call_count(),
                draws: draws.draws,
            })
        });
        Self { command, receipt }
    }

    fn replay(&self, state: &GameState, actor: PlayerId) -> Result<Option<StockRng>, CommandError> {
        let Some(r) = &self.receipt else {
            return Ok(None);
        };
        let mut rng = state.rng().gameplay;
        if r.actor != actor
            || state.active_player() != actor
            || r.turn != state.turn()
            || r.position != rng.call_count()
            || r.draws.is_empty()
            || state
                .players()
                .get(actor)
                .is_none_or(|p| p.kind == PlayerKind::Major)
            || r.draws
                .iter()
                .any(|&(bound, result)| rng.below(bound.into()) != u32::from(result))
        {
            return Err(CommandError::Rule("invalid or stale decision draws".into()));
        }
        Ok(Some(rng))
    }
}

impl Simulator {
    pub fn validate_decision(
        &self,
        actor: PlayerId,
        decision: &Decision,
    ) -> Result<(), CommandError> {
        decision.replay(&self.state, actor)?;
        self.validate(actor, decision.command())
    }

    /// Validate the receipt and the ordinary command before committing either.
    pub fn execute_decision(
        &mut self,
        actor: PlayerId,
        decision: Decision,
    ) -> Result<Vec<crate::Notice>, CommandError> {
        let cursor = decision.replay(&self.state, actor)?;
        self.execute_with_draws(actor, decision.command, cursor)
    }

    /// Trace one decision for deterministic replay. Ordinary play never collects these.
    pub fn trace_decision(
        &mut self,
        actor: PlayerId,
        decision: impl Into<Decision>,
    ) -> Result<Vec<crate::Observation>, CommandError> {
        self.runtime.output.trace = Some(Vec::new());
        let result = self.execute_decision(actor, decision.into());
        let trace = self.runtime.output.trace.take().unwrap();
        result.map(|_| trace)
    }
}
