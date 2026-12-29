use crate::engine::{CommandError, GameEvent, Simulator};
use crate::{CaptureDisposition, economy, lifecycle, progression};
use c6_core::{CityId, PlayerId, PlotId, UnitKind};
use c6_state::{CitizenFocus, ConstructionRequest, ProductionItem, ProductionOrder};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CityOrder {
    NameCity {
        city: CityId,
        name: String,
    },
    Construct {
        city: CityId,
        request: ConstructionRequest,
        append: bool,
    },
    QueueProduction {
        city: CityId,
        item: ProductionItem,
    },
    MoveProduction {
        city: CityId,
        from: usize,
        to: usize,
    },
    CancelProduction {
        city: CityId,
        index: usize,
    },
    ResolveCapture {
        city: CityId,
        disposition: CaptureDisposition,
    },
    PurchaseBuildingFaith {
        city: CityId,
        building: c6_core::BuildingKind,
    },
    PurchaseFaith {
        city: CityId,
        unit: UnitKind,
    },
    SetProduction {
        city: CityId,
        item: ProductionItem,
    },
    PurchasePlot {
        city: CityId,
        plot: PlotId,
    },
    PurchaseGold {
        city: CityId,
        item: ProductionItem,
    },
    SetCitizenFocus {
        city: CityId,
        focus: CitizenFocus,
    },
    ManageCitizen {
        city: CityId,
        plot: PlotId,
    },
    SwapTileOwner {
        city: CityId,
        plot: PlotId,
    },
    PurchaseFormationFaith {
        city: CityId,
        unit: UnitKind,
        rank: c6_rules::MilitaryFormation,
    },
    PurchaseDistrictFaith {
        city: CityId,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    },
}

pub(in crate::engine) enum Plan {
    NameCity(CityId, String),
    EditQueue {
        city: CityId,
        from: usize,
        to: Option<usize>,
    },
    ResolveCapture(CityId, CaptureDisposition),
    PurchaseFaith {
        city: CityId,
        item: ProductionItem,
        cost: i64,
    },
    SetProduction {
        city: CityId,
        order: ProductionOrder,
        request: Option<ConstructionRequest>,
        append: bool,
    },
    PurchasePlot {
        city: CityId,
        plot: PlotId,
        cost: i64,
    },
    PurchaseGold {
        city: CityId,
        item: ProductionItem,
        cost: i64,
    },
    SetCitizenFocus {
        city: CityId,
        focus: CitizenFocus,
    },
    ManageCitizen {
        city: CityId,
        plot: PlotId,
        locked: u8,
    },
    SwapTileOwner(economy::citizens::PlotSwap),
}

impl Simulator {
    pub(in crate::engine) fn prepare_city(
        &self,
        actor: PlayerId,
        command: &CityOrder,
        player: &c6_state::Player,
    ) -> Result<Plan, CommandError> {
        match command {
            CityOrder::NameCity { city, name } => {
                if !player.cities.contains(city) {
                    return Err(CommandError::Rule("cannot name this city".into()));
                }
                // NameCity checks the entire owner's list, including the
                // selected city, restarting from the base name on each hit.
                let mut candidate = name.clone();
                let mut suffix = 0;
                while player
                    .cities
                    .iter()
                    .filter_map(|&id| self.state.cities().get(id))
                    .any(|c| c.name == candidate)
                {
                    suffix += 1;
                    candidate = format!("{name} {suffix}");
                }
                Ok(Plan::NameCity(*city, candidate))
            }
            CityOrder::ResolveCapture { city, disposition } => {
                lifecycle::ownership::validate_disposition(&self.state, actor, *city, *disposition)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::ResolveCapture(*city, *disposition))
            }
            CityOrder::PurchaseDistrictFaith { city, kind, plot } => {
                let cost = economy::faith_district_cost(
                    &self.rules,
                    &self.state,
                    actor,
                    *city,
                    *kind,
                    *plot,
                )
                .ok_or_else(|| {
                    CommandError::Rule("district cannot be purchased with faith".into())
                })?;
                if player.faith < cost {
                    return Err(CommandError::Rule("insufficient faith".into()));
                }
                Ok(Plan::PurchaseFaith {
                    city: *city,
                    item: ProductionItem::District {
                        kind: *kind,
                        plot: *plot,
                    },
                    cost,
                })
            }
            CityOrder::PurchaseBuildingFaith { city, building } => {
                let cost = progression::religion::benefits::building_cost(
                    &self.rules,
                    &self.state,
                    actor,
                    *city,
                    *building,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                if player.faith < cost {
                    return Err(CommandError::Rule("insufficient faith".into()));
                }
                Ok(Plan::PurchaseFaith {
                    city: *city,
                    item: ProductionItem::Building(*building),
                    cost,
                })
            }
            CityOrder::PurchaseFaith { city, unit }
            | CityOrder::PurchaseFormationFaith { city, unit, .. } => {
                let item = if let CityOrder::PurchaseFormationFaith { rank, .. } = command {
                    ProductionItem::Formation {
                        kind: *unit,
                        rank: *rank,
                    }
                } else {
                    ProductionItem::Unit(*unit)
                };
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                let cost = economy::faith_order_cost(&self.rules, &self.state, *city, item)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                if player.faith < cost {
                    return Err(CommandError::Rule("insufficient faith".into()));
                }
                Ok(Plan::PurchaseFaith {
                    city: *city,
                    item,
                    cost,
                })
            }
            CityOrder::MoveProduction { city, from, .. }
            | CityOrder::CancelProduction { city, index: from } => {
                let to = if let CityOrder::MoveProduction { to, .. } = command {
                    Some(*to)
                } else {
                    None
                };
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor
                    || *from >= c.queue.len()
                    || to.is_some_and(|i| i >= c.queue.len())
                {
                    return Err(CommandError::Rule("invalid production queue edit".into()));
                }
                if let Some(0) = to
                    && !c
                        .construction_requests
                        .iter()
                        .any(|req| req.matches(c.queue[*from].item))
                {
                    economy::can_produce(&self.rules, &self.state, *city, c.queue[*from].item)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                }
                Ok(Plan::EditQueue {
                    city: *city,
                    from: *from,
                    to,
                })
            }
            CityOrder::QueueProduction { city, .. }
            | CityOrder::SetProduction { city, .. }
            | CityOrder::Construct { city, .. } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                let (item, append, request) = match *command {
                    CityOrder::Construct {
                        request, append, ..
                    } => {
                        let item =
                            economy::construction_target(&self.rules, &self.state, *city, request)
                                .map_err(|m| CommandError::Rule(m.into()))?;
                        (item, append, Some(request))
                    }
                    CityOrder::SetProduction { item, .. }
                    | CityOrder::QueueProduction { item, .. } => {
                        economy::can_produce(&self.rules, &self.state, *city, item)
                            .map_err(|m| CommandError::Rule(m.into()))?;
                        (
                            item,
                            matches!(command, CityOrder::QueueProduction { .. }),
                            None,
                        )
                    }
                    _ => unreachable!(),
                };
                let cost =
                    economy::city_production_cost_hundredths(&self.rules, &self.state, c, item);
                if !matches!(
                    item,
                    ProductionItem::Unit(_)
                        | ProductionItem::Formation { .. }
                        | ProductionItem::Project(_)
                ) && c
                    .queue
                    .iter()
                    .skip(usize::from(!append))
                    .any(|o| match (o.item, item) {
                        (
                            ProductionItem::Wonder { kind: a, .. },
                            ProductionItem::Wonder { kind: b, .. },
                        ) => a == b,
                        _ => o.item == item,
                    })
                {
                    return Err(CommandError::Rule("already queued".into()));
                }
                Ok(Plan::SetProduction {
                    city: *city,
                    append,
                    request,
                    order: ProductionOrder {
                        item,
                        progress: 0,
                        fraction: 0,
                        cost,
                    },
                })
            }
            CityOrder::PurchasePlot { city, plot } => {
                let cost =
                    economy::plot_purchase_cost(&self.rules, &self.state, actor, *city, *plot)
                        .ok_or_else(|| CommandError::Rule("plot cannot be purchased".into()))?;
                if player.gold < cost {
                    return Err(CommandError::Rule("insufficient gold".into()));
                }
                // CanStart needs at least one offer on the purchasing city's
                // own border. Start can then target a sister city's border.
                if economy::purchasable_plots(&self.rules, &self.state, actor, *city)
                    .next()
                    .is_none()
                {
                    return Err(CommandError::Rule("city has no purchasable plots".into()));
                }
                Ok(Plan::PurchasePlot {
                    city: *city,
                    plot: *plot,
                    cost,
                })
            }
            CityOrder::PurchaseGold { city, item } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                economy::can_produce(&self.rules, &self.state, *city, *item)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                let cost =
                    economy::gold_purchase_cost_hundredths(&self.rules, &self.state, *city, *item)
                        .ok_or_else(|| {
                            CommandError::Rule("item cannot be purchased with gold".into())
                        })?;
                if player.gold < cost {
                    return Err(CommandError::Rule("insufficient gold".into()));
                }
                Ok(Plan::PurchaseGold {
                    city: *city,
                    item: *item,
                    cost,
                })
            }
            CityOrder::SwapTileOwner { city, plot } => {
                economy::citizens::swap(&self.rules, &self.state, actor, *city, *plot)
                    .map(Plan::SwapTileOwner)
                    .ok_or_else(|| CommandError::Rule("cannot swap tile owner".into()))
            }
            CityOrder::ManageCitizen { city, plot } => {
                economy::citizens::next_lock(&self.rules, &self.state, actor, *city, *plot)
                    .map(|locked| Plan::ManageCitizen {
                        city: *city,
                        plot: *plot,
                        locked,
                    })
                    .ok_or_else(|| CommandError::Rule("cannot assign citizen to plot".into()))
            }
            CityOrder::SetCitizenFocus { city, focus } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                Ok(Plan::SetCitizenFocus {
                    city: *city,
                    focus: *focus,
                })
            }
        }
    }

    pub(in crate::engine) fn apply_city(
        &mut self,
        actor: PlayerId,
        plan: Plan,
        events: &mut Vec<GameEvent>,
    ) {
        match plan {
            Plan::NameCity(city, name) => self
                .state
                .world_mut(&mut self.deltas)
                .edit_city(city, |c| c.name = name),
            Plan::ResolveCapture(city, disposition) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                lifecycle::ownership::resolve(&self.rules, &mut world, city, disposition);
                events.push(GameEvent::CaptureResolved {
                    city,
                    disposition,
                    owner: self.state.cities().get(city).map(|c| c.owner),
                });
            }
            Plan::PurchaseFaith { city, item, cost } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::purchases::purchase_with_payment(
                    &self.rules,
                    &mut world,
                    &self.runtime,
                    city,
                    item,
                    |w| {
                        w.player_mut(actor).unwrap().change_faith(-cost);
                    },
                );
                events.push(GameEvent::ProductionCompleted { city, item });
            }
            Plan::SetProduction {
                city,
                order,
                request,
                append,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::queue::place_request(
                    &self.rules,
                    &mut world,
                    city,
                    order,
                    append,
                    request,
                );
            }
            Plan::EditQueue { city, from, to } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let changes_front = (from == 0 || to == Some(0)) && to != Some(from);
                if changes_front {
                    economy::stockpile::remove_front(&self.rules, &mut world, city);
                }
                if to.is_none()
                    && let Some(order) = world
                        .state()
                        .cities()
                        .get(city)
                        .and_then(|c| c.queue.get(from))
                        .copied()
                {
                    economy::queue::suspend(&mut world, city, order);
                }
                world.edit_city(city, |c| {
                    let order = c.queue.remove(from);
                    if let Some(index) = to {
                        c.queue.insert(index, order);
                    }
                });
                if changes_front {
                    economy::queue::activate_front(&self.rules, &mut world, city);
                }
            }
            Plan::PurchasePlot { city, plot, cost } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::purchase_plot(&self.rules, &mut world, city, plot, cost);
            }
            Plan::PurchaseGold { city, item, cost } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    economy::purchases::purchase_with_payment(
                        &self.rules,
                        &mut world,
                        &self.runtime,
                        city,
                        item,
                        |w| {
                            w.player_mut(actor).unwrap().change_gold(-cost);
                        },
                    );
                }
                events.push(GameEvent::ProductionCompleted { city, item });
            }
            Plan::SwapTileOwner(swap) => {
                swap.apply(&self.rules, &mut self.state.world_mut(&mut self.deltas))
            }
            Plan::ManageCitizen { city, plot, locked } => economy::citizens::lock(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                city,
                plot,
                locked,
            ),
            Plan::SetCitizenFocus { city, focus } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_city(city, |c| c.citizen_focus = focus);
                economy::reassign_citizens(&self.rules, &mut world, city);
            }
        }
    }
}
