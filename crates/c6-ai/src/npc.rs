//! Unified NPC Driver for Barbarians, City-States, and Free Cities.
//!
//! Replaces the old 37k-LOC split between `src/npc/` and `src/engine/turn/`
//! with ONE shared tactical controller + typed `Operation` enum operating
//! purely over `PlayerView` and standard `Command`s.

use c6_core::{CityId, PlayerId, PlotId, Rng, UnitId};
use c6_sim::Command;
use c6_state::{PlayerKind, ProductionItem};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};

/// Typed NPC operation (replacing nullable 17-field kitchen-sink structs).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NpcOperation {
    RaidCity {
        owner: PlayerId,
        target_city: CityId,
        target_plot: PlotId,
        units: Vec<UnitId>,
    },
    DefendHome {
        owner: PlayerId,
        home_plot: PlotId,
        units: Vec<UnitId>,
    },
}

/// Serializable external AI state persisted alongside `GameState` in `MatchSnapshot`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NpcAiState {
    pub operations: Vec<NpcOperation>,
}

#[derive(Clone, Debug, Default)]
pub struct NpcDriver {
    state: NpcAiState,
    processed_turn: (u32, PlayerId),
    acted_units: Vec<UnitId>,
}

impl NpcDriver {
    pub fn new() -> Self {
        Self::from_state(NpcAiState::default())
    }

    pub fn from_state(state: NpcAiState) -> Self {
        Self {
            state,
            processed_turn: (0, PlayerId::NONE),
            acted_units: Vec::new(),
        }
    }

    pub fn state(&self) -> &NpcAiState {
        &self.state
    }

    /// Unified tactical + homeland decision step for Barbarians, City-States, and Free Cities.
    pub fn choose_command(&mut self, view: &PlayerView<'_>, rng: &mut Rng) -> Command {
        let key = (view.turn(), view.actor());
        if self.processed_turn != key {
            self.processed_turn = key;
            self.acted_units.clear();
        }

        if let Some(city) = view.pending_capture() {
            return Command::ResolveCapture { city, disposition: c6_sim::CaptureDisposition::Keep };
        }
        let kind = view.player().kind;
        let ids = view.stock_ids();

        // 1. City-States: found initial city immediately if they have a Settler.
        if kind == PlayerKind::CityState {
            for (uid, u) in view.owned_units() {
                if view.rules().unit(u.kind).flags.can_found_city && view.can_found_city(uid) {
                    return Command::FoundCity {
                        settler: uid,
                        name: view.player().name.clone(),
                    };
                }
            }
        }
        if matches!(kind, PlayerKind::CityState | PlayerKind::FreeCities) {
            // Pick production for idle minor cities (defenders & walls).
            for (cid, c) in view.owned_cities() {
                if c.queue.is_empty() {
                    let options = view.producible_items(cid);
                    let pick = options
                        .iter()
                        .copied()
                        .find(|&it| it == ProductionItem::Building(ids.ancient_walls))
                        .or_else(|| {
                            options
                                .iter()
                                .copied()
                                .find(|&it| it == ProductionItem::Unit(ids.archer))
                        })
                        .or_else(|| {
                            options
                                .iter()
                                .copied()
                                .find(|&it| it == ProductionItem::Unit(ids.warrior))
                        })
                        .or_else(|| options.first().copied());
                    if let Some(item) = pick {
                        return Command::SetProduction { city: cid, item };
                    }
                }
            }
            // Fire walled city ranged strikes at any enemy in range.
            for (cid, _) in view.owned_cities() {
                if let Some(&target) = view.legal_city_strikes(cid).first() {
                    return Command::CityStrike { city: cid, target };
                }
            }
        }

        // 2. Shared Tactical Pass (Barbarians, City-States, Free Cities):
        //    Priority: Promote -> High-value Attack -> Move toward hostile -> Wander/Fortify.
        let enemies = view.visible_foreign_units();
        let enemy_cities = view.visible_foreign_cities();

        for (uid, u) in view.owned_units() {
            if self.acted_units.contains(&uid) || u.movement.is_zero() {
                continue;
            }
            // Promote ready units.
            if let Some(&promo) = view.legal_promotions(uid).first() {
                self.acted_units.push(uid);
                return Command::PromoteUnit {
                    unit: uid,
                    promotion: promo,
                };
            }
            // Take best legal attack (prefer kills or favorable damage ratio).
            let attacks = view.legal_attacks(uid);
            if let Some(best) = attacks.into_iter().max_by_key(|a| {
                let kill_bonus = if a.forecast.defender_damage >= 80 {
                    200
                } else {
                    0
                };
                kill_bonus + a.forecast.defender_damage * 2 - a.forecast.attacker_damage
            }) {
                if best.forecast.defender_damage > 0
                    && (kind == PlayerKind::Barbarian
                        || best.forecast.defender_damage >= best.forecast.attacker_damage / 2)
                {
                    self.acted_units.push(uid);
                    return Command::Attack {
                        attacker: uid,
                        mode: best.mode,
                        plot: best.target_plot,
                    };
                }
            }

            // Move toward nearest visible hostile unit or city (or wander near home).
            let moves = view.legal_step_moves(uid);
            if moves.is_empty() {
                self.acted_units.push(uid);
                continue;
            }

            let target_plot = enemies
                .iter()
                .filter(|e| view.is_at_war(e.owner))
                .map(|e| e.plot)
                .chain(
                    enemy_cities
                        .iter()
                        .filter(|c| view.is_at_war(c.owner))
                        .map(|c| c.plot),
                )
                .min_by_key(|&p| view.distance(u.plot, p));

            let chosen = if let Some(goal) = target_plot {
                moves
                    .iter()
                    .copied()
                    .min_by_key(|&m| view.distance(m, goal))
            } else if kind == PlayerKind::CityState {
                // Stay within 4 tiles of capital.
                let cap = view
                    .owned_cities()
                    .next()
                    .map(|(_, c)| c.plot)
                    .unwrap_or(u.plot);
                let nearby: Vec<PlotId> = moves
                    .into_iter()
                    .filter(|&m| view.distance(m, cap) <= 4)
                    .collect();
                if nearby.is_empty() {
                    None
                } else {
                    Some(nearby[rng.below(nearby.len() as u32) as usize])
                }
            } else {
                // Barbarian wander / raid patrol.
                Some(moves[rng.below(moves.len() as u32) as usize])
            };

            self.acted_units.push(uid);
            if let Some(to) = chosen {
                return Command::MoveUnit { unit: uid, to };
            }
        }

        Command::EndTurn
    }
}
