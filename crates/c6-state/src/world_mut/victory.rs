use super::*;
impl WorldMut<'_> {
    pub fn set_victory_options(&mut self, options: crate::VictoryOptions) {
        self.state.victory_options = options;
        self.deltas.push(Delta::PhaseChanged);
    }

    pub fn set_victory(&mut self, victory: Victory) {
        self.state.victory_order.first = None;
        self.state.victory = Some(victory);
        self.state.phase = Phase::Finished;
        self.deltas.push(Delta::PhaseChanged);
    }

    pub(super) fn register_return(&mut self, id: PlayerId) {
        let Some(team) = self.state.team_of(id) else {
            return;
        };
        if self.state.victory.is_some() || self.state.team_representative(id).is_some() {
            return;
        }
        let returned = &mut self.state.victory_order.returned;
        returned.retain(|&t| t != team);
        returned.push(team);
        self.deltas.push(Delta::PhaseChanged);
    }

    /// The first satisfied requirement removes the competing listeners.
    /// Keep its result until the current action and any capture choice settle.
    pub fn claim_victory(&mut self, result: Victory) {
        if self.state.phase == Phase::Finished
            || self.state.victory.is_some()
            || self.state.victory_order.first.is_some()
        {
            return;
        }
        self.state.victory_order.first = Some(result);
        self.deltas.push(Delta::PhaseChanged);
    }
}
