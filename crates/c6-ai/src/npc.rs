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
    Scout {
        owner: PlayerId,
        unit: UnitId,
        camp: PlotId,
        report: Option<(CityId, PlotId)>,
    },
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
            self.state.plan(view);
        }

        if let Some(city) = view.pending_capture() {
            return Command::ResolveCapture {
                city,
                disposition: c6_sim::CaptureDisposition::Keep,
            };
        }
        let kind = view.player().kind;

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
            if kind == PlayerKind::CityState {
                if view.player().current_tech.is_none()
                    && let Some(tech) = view.iter_available_techs().next()
                {
                    return Command::ChooseTech { tech };
                }
                if view.player().current_civic.is_none()
                    && let Some(civic) = view.iter_available_civics().next()
                {
                    return Command::ChooseCivic { civic };
                }
            }
            for (city, c) in view.owned_cities() {
                if c.queue.is_empty()
                    && let Some(item) = home_production(view, city)
                {
                    return Command::SetProduction { city, item };
                }
            }
            // Fire walled city ranged strikes at any enemy in range.
            if let Some(strike) = crate::defensive_strike(view) {
                return strike;
            }
        }

        // 2. Shared Tactical Pass (Barbarians, City-States, Free Cities):
        //    Priority: Promote -> High-value Attack -> Move toward hostile -> Wander/Fortify.

        for (uid, u) in view.owned_units() {
            if self.acted_units.contains(&uid) || u.movement.is_zero() {
                continue;
            }
            let def = view.rules().unit(u.kind);
            if def.flags.can_improve
                && let Some(&improvement) = view.legal_improvements(uid).first()
            {
                self.acted_units.push(uid);
                return Command::ImproveTile {
                    builder: uid,
                    improvement,
                };
            }
            let order = self.state.order(uid);
            if let Some(NpcOperation::Scout { camp, report, .. }) = order {
                let mut steps = [PlotId::NONE; 6];
                let moves = crate::legal_steps(view, uid, &mut steps);
                self.acted_units.push(uid);
                if let Some(&to) = moves.iter().max_by_key(|&&p| {
                    if report.is_some() {
                        return -(view.distance(p, *camp) as i32);
                    }
                    let frontier = view
                        .neighbors(p)
                        .into_iter()
                        .filter(|n| n.is_some() && !view.is_discovered(*n))
                        .count();
                    16 * frontier as i32 + rng.below(16) as i32
                }) {
                    return Command::MoveUnit { unit: uid, to };
                }
                continue;
            }
            if matches!(order, Some(NpcOperation::RaidCity { .. })) && view.can_pillage(uid) {
                self.acted_units.push(uid);
                return Command::Pillage { unit: uid };
            }
            // Promote ready units.
            if let Some(promo) = view.iter_legal_promotions(uid).next() {
                self.acted_units.push(uid);
                return Command::PromoteUnit {
                    unit: uid,
                    promotion: promo,
                };
            }
            // Take best legal attack (prefer kills or favorable damage ratio).
            let attacks = view.iter_legal_attacks(uid);
            if let Some(best) = attacks.max_by_key(|a| {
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
            let mut steps = [PlotId::NONE; 6];
            let moves = crate::legal_steps(view, uid, &mut steps);
            if moves.is_empty() {
                self.acted_units.push(uid);
                continue;
            }

            let enemy = crate::nearest_enemy(view, u.plot);
            let chosen = match order {
                Some(NpcOperation::RaidCity { target_plot, .. }) => {
                    let target = enemy
                        .filter(|&p| view.distance(u.plot, p) <= 2)
                        .unwrap_or(*target_plot);
                    moves
                        .iter()
                        .copied()
                        .min_by_key(|&p| view.distance(p, target))
                }
                Some(NpcOperation::DefendHome { home_plot, .. }) => {
                    let home = *home_plot;
                    let goal = enemy
                        .filter(|&p| view.distance(home, p) <= 4)
                        .unwrap_or(home);
                    if def.is_combat()
                        && (u.plot == home
                            || (goal == home
                                && view.distance(u.plot, home) <= 2
                                && !moves.contains(&home)))
                    {
                        self.acted_units.push(uid);
                        if u.standing_order != c6_state::StandingOrder::Fortify {
                            return Command::FortifyUnit { unit: uid };
                        }
                        continue;
                    }
                    moves
                        .iter()
                        .copied()
                        .filter(|&p| {
                            view.distance(p, home) <= 4
                                || view.distance(p, home) < view.distance(u.plot, home)
                        })
                        .min_by_key(|&p| {
                            if def.flags.can_improve {
                                rng.below(100)
                            } else {
                                view.distance(p, goal)
                            }
                        })
                }
                _ => enemy
                    .and_then(|target| {
                        moves
                            .iter()
                            .copied()
                            .min_by_key(|&p| view.distance(p, target))
                    })
                    .or_else(|| Some(moves[rng.below(moves.len() as u32) as usize])),
            };

            self.acted_units.push(uid);
            if let Some(to) = chosen {
                return Command::MoveUnit { unit: uid, to };
            }
        }

        Command::EndTurn
    }
}

fn home_production(view: &PlayerView<'_>, city: CityId) -> Option<ProductionItem> {
    use ProductionItem::*;
    let ids = view.stock_ids();
    let army = view
        .owned_units()
        .filter(|(_, u)| view.rules().unit(u.kind).is_combat())
        .count();
    let builder = view
        .owned_units()
        .any(|(_, u)| view.rules().unit(u.kind).flags.can_improve);
    view.iter_producible_items(city)
        .filter_map(|item| {
            let priority = match item {
                RepairBuilding(_) | RepairDistrict(_) => 1000,
                Building(k) if k == ids.ancient_walls => 900,
                Unit(k) if k == ids.builder && !builder && army >= 2 => 800,
                Unit(k)
                    if army < 4
                        && view.rules().unit(k).is_combat()
                        && view.rules().unit(k).domain == c6_rules::Domain::Land =>
                {
                    let u = view.rules().unit(k);
                    (if army < 2 { 700 } else { 300 }) + i32::from(u.melee.max(u.ranged))
                }
                Building(k) if k == ids.monument || k == ids.granary => 500,
                Building(_) => 200,
                District { .. } => 100,
                _ => return None,
            };
            Some((priority, item))
        })
        .max_by_key(|&(score, _)| score)
        .map(|(_, item)| item)
}

impl NpcAiState {
    fn order(&self, unit: UnitId) -> Option<&NpcOperation> {
        self.operations.iter().find(|op| match op {
            NpcOperation::Scout { unit: id, .. } => *id == unit,
            NpcOperation::RaidCity { units, .. } | NpcOperation::DefendHome { units, .. } => {
                units.contains(&unit)
            }
        })
    }

    /// Update once per activation. A report survives fog, but requires a
    /// living scout to get back within one hex of its original outpost.
    fn plan(&mut self, view: &PlayerView<'_>) {
        use NpcOperation::*;
        let actor = view.actor();
        let owns = |id: &UnitId| view.player().units.contains(id);
        self.operations.retain_mut(|op| match op {
            Scout {
                owner, unit, camp, ..
            } => *owner != actor || (owns(unit) && view.own_camps().any(|p| p == *camp)),
            RaidCity {
                owner,
                target_city,
                target_plot,
                units,
            } if *owner == actor => {
                units.retain(owns);
                !units.is_empty()
                    && (!view.is_visible(*target_plot)
                        || view
                            .iter_visible_foreign_cities()
                            .any(|c| c.id == *target_city && view.is_at_war(c.owner)))
            }
            DefendHome { owner, .. } => *owner != actor,
            _ => true,
        });
        if view.player().kind != PlayerKind::Barbarian {
            for (_, city) in view.owned_cities() {
                let units = view
                    .owned_units()
                    .filter(|(_, u)| {
                        view.owned_cities()
                            .min_by_key(|(_, c)| view.distance(c.plot, u.plot))
                            .is_some_and(|(_, c)| c.plot == city.plot)
                    })
                    .map(|(id, _)| id)
                    .collect();
                self.operations.push(DefendHome {
                    owner: actor,
                    home_plot: city.plot,
                    units,
                });
            }
            return;
        }
        for (unit, u) in view.owned_units() {
            if view.rules().unit(u.kind).class != c6_rules::UnitClass::Recon {
                continue;
            }
            if self.order(unit).is_none()
                && let Some(camp) = view.own_camps().min_by_key(|&p| view.distance(p, u.plot))
            {
                self.operations.push(Scout {
                    owner: actor,
                    unit,
                    camp,
                    report: None,
                });
            }
            let Some(Scout { camp, report, .. }) = self
                .operations
                .iter_mut()
                .find(|o| matches!(o,Scout{unit:id,..} if *id==unit))
            else {
                continue;
            };
            let camp = *camp;
            if report.is_none() {
                *report = view
                    .iter_visible_foreign_cities()
                    .filter(|c| {
                        view.is_at_war(c.owner)
                            && view.distance(u.plot, c.plot)
                                <= u32::from(view.rules().unit(u.kind).sight)
                    })
                    .min_by_key(|c| view.distance(u.plot, c.plot))
                    .map(|c| (c.id, c.plot));
            }
            if view.distance(u.plot, camp) <= 1
                && let Some((target_city, target_plot)) = report.take()
            {
                let units = view
                    .owned_units()
                    .filter(|(id, g)| {
                        view.distance(g.plot, camp) <= 2
                            && view.rules().unit(g.kind).is_combat()
                            && self.order(*id).is_none()
                    })
                    .map(|(id, _)| id)
                    .collect::<Vec<_>>();
                if !units.is_empty() {
                    self.operations.push(RaidCity {
                        owner: actor,
                        target_city,
                        target_plot,
                        units,
                    });
                }
            }
        }
        for camp in view.own_camps() {
            let units = view
                .owned_units()
                .filter(|(id, u)| self.order(*id).is_none() && view.distance(u.plot, camp) <= 2)
                .map(|(id, _)| id)
                .collect::<Vec<_>>();
            if !units.is_empty() {
                self.operations.push(DefendHome {
                    owner: actor,
                    home_plot: camp,
                    units,
                });
            }
        }
    }
}
