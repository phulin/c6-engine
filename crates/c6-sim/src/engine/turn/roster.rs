//! Sequential activation in XP2 Game::Processor turn order.
use super::{GameEvent, Simulator, diplomacy};
use c6_core::{EntityId, PlayerId};
use c6_state::{GameState, Phase, PlayerKind};

/// Stock setup appends the hidden players in allocation order. XP2
/// processes them in slot order, Free Cities before Barbarians, after
/// all lower slots (including any activated clan candidates). Preserve
/// IDs and leave explicit scenario orders without this tail untouched.
pub(super) fn order(s: &GameState) -> impl Iterator<Item = PlayerId> + use<> {
    let players = s.players();
    let count = players.slot_count();
    let last = (0..count).rev().find(|&i| {
        players
            .get(PlayerId::from_index(i))
            .is_some_and(|p| p.clan_origin.is_none())
    });
    let pair = last.filter(|&i| {
        i > 0
            && players.get(PlayerId::from_index(i)).unwrap().kind == PlayerKind::FreeCities
            && players
                .get(PlayerId::from_index(i - 1))
                .is_some_and(|p| p.kind == PlayerKind::Barbarian)
    });
    let split = pair.map_or(count, |free| free - 1);
    (0..split)
        .chain((split + 2)..count)
        .chain(pair)
        .chain(pair.map(|i| i - 1))
        .map(PlayerId::from_index)
}

impl Simulator {
    pub(in crate::engine) fn advance_roster(
        &mut self,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
    ) {
        // A revived seat participates in global end-of-turn effects but
        // cannot activate until Player::Processor::BeginTurn resets the roster.
        let next = order(&self.state)
            .skip_while(|&id| id != actor)
            .skip(1)
            .find(|&id| {
                self.state.players().get(id).is_some_and(|p| p.alive)
                    && !self.state.revived_this_turn(id)
            });
        if let Some(next_player) = next {
            self.start_roster_player(next_player, events);
            return;
        }
        if !self.state.players().iter().any(|(_, p)| p.alive) {
            self.state
                .world_mut(&mut self.deltas)
                .set_phase(Phase::Finished);
            return;
        }
        self.finish_world_turn(events);
        if self.state.phase() == Phase::Finished {
            return;
        }
        self.begin_world_turn(events);
        if self.state.phase() == Phase::Finished {
            return;
        }
        if !self.state.congress().agenda.is_empty() {
            self.continue_session(events);
            return;
        }
        self.start_first_living(events);
    }

    pub(in crate::engine) fn continue_session(&mut self, events: &mut Vec<GameEvent>) {
        let mut world = self.state.world_mut(&mut self.deltas);
        if let Some(voter) = diplomacy::congress::next_voter(world.state()) {
            world.set_active_player(voter);
            return;
        }
        diplomacy::congress::resolve(&self.rules, &mut world, events);
        self.settle_after_action(events);
        self.start_first_living(events);
    }

    fn start_first_living(&mut self, events: &mut Vec<GameEvent>) {
        let first =
            order(&self.state).find(|&id| self.state.players().get(id).is_some_and(|p| p.alive));
        if self.state.phase() != Phase::Finished
            && let Some(first) = first
        {
            self.start_roster_player(first, events);
        }
    }

    fn start_roster_player(&mut self, next_player: PlayerId, events: &mut Vec<GameEvent>) {
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_active_player(next_player);
        }
        self.begin_activation(next_player, events);
        // Research callbacks precede transfers, including loss of the last city.
        if self.state.phase() != Phase::Finished
            && self.state.players().get(next_player).is_some_and(|p| {
                !p.alive
                    || (p.kind == PlayerKind::FreeCities
                        && p.cities.is_empty()
                        && p.units.is_empty()
                        && p.research_reports.is_empty()
                        && p.current_tech.is_some()
                        && p.current_civic.is_some())
            })
        {
            self.advance_roster(next_player, events);
        }
    }
}
