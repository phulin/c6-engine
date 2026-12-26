//! Public match settings and the result retained by extended play.
use crate::{GameState, Phase, PlayerKind};
use c6_core::PlayerId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VictoryOptions {
    pub domination: bool,
    pub science: bool,
    pub culture: bool,
    pub religion: bool,
    pub diplomacy: bool,
    pub score: bool,
    pub allow_extended_play: bool,
}

impl Default for VictoryOptions {
    fn default() -> Self {
        Self {
            domination: true,
            science: true,
            culture: true,
            religion: true,
            diplomacy: true,
            score: true,
            allow_extended_play: true,
        }
    }
}

impl GameState {
    pub fn ever_had_city(&self, actor: PlayerId) -> bool {
        self.had_cities.contains(actor.index())
    }
    pub fn ever_had_unit(&self, actor: PlayerId) -> bool {
        self.had_units.contains(actor.index())
    }
    pub fn victory_options(&self) -> VictoryOptions {
        self.victory_options
    }
    /// The first activation after the last playable round reaches the limit.
    pub fn reached_turn_limit(&self) -> bool {
        self.turn_limit() != 0 && self.turn() > self.turn_limit()
    }
    pub fn can_extend_game(&self, actor: PlayerId) -> bool {
        self.victory_options.allow_extended_play
            && self.phase() == Phase::Finished
            && self.victory().is_some()
            && self
                .players()
                .get(actor)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    }
}
