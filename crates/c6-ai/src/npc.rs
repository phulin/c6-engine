//! Unified NPC Driver for Barbarians, City-States, and Free Cities.
//!
//! Replaces the old 37k-LOC split between `src/npc/` and `src/engine/turn/`
//! with ONE shared tactical controller + typed `Operation` enum operating
//! purely over `PlayerView` and standard `Command`s.

use c6_sim::{CityOrder, ProgressionOrder, UnitOrder};
mod raids;
pub use raids::RaidPhase;
mod tactics;
pub(crate) mod value;
pub use tactics::Activation;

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
        #[serde(default)]
        phase: RaidPhase,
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
    #[serde(default)]
    pub activation: Activation,
}

#[derive(Debug, Default)]
pub struct NpcDriver {
    state: NpcAiState,
    spatial: c6_sim::movement::SpatialScratch,
    // Keep the widely explored Barbarian map across minor activations.
    barbarian: c6_sim::movement::SpatialScratch,
    targets: tactics::Targets,
}

impl Clone for NpcDriver {
    fn clone(&self) -> Self {
        Self::from_state(self.state.clone())
    }
}

impl NpcDriver {
    pub fn new() -> Self {
        Self::from_state(NpcAiState::default())
    }

    pub fn from_state(state: NpcAiState) -> Self {
        Self {
            state,
            ..Default::default()
        }
    }

    pub fn state(&self) -> &NpcAiState {
        &self.state
    }

    /// Unified tactical + homeland decision step for Barbarians, City-States, and Free Cities.
    pub fn choose_command(&mut self, view: &PlayerView<'_>, rng: &mut Rng) -> Command {
        let key = (view.turn(), view.actor());
        if self.state.activation.key != Some(key) {
            self.state.activation.reset(key);
            self.state.plan(view);
        }

        if let Some(city) = view.pending_capture() {
            return Command::City(CityOrder::ResolveCapture {
                city,
                disposition: c6_sim::CaptureDisposition::Keep,
            });
        }
        let kind = view.player().kind;
        if kind == PlayerKind::Barbarian
            && let Some(command) = self.state.tribe_command(view)
        {
            return command;
        }

        // 1. City-States: found initial city immediately if they have a Settler.
        if kind == PlayerKind::CityState {
            for (uid, u) in view.owned_units() {
                if view.rules().unit(u.kind).flags.can_found_city && view.can_found_city(uid) {
                    return Command::Unit(UnitOrder::FoundCity {
                        settler: uid,
                        name: view.player().name.clone(),
                    });
                }
            }
        }
        if matches!(kind, PlayerKind::CityState | PlayerKind::FreeCities) {
            if kind == PlayerKind::CityState {
                if view.player().current_tech.is_none()
                    && let Some(tech) = view.iter_available_techs().next()
                {
                    return Command::Progression(ProgressionOrder::ChooseTech { tech });
                }
                if view.player().current_civic.is_none()
                    && let Some(civic) = view.iter_available_civics().next()
                {
                    return Command::Progression(ProgressionOrder::ChooseCivic { civic });
                }
            }
            for (city, c) in view.owned_cities() {
                if c.queue.is_empty()
                    && let Some(item) = home_production(view, city)
                {
                    return Command::City(CityOrder::SetProduction { city, item });
                }
            }
            // Resolve city and district batteries before field actions.
            if let Some(strike) = tactics::defensive_strike(view) {
                return strike;
            }
        }

        let scratch = if kind == PlayerKind::Barbarian {
            &mut self.barbarian
        } else {
            &mut self.spatial
        };
        self.state.tactics(view, rng, scratch, &mut self.targets)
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
    view.iter_city_construction(city)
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
                _ => return None,
            };
            Some((priority, item))
        })
        .max_by_key(|&(score, _)| score)
        .map(|(_, item)| item)
        // Districts rank below every eligible construction item. The
        // original max_by_key chose the last entry on ties.
        .or_else(|| view.iter_district_sites(city).last())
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
        self.operations.retain_mut(|op| match op {
            Scout {
                owner, unit, camp, ..
            } => {
                *owner != actor
                    || view
                        .own_unit(*unit)
                        .and_then(|u| u.tribe)
                        .and_then(|id| view.own_tribe(id))
                        .is_some_and(|t| t.alive && t.camp == *camp && t.scout == *unit)
            }
            RaidCity {
                owner,
                target_city,
                target_plot,
                units,
                ..
            } if *owner == actor => {
                units.retain(|uid| {
                    view.own_unit(*uid).is_some_and(|u| {
                        u.tribe.is_none_or(|id| {
                            view.own_tribe(id)
                                .and_then(|t| t.expedition.as_ref())
                                .is_some_and(|e| {
                                    e.target.city == *target_city && e.members.contains(uid)
                                })
                        })
                    })
                });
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
            let Some(tribe) = u.tribe.and_then(|id| view.own_tribe(id)) else {
                continue;
            };
            if !tribe.alive || tribe.scout != unit {
                continue;
            }
            let camp = tribe.camp;
            if self.order(unit).is_none() {
                self.operations.push(Scout {
                    owner: actor,
                    unit,
                    camp,
                    report: tribe.report.map(|r| (r.city, r.plot)),
                });
            }
        }
        for camp in view.own_camps() {
            let units = view
                .owned_units()
                .filter(|(id, u)| {
                    self.order(*id).is_none()
                        && view.distance(u.plot, camp) <= 2
                        && u.tribe.is_none_or(|id| {
                            view.own_tribe(id)
                                .is_some_and(|t| t.alive && t.camp == camp)
                        })
                })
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
