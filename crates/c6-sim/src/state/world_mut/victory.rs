use super::*;
impl WorldMut<'_> {
    pub fn set_victory_options(&mut self, options: crate::state::VictoryOptions) {
        self.state.victory_options = options;
    }

    pub fn set_victory(&mut self, victory: Victory) {
        self.state.victory_order.first = None;
        self.state.victory = Some(victory);
        let actor = self.state.active_player();
        if self.state.external_controller(actor)
            && self
                .state
                .players()
                .get(actor)
                .is_some_and(|p| p.human_difficulty.is_none())
        {
            self.state.victory_order.pause_at_handoff = true;
        } else {
            self.state.phase = Phase::Finished;
        }
    }

    pub(crate) fn select_next_player(&mut self, player: PlayerId) {
        self.set_active_player(player);
        self.state.phase = if self.state.victory_order.pause_at_handoff {
            Phase::Finished
        } else {
            Phase::Starting
        };
    }

    pub(crate) fn resume_after_victory(&mut self) {
        self.state.phase = if std::mem::take(&mut self.state.victory_order.pause_at_handoff) {
            Phase::Starting
        } else {
            Phase::Decisions
        };
    }

    /// Remove the defeated seat before publishing the player destruction
    /// signal. The full rebuild covers changes to suzerainty and visibility.
    pub fn mark_defeated(&mut self, id: PlayerId) {
        if !self.state.players().get(id).is_some_and(|p| p.alive) {
            return;
        }
        // Defeat can end a rate adjustment without changing any envoy
        // counts. Keep the fractional remainder of the detached effect.
        let rates = crate::diplomacy::influence::rate_bonuses(self.state());
        self.set_alive(id, false);
        for (minor, kind, prior) in rates {
            crate::diplomacy::influence::retract_lost(self, minor, kind, prior);
        }
        // Only invasion trees have a bound enemy. External termination
        // bypasses both Spawn Change reset nodes.
        for t in self.state.tribes.iter_mut() {
            if t.muster.is_some_and(|m| m.assault && m.target.owner == id) {
                t.muster = None;
            }
            if t.expedition
                .as_ref()
                .is_some_and(|e| e.assault && e.target.owner == id)
            {
                t.expedition = None;
            }
        }
        if self.runtime.is_live() {
            crate::visibility::refresh_all(self);
        }
        self.close_diplomatic_sessions(id);
        let mut teams = self
            .state
            .players
            .iter()
            .filter(|(_, p)| p.alive && p.kind == crate::state::PlayerKind::Major)
            .map(|(_, p)| p.team);
        let survivor = teams.next();
        if teams.all(|team| Some(team) == survivor) {
            self.state.victory_order.sole_survivor = survivor;
        }
        self.runtime.changes.eliminated = true;
    }

    pub fn revive(&mut self, id: PlayerId) {
        if !self.state.players().get(id).is_some_and(|p| !p.alive) {
            return;
        }
        self.register_return(id);
        // Player::Processor::SetPlayerRevived completes this seat's turn.
        self.state.revived_this_turn.insert(id.index());

        self.set_alive(id, true);
        if self.runtime.is_live() {
            crate::visibility::refresh_all(self);
        }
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
