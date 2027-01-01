//! Sequential activation in XP2 Game::Processor turn order.
use super::{Simulator, diplomacy};
use crate::state::{GameState, Phase, PlayerKind};
use c6_core::{EntityId, PlayerId};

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
    pub(in crate::engine) fn advance_roster(&mut self, actor: PlayerId) {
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
            self.world_mut().select_next_player(next_player);
            return;
        }
        if !self.state.players().iter().any(|(_, p)| p.alive) {
            self.world_mut().set_phase(Phase::Finished);
            return;
        }
        // The world dispatcher enabled these segments at turn start.
        // Voting follows the last ordinary activation on the same turn.
        diplomacy::congress::open_scheduled(&mut self.world_mut());
        if !self.state.congress().agenda.is_empty() {
            self.continue_session();
        } else {
            self.wrap_roster();
        }
    }

    pub(in crate::engine) fn continue_session(&mut self) {
        let mut world = self.world_mut();
        if let Some(voter) = diplomacy::congress::next_voter(world.state()) {
            world.set_active_player(voter);
            return;
        }
        diplomacy::congress::resolve(&mut world);
        self.finish_action();
        self.wrap_roster();
    }

    fn wrap_roster(&mut self) {
        if self.state.phase() == Phase::Finished {
            return;
        }
        self.finish_world_turn();
        if self.state.phase() == Phase::Finished {
            return;
        }
        self.world_mut().begin_world_turn();
        self.begin_world_turn();
        let first =
            order(&self.state).find(|&id| self.state.players().get(id).is_some_and(|p| p.alive));
        if self.state.phase() != Phase::Finished
            && let Some(first) = first
        {
            self.world_mut().select_next_player(first);
        }
    }

    /// Run one selected player's opening. An eliminated player may yield
    /// directly to the next player. Repeated calls cannot grant income twice.
    pub fn activate_selected(&mut self) -> Result<(), crate::CommandError> {
        if self.state.phase() != Phase::Starting {
            return Err("no player awaiting activation".into());
        }
        let actor = self.state.active_player();
        self.world_mut().set_phase(Phase::Decisions);
        self.begin_activation(actor);
        if self.state.phase() != Phase::Finished
            && self.state.players().get(actor).is_some_and(|p| !p.alive)
        {
            self.advance_roster(actor);
        }
        Ok(())
    }

    /// Ordinary callers run through seats with no decisions in one command.
    pub(in crate::engine) fn advance_to_decisions(&mut self) -> Result<(), crate::CommandError> {
        while self.state.phase() == Phase::Starting {
            let actor = self.state.active_player();
            self.activate_selected()?;
            if self.state.phase() == Phase::Decisions
                && self.state.players().get(actor).is_some_and(|p| {
                    p.kind == PlayerKind::FreeCities
                        && p.cities.is_empty()
                        && p.units.is_empty()
                        && p.current_tech.is_some()
                        && p.current_civic.is_some()
                })
            {
                self.advance_roster(actor);
            }
        }
        Ok(())
    }
}

#[test]
fn player_handoff_precedes_opening_and_can_be_saved() {
    use crate::{Command, MatchConfig};
    let mut normal = Simulator::new_stock(MatchConfig::default()).unwrap();
    let actor = normal.state().active_player();
    let mut stepped = Simulator::from_snapshot(normal.state().clone());
    normal.execute(actor, Command::ForceEndTurn).unwrap();
    stepped.step(actor, Command::ForceEndTurn).unwrap();
    assert_eq!(stepped.state().phase(), Phase::Starting);
    let next = stepped.state().active_player();
    assert_ne!(actor, next);
    assert!(stepped.step(next, Command::ForceEndTurn).is_err());
    let mut resumed = Simulator::from_snapshot(stepped.state().clone());
    resumed.activate_selected().unwrap();
    assert!(resumed.activate_selected().is_err());
    assert_eq!(resumed.state().phase(), Phase::Decisions);
    assert_eq!(
        resumed.state().active_player(),
        normal.state().active_player()
    );
    assert_eq!(
        resumed.state().rng().gameplay,
        normal.state().rng().gameplay
    );
}

#[test]
fn external_ai_closes_a_won_turn_before_pausing_at_the_next_opening() {
    use crate::{
        Command, MatchConfig,
        state::{Victory, VictoryKind},
    };
    let mut sim = Simulator::new_stock(MatchConfig::default()).unwrap();
    let actor = sim.state().active_player();
    let result = Victory {
        winner: actor,
        turn: sim.state().turn(),
        kind: VictoryKind::Science,
    };
    let mut w = sim.world_mut();
    w.set_human_difficulty(actor, None);
    w.set_external_controller(actor, true);
    w.set_victory(result);
    assert_eq!(sim.state().victory(), Some(result));
    sim.step(actor, Command::ForceEndTurn).unwrap();
    let next = sim.state().active_player();
    assert_ne!(next, actor);
    assert_eq!(sim.state().phase(), Phase::Finished);
    let mut sim = Simulator::from_snapshot(sim.state().clone());
    sim.step(actor, Command::OneMoreTurn).unwrap();
    assert_eq!(sim.state().phase(), Phase::Starting);
    sim.activate_selected().unwrap();
    assert_eq!(sim.state().active_player(), next);
    assert_eq!(sim.state().victory(), Some(result));
}
