use super::{Delta, PlayerId, WorldMut};

impl WorldMut<'_> {
    pub fn record_government_moment(
        &mut self,
        player: PlayerId,
        tier: u8,
        world_first: bool,
        era_score: u32,
    ) {
        debug_assert_eq!(
            self.state.history.last(),
            Some(&(player, crate::MomentKey::GovernmentTier(tier)))
        );
        let government = self.state.players.get(player).unwrap().government;
        self.state.government_moments.push((
            player,
            crate::game::GovernmentMoment {
                government,
                tier,
                turn: self.state.turn,
                world_era: self.state.world_era,
                world_first,
                era_score,
            },
        ));
        self.deltas.push(Delta::AgeChanged { player });
    }

    /// Attach the payload to the first just accepted by remember_moment.
    pub fn record_unit_moment(
        &mut self,
        player: PlayerId,
        key: crate::MomentKey,
        unit: c6_core::UnitKind,
        world_first: bool,
        era_score: u32,
    ) {
        debug_assert_eq!(self.state.history.last(), Some(&(player, key)));
        let player_era = match key {
            crate::MomentKey::FirstShip | crate::MomentKey::FirstAircraft => {
                Some(self.state.players.get(player).unwrap().era)
            }
            _ => None,
        };
        self.state.unit_moments.push((
            player,
            crate::game::UnitMoment {
                key,
                unit,
                turn: self.state.turn,
                world_era: self.state.world_era,
                player_era,
                world_first,
                era_score,
            },
        ));
        self.deltas.push(Delta::AgeChanged { player });
    }
}
