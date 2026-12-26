//! Simulation host and public engine interface.

mod commands;
mod dispatch;
#[cfg(test)]
mod tests;
mod turn;

pub use commands::{Command, CommandError, CommandReport, GameEvent, Obligation};

use crate::progression;
use crate::runtime::SimRuntime;
use crate::world::{MatchConfig, generate_game};
use c6_core::PlayerId;
use c6_rules::{CompiledRules, StockIds, stock_rules};
use c6_state::{DeltaLog, GameState, PlayerKind};
use std::sync::Arc;

/// High-throughput simulation host owning immutable `CompiledRules`, pure serializable
/// `GameState`, and non-serializable derived `SimRuntime`.
pub struct Simulator {
    rules: Arc<CompiledRules>,
    stock_ids: StockIds,
    state: GameState,
    runtime: SimRuntime,
    deltas: DeltaLog,
    verify_runtime: bool,
}

impl Simulator {
    pub fn new_stock(cfg: MatchConfig) -> Self {
        let (rules, stock_ids) = stock_rules();
        let state = generate_game(rules, stock_ids, cfg);
        let mut sim = Self::from_parts(Arc::clone(rules), stock_ids, state);
        sim.initialize_match();
        sim
    }

    pub fn from_parts(rules: Arc<CompiledRules>, stock_ids: StockIds, state: GameState) -> Self {
        let runtime = SimRuntime::rebuild(&state);
        Self {
            rules,
            stock_ids,
            state,
            runtime,
            deltas: DeltaLog::new(),
            verify_runtime: false,
        }
    }

    pub fn from_snapshot(mut state: GameState) -> Self {
        let (rules, stock_ids) = stock_rules();
        state.world_mut(&mut DeltaLog::new()).extend_catalog(rules);
        Self::from_parts(Arc::clone(rules), stock_ids, state)
    }

    pub fn with_runtime_verification(mut self, enabled: bool) -> Self {
        self.verify_runtime = enabled;
        self
    }

    #[inline]
    pub fn rules(&self) -> &CompiledRules {
        &self.rules
    }

    #[inline]
    pub fn stock_ids(&self) -> StockIds {
        self.stock_ids
    }

    #[inline]
    pub fn state(&self) -> &GameState {
        &self.state
    }

    #[inline]
    pub fn runtime(&self) -> &SimRuntime {
        &self.runtime
    }

    #[inline]
    pub fn runtime_mut(&mut self) -> &mut SimRuntime {
        &mut self.runtime
    }

    /// Snapshot the pure authoritative `GameState` (zero runtime state leaked).
    pub fn snapshot(&self) -> GameState {
        self.state.clone()
    }

    /// Capture decisions take precedence over all other obligations.
    pub fn obligations(&self, actor: PlayerId) -> Vec<Obligation> {
        let Some(p) = self.state.players().get(actor) else {
            return Vec::new();
        };
        if let Some(capture) = self.state.pending_capture()
            && self.state.active_player() == actor
        {
            return vec![Obligation::ResolveCapture(capture.city)];
        }
        if !p.alive || p.kind != PlayerKind::Major {
            return Vec::new();
        }
        let mut out = Vec::new();
        if p.dedication_choices > 0 {
            out.push(Obligation::ChooseDedication);
        }
        if !p.cities.is_empty() {
            if p.current_tech.is_none()
                && self.rules.techs.iter().any(|t| {
                    progression::can_research_tech(&self.rules, &self.state, actor, t.kind)
                })
            {
                out.push(Obligation::ChooseTech);
            }
            if p.current_civic.is_none()
                && self.rules.civics.iter().any(|c| {
                    progression::can_research_civic(&self.rules, &self.state, actor, c.kind)
                })
            {
                out.push(Obligation::ChooseCivic);
            }
            for &cid in &p.cities {
                if self
                    .state
                    .cities()
                    .get(cid)
                    .is_some_and(|c| c.queue.is_empty())
                {
                    out.push(Obligation::ChooseProduction(cid));
                }
            }
        }
        out
    }
}
