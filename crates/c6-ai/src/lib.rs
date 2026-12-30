//! External major-player policies, unified `NpcDriver` (Barbarians, City-States,
//! Free Cities), and `MatchRunner`.
//!
//! Strictly downstream of `c6-sim` and `c6-view`: `c6-sim` has zero knowledge of
//! this crate, and every AI decision flows through standard `Command`s.

use c6_sim::CombatOrder;
mod espionage;
pub mod heuristic;
pub mod npc;

use c6_core::{PlotId, Rng, UnitId};
use c6_sim::state::{GameState, Phase, PlayerKind, Victory};
use c6_sim::{Command, CommandError, Simulator};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

pub use heuristic::HeuristicPolicy;
pub use npc::{NpcAiState, NpcDriver};

fn defensive_strike(view: &PlayerView<'_>) -> Option<Command> {
    for (id, city) in view.owned_cities().filter(|(_, c)| c.outer_max_hp > 0) {
        if let Some(target) = view.iter_legal_city_strikes(id).next() {
            return Some(Command::Combat(CombatOrder::CityStrike {
                city: id,
                target,
            }));
        }
        for &district in &city.districts {
            if let Some(target) = view.iter_legal_district_strikes(district).next() {
                return Some(Command::Combat(CombatOrder::DistrictStrike {
                    district,
                    target,
                }));
            }
        }
    }
    None
}

/// Both tactical policies break ties by unit before city, then by view order.
fn nearest_enemy(view: &PlayerView<'_>, from: PlotId) -> Option<PlotId> {
    view.iter_visible_foreign_units()
        .filter(|e| view.is_at_war(e.owner))
        .map(|e| e.plot)
        .chain(
            view.iter_visible_foreign_cities()
                .filter(|c| view.is_at_war(c.owner))
                .map(|c| c.plot),
        )
        .min_by_key(|&p| view.distance(from, p))
}

/// Keep validated moves for scoring and random selection without allocating a Vec.
fn legal_steps<'a>(view: &PlayerView<'_>, unit: UnitId, buf: &'a mut [PlotId; 6]) -> &'a [PlotId] {
    let mut len = 0;
    for step in view.iter_legal_step_moves(unit) {
        buf[len] = step;
        len += 1;
    }
    &buf[..len]
}

/// External decision policy interface for any player.
pub trait Policy {
    fn choose_command(&mut self, view: &PlayerView<'_>, rng: &mut Rng) -> Command;
}

/// Complete serializable match snapshot: pure `GameState` + external `NpcAiState` + policy RNG.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchSnapshot {
    pub state: GameState,
    pub npc_ai: NpcAiState,
    pub policy_rng: Rng,
}

#[derive(Clone, Copy, Debug)]
pub struct MatchStats {
    pub turns_completed: u32,
    pub commands_executed: u64,
    pub victory: Option<Victory>,
}

/// Drives a complete simulation match using external `Policy` instances for major
/// players and a single unified `NpcDriver` for minor players.
pub struct MatchRunner {
    pub sim: Simulator,
    pub npc_driver: NpcDriver,
    major_policies: Vec<Option<Box<dyn Policy>>>,
    policy_rng: Rng,
}

impl MatchRunner {
    pub fn new(sim: Simulator, major_policies: Vec<Box<dyn Policy>>) -> Self {
        let policy_rng = sim.state().rng().policy;
        let player_slots = sim.state().players().slot_count();
        let mut slots: Vec<Option<Box<dyn Policy>>> = (0..player_slots).map(|_| None).collect();
        let mut iter = major_policies.into_iter();
        for (pid, p) in sim.state().players().iter() {
            if p.kind == PlayerKind::Major
                && let Some(pol) = iter.next()
            {
                slots[pid.index()] = Some(pol);
            }
        }
        Self {
            sim,
            npc_driver: NpcDriver::new(),
            major_policies: slots,
            policy_rng,
        }
    }

    pub fn from_snapshot(
        snapshot: MatchSnapshot,
        major_policies: Vec<Box<dyn Policy>>,
        verify_runtime: bool,
    ) -> Self {
        let sim =
            Simulator::from_snapshot(snapshot.state).with_runtime_verification(verify_runtime);
        let mut runner = Self::new(sim, major_policies);
        runner.npc_driver = NpcDriver::from_state(snapshot.npc_ai);
        runner.policy_rng = snapshot.policy_rng;
        runner
    }

    pub fn snapshot(&self) -> MatchSnapshot {
        MatchSnapshot {
            state: self.sim.snapshot(),
            npc_ai: self.npc_driver.state().clone(),
            policy_rng: self.policy_rng,
        }
    }

    /// Play through `max_turns` or until the game finishes. At the calendar
    /// limit this includes any Congress votes needed for adjudication.
    pub fn run_until(&mut self, max_turns: u32) -> Result<MatchStats, CommandError> {
        self.run_until_observed(max_turns, |_, _, _, _| {})
    }

    /// As `run_until`, calling `observe` before each attempted command. The final
    /// argument marks EndTurn forced by the activation limit.
    pub fn run_until_observed(
        &mut self,
        max_turns: u32,
        mut observe: impl FnMut(c6_core::PlayerId, PlayerKind, &Command, bool),
    ) -> Result<MatchStats, CommandError> {
        self.run_until_decisions(max_turns, |actor, kind, d, forced| {
            observe(actor, kind, d.command(), forced)
        })
    }

    /// Record complete replayable decisions including synchronized draws.
    pub fn run_until_decisions(
        &mut self,
        max_turns: u32,
        mut observe: impl FnMut(c6_core::PlayerId, PlayerKind, &c6_sim::Decision, bool),
    ) -> Result<MatchStats, CommandError> {
        let mut commands_executed = 0u64;
        let mut safety_per_turn = 0u32;
        let mut last_turn_actor = (self.sim.state().turn(), self.sim.state().active_player());

        while self.sim.state().phase() != Phase::Finished {
            let state = self.sim.state();
            // Turn-start victories wait for the final inter-round ballot.
            // Earlier checkpoints and extended play keep their usual cutoff.
            if state.turn() > max_turns {
                let end = u64::from(max_turns) + 1;
                if u64::from(state.turn()) != end
                    || state.end_turn() != Some(end)
                    || state.victory().is_some()
                    || state.congress().agenda.is_empty()
                {
                    break;
                }
            }
            let actor = self.sim.state().active_player();
            let turn = self.sim.state().turn();
            if (turn, actor) != last_turn_actor {
                last_turn_actor = (turn, actor);
                safety_per_turn = 0;
            }
            safety_per_turn += 1;

            let kind = self
                .sim
                .state()
                .players()
                .get(actor)
                .map_or(PlayerKind::Major, |p| p.kind);

            let forced = safety_per_turn > 128;
            let decision = if forced {
                Command::EndTurn.into()
            } else if kind == PlayerKind::Major {
                let view = PlayerView::from_simulator(&self.sim, actor)
                    .ok_or(CommandError::PlayerEliminated)?;
                self.npc_driver.observe_major(&view);
                self.major_policies
                    .get_mut(actor.index())
                    .and_then(Option::as_mut)
                    .map_or(Command::EndTurn, |pol| {
                        pol.choose_command(&view, &mut self.policy_rng)
                    })
                    .into()
            } else {
                self.npc_driver.decide(&self.sim)
            };
            if kind == PlayerKind::Major && *decision.command() == Command::EndTurn {
                let view = PlayerView::from_simulator(&self.sim, actor)
                    .ok_or(CommandError::PlayerEliminated)?;
                self.npc_driver.finish_major(&view);
            }
            observe(actor, kind, &decision, forced);
            self.sim.execute_decision(actor, decision)?;
            commands_executed += 1;
        }

        Ok(MatchStats {
            turns_completed: self.sim.state().turn(),
            commands_executed,
            victory: self.sim.state().victory(),
        })
    }
}

/// Helper to create a stock match with `HeuristicPolicy` for every major civ.
pub fn stock_heuristic_runner(sim: Simulator) -> MatchRunner {
    let major_count = sim
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .count();
    let policies: Vec<Box<dyn Policy>> = (0..major_count)
        .map(|_| Box::new(HeuristicPolicy::new()) as Box<dyn Policy>)
        .collect();
    MatchRunner::new(sim, policies)
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_sim::{MapProfile, MatchConfig};

    #[test]
    fn full_self_play_match_with_runtime_oracle_and_determinism() {
        let cfg = MatchConfig {
            content: c6_rules::Content::INSTALLED,
            seed: 99,
            map_seed: 99,
            profile: MapProfile::Custom {
                width: 24,
                height: 16,
                wrap_x: true,
            },
            major_players: 2,
            city_states: 2,
            barbarians: true,
            tribal_villages: true,
            turn_limit: 40,
        };

        let mut r1 =
            stock_heuristic_runner(Simulator::new_stock(cfg).with_runtime_verification(true));
        let s1 = r1.run_until(40).unwrap();
        assert!(s1.commands_executed > 50);

        // Exact determinism check: identical seed produces byte-identical GameState.
        let mut r2 = stock_heuristic_runner(Simulator::new_stock(cfg));
        let s2 = r2.run_until(40).unwrap();
        assert_eq!(s1.commands_executed, s2.commands_executed);
        assert_eq!(r1.sim.snapshot(), r2.sim.snapshot());
    }
}
