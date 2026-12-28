//! Synchronized first impressions are rolled during player initialization,
//! before the opening agendas. Meeting another player never rerolls them.
use super::*;
use crate::PlayerKind;

const SLOTS: usize = 64;

impl WorldMut<'_> {
    /// Both hidden participants are configured even when camps are disabled
    /// or no Free City has yet been created.
    pub fn initialize_first_impressions(&mut self, majors_and_minors: usize) {
        assert!(self.state.diplomacy.first_impressions.is_empty());
        let participants = majors_and_minors + 2;
        assert!(participants <= SLOTS);
        let mut rolls = Vec::with_capacity(participants * SLOTS);
        let rng = self.gameplay_rng();
        for _ in 0..participants {
            // Diplomacy::Initialize initializes the blackboard directly, then
            // Reset replaces that same player's entire row, including self.
            for _ in 0..SLOTS {
                rng.below(100);
            }
            rolls.extend((0..SLOTS).map(|_| rng.below(100) as u8));
        }
        self.state.diplomacy.first_impressions = rolls;
        self.deltas.push(Delta::FirstImpressionsInitialized);
    }
}

impl GameState {
    /// Raw percentile roll owned by the observer, before difficulty offsets.
    pub fn first_impression(&self, observer: PlayerId, other: PlayerId) -> Option<u8> {
        let rolls = &self.diplomacy.first_impressions;
        let rows = rolls.len() / SLOTS;
        // The resolver takes the last unused slot for barbarians, then
        // Free Cities. Only the rows omit unoccupied configuration slots.
        let slot = |id: PlayerId, count: usize| match self.players.get(id)?.kind {
            PlayerKind::Barbarian => count.checked_sub(1),
            PlayerKind::FreeCities => count.checked_sub(2),
            PlayerKind::Major | PlayerKind::CityState => {
                (id.index() < rows.checked_sub(2)?).then_some(id.index())
            }
        };
        rolls
            .get(slot(observer, rows)? * SLOTS + slot(other, SLOTS)?)
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Board, Player};
    use c6_core::GovernmentKind;
    use c6_rules::Terrain;

    #[test]
    fn first_impressions_retain_reset_rows_in_configuration_order() {
        // Seed 1, after the two 48-row shuffles and both research trees.
        let mut state = GameState::new(
            3466080766,
            1,
            500,
            Board::new(4, 4, false, Terrain::Grassland),
            0,
        );
        let mut log = DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.initialize_first_impressions(4);
        assert_eq!(w.state().rng().gameplay.call_count(), 768);
        assert_eq!(w.state().rng().gameplay.seed(), 4258001662);
        assert!(matches!(
            w.pending_changes().entries(),
            [
                Delta::GameplayRngAccessed,
                Delta::FirstImpressionsInitialized
            ]
        ));
        use PlayerKind::*;
        let ids = [Major, Major, CityState, CityState, Barbarian, FreeCities].map(|kind| {
            w.add_player(Player::new(
                PlayerId::NONE,
                String::new(),
                kind,
                16,
                0,
                0,
                0,
                0,
                GovernmentKind::NONE,
            ))
        });
        // Simulator appends the Free Cities player after barbarians.
        let expected = [
            [59, 21, 67, 91, 50, 36],
            [44, 24, 93, 36, 5, 60],
            [71, 28, 4, 69, 67, 49],
            [41, 46, 17, 47, 55, 32],
            [6, 85, 23, 77, 99, 7],
            [53, 93, 51, 30, 92, 42],
        ];
        for (observer, row) in ids.into_iter().zip(expected) {
            assert_eq!(
                ids.map(|other| state.first_impression(observer, other).unwrap()),
                row
            );
        }
    }
}
