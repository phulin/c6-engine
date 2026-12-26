//! Unified NPC Driver for Barbarians, City-States, and Free Cities.
//!
//! Replaces the old 37k-LOC split between `src/npc/` and `src/engine/turn/`
//! with ONE shared tactical controller + typed `Operation` enum operating
//! purely over `PlayerView` and standard `Command`s.

mod tactics;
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

        self.state
            .tactics(view, rng, &mut self.spatial, &mut self.targets)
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
