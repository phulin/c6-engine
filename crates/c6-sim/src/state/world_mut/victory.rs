use super::*;
impl WorldMut<'_> {
    pub fn set_victory_options(&mut self, options: crate::state::VictoryOptions) {
        self.state.victory_options = options;
    }

    pub fn set_victory(&mut self, victory: Victory) {
        self.state.victory_order.first = None;
        self.state.victory = Some(victory);
        self.state.phase = Phase::Finished;
    }

    /// Remove the defeated seat before publishing the player destruction
    /// signal. The full rebuild covers changes to suzerainty and visibility.
    pub fn mark_defeated(&mut self, id: PlayerId) {
        self.operation(|this| {
            if !this.state.players().get(id).is_some_and(|p| p.alive) {
                return;
            }
            this.set_alive(id, false);
            if this.runtime.is_live() {
                crate::visibility::refresh_all(this);
            }
            this.close_diplomatic_sessions(id);
            let mut teams = this
                .state
                .players
                .iter()
                .filter(|(_, p)| p.alive && p.kind == crate::state::PlayerKind::Major)
                .map(|(_, p)| p.team);
            let survivor = teams.next();
            if teams.all(|team| Some(team) == survivor) {
                this.state.victory_order.sole_survivor = survivor;
            }
            this.runtime.changes.eliminated = true;
        })
    }

    pub fn revive(&mut self, id: PlayerId) {
        self.operation(|this| {
            if !this.state.players().get(id).is_some_and(|p| !p.alive) {
                return;
            }
            this.register_return(id);
            // Player::Processor::SetPlayerRevived completes this seat's turn.
            this.state.revived_this_turn.insert(id.index());

            this.set_alive(id, true);
            if this.runtime.is_live() {
                crate::visibility::refresh_all(this);
            }
        })
    }

    fn register_return(&mut self, id: PlayerId) {
        let Some(team) = self.state.team_of(id) else {
            return;
        };
        if self.state.victory.is_some() || self.state.team_representative(id).is_some() {
            return;
        }
        if self.state.victory_order.sole_survivor == Some(team) {
            self.state.victory_order.sole_survivor = None;
        }
        let returned = &mut self.state.victory_order.returned;
        returned.retain(|&t| t != team);
        returned.push(team);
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
    }
}
