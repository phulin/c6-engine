//! Public match settings and the result retained by extended play.
use crate::state::{GameState, Phase, PlayerKind};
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
    /// The first activation after the last playable round. A custom
    /// duration runs from the selected era's start. The speed calendar
    /// always ends at the same date, including in later-era games.
    pub fn end_turn(&self) -> Option<u64> {
        (self.turn_limit() != 0).then(|| {
            let start = if self.custom_turn_limit {
                self.start_turn()
            } else {
                1
            };
            u64::from(start) + u64::from(self.turn_limit())
        })
    }
    pub fn reached_turn_limit(&self) -> bool {
        self.end_turn()
            .is_some_and(|end| u64::from(self.turn()) >= end)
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

/// A team registers on its first living seat. Complete elimination removes
/// its listeners, so a revived team registers again behind surviving teams.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::state) struct VictoryOrder {
    /// HandlePlayerDefeat drops Culture and Religion for the sole
    /// remaining team. A revival only registers the restored team.
    pub(in crate::state) sole_survivor: Option<c6_core::TeamId>,
    pub(in crate::state) returned: Vec<c6_core::TeamId>,
    // An AI controller finishes its turn before the game pauses at handoff.
    pub(in crate::state) pause_at_handoff: bool,
    pub(in crate::state) first: Option<crate::state::Victory>,
}

impl GameState {
    pub fn has_multiteam_requirements(&self, player: PlayerId) -> bool {
        self.victory_order
            .sole_survivor
            .is_none_or(|team| self.team_of(player) != Some(team))
    }

    pub fn victory_priority(&self, member: PlayerId) -> usize {
        let Some(team) = self.team_of(member) else {
            return usize::MAX;
        };
        if let Some(position) = self.victory_order.returned.iter().position(|&t| t == team) {
            return self.players().slot_count() + position;
        }
        self.players()
            .iter()
            .find_map(|(id, p)| (p.team == team).then_some(id.index()))
            .unwrap_or(usize::MAX)
    }

    /// An earlier signal can be waiting for a capture decision across a save.
    pub fn pending_victory(&self) -> Option<crate::state::Victory> {
        self.victory_order.first
    }
}
