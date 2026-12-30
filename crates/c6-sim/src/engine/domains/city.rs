use crate::engine::dispatch::Dispatch;
use crate::engine::{CommandError, GameEvent};
use crate::{
    CaptureDisposition,
    economy::{self, Currency},
    lifecycle,
};
use c6_core::{CityId, PlayerId, PlotId, UnitKind};
use crate::state::{CitizenFocus, ConstructionRequest, ProductionItem, ProductionOrder};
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

impl Dispatch<'_> {
    pub(in crate::engine) fn city(
        self,
        actor: PlayerId,
        command: &CityOrder,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let (r, s) = (sim.rules(), &sim.state);
        let player = s
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;

        let owned = |id| -> Result<_, CommandError> {
            let c = s.cities().get(id).ok_or("unknown city")?;
            if c.owner != actor {
                return Err("city not owned".into());
            }
            Ok(c)
        };
        let (c, item, append, request) = match *command {
            CityOrder::NameCity { city, ref name } => {
                if !player.cities.contains(&city) {
                    return Err("cannot name this city".into());
                }
                // NameCity checks the entire owner's list, including the
                // selected city, restarting from the base name on each hit.
                let mut candidate = name.clone();
                let mut suffix = 0;
                while player
                    .cities
                    .iter()
                    .filter_map(|&id| s.cities().get(id))
                    .any(|c| c.name == candidate)
                {
                    suffix += 1;
                    candidate = format!("{name} {suffix}");
                }
                return self.edit(|_, w, _| w.edit_city(city, |c| c.name = candidate));
            }
            CityOrder::ResolveCapture { city, disposition } => {
                lifecycle::ownership::validate_disposition(s, actor, city, disposition)?;
                return self.edit(|r, w, events| {
                    lifecycle::ownership::resolve(r, w, city, disposition);
                    events.push(GameEvent::CaptureResolved {
                        city,
                        disposition,
                        owner: w.state().cities().get(city).map(|c| c.owner),
                    });
                });
            }
            CityOrder::PurchaseGold { city, item } => {
                return self.purchase(actor, city, item, Currency::Gold);
            }
            CityOrder::PurchaseDistrictFaith { city, kind, plot } => {
                return self.purchase(
                    actor,
                    city,
                    ProductionItem::District { kind, plot },
                    Currency::Faith,
                );
            }
            CityOrder::PurchaseBuildingFaith { city, building } => {
                return self.purchase(
                    actor,
                    city,
                    ProductionItem::Building(building),
                    Currency::Faith,
                );
            }
            CityOrder::PurchaseFaith { city, unit } => {
                return self.purchase(actor, city, ProductionItem::Unit(unit), Currency::Faith);
            }
            CityOrder::PurchaseFormationFaith { city, unit, rank } => {
                return self.purchase(
                    actor,
                    city,
                    ProductionItem::Formation { kind: unit, rank },
                    Currency::Faith,
                );
            }
            CityOrder::MoveProduction { city, from, .. }
            | CityOrder::CancelProduction { city, index: from } => {
                let to = if let CityOrder::MoveProduction { to, .. } = command {
                    Some(*to)
                } else {
                    None
                };
                let c = s.cities().get(city).ok_or("unknown city")?;
                if c.owner != actor
                    || from >= c.queue.len()
                    || to.is_some_and(|i| i >= c.queue.len())
                {
                    return Err("invalid production queue edit".into());
                }
                if let Some(0) = to
                    && !c
                        .construction_requests
                        .iter()
                        .any(|req| req.matches(c.queue[from].item))
                {
                    economy::can_produce(r, s, city, c.queue[from].item)?;
                }
                return self.edit(|r, w, _| {
                    let changes_front = (from == 0 || to == Some(0)) && to != Some(from);
                    if changes_front {
                        economy::stockpile::remove_front(r, w, city);
                    }
                    if to.is_none() {
                        let order = w.state().cities().get(city).unwrap().queue[from];
                        economy::queue::suspend(w, city, order);
                    }
                    w.edit_city(city, |c| {
                        let order = c.queue.remove(from);
                        if let Some(index) = to {
                            c.queue.insert(index, order);
                        }
                    });
                    if changes_front {
                        economy::queue::activate_front(r, w, city);
                    }
                });
            }
            CityOrder::Construct {
                city,
                request,
                append,
            } => {
                let c = owned(city)?;
                let item = economy::construction_target(r, s, city, request)?;
                (c, item, append, Some(request))
            }
            CityOrder::SetProduction { city, item } | CityOrder::QueueProduction { city, item } => {
                let c = owned(city)?;
                economy::can_produce(r, s, city, item)?;
                (
                    c,
                    item,
                    matches!(command, CityOrder::QueueProduction { .. }),
                    None,
                )
            }
            CityOrder::PurchasePlot { city, plot } => {
                let cost = economy::plot_purchase_cost(r, s, actor, city, plot)
                    .ok_or("plot cannot be purchased")?;
                if player.gold < cost {
                    return Err("insufficient gold".into());
                }
                // CanStart needs at least one offer on the purchasing city's
                // own border. Start can then target a sister city's border.
                if economy::purchasable_plots(r, s, actor, city)
                    .next()
                    .is_none()
                {
                    return Err("city has no purchasable plots".into());
                }
                return self.edit(|r, w, _| {
                    economy::purchase_plot(r, w, city, plot, cost);
                });
            }
            CityOrder::SwapTileOwner { city, plot } => {
                let swap = economy::citizens::swap(r, s, actor, city, plot)
                    .ok_or("cannot swap tile owner")?;
                return self.edit(|r, w, _| swap.apply(r, w));
            }
            CityOrder::ManageCitizen { city, plot } => {
                let locked = economy::citizens::next_lock(r, s, actor, city, plot)
                    .ok_or("cannot assign citizen to plot")?;
                return self.edit(|r, w, _| economy::citizens::lock(r, w, city, plot, locked));
            }
            CityOrder::SetCitizenFocus { city, focus } => {
                owned(city)?;
                return self.edit(|r, w, _| {
                    w.edit_city(city, |c| c.citizen_focus = focus);
                    economy::reassign_citizens(r, w, city);
                });
            }
        };

        let city = c.id;
        let cost = economy::city_production_cost_hundredths(r, s, c, item);
        if !matches!(
            item,
            ProductionItem::Unit(_) | ProductionItem::Formation { .. } | ProductionItem::Project(_)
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
            return Err("already queued".into());
        }
        self.edit(|r, w, _| {
            let order = ProductionOrder {
                item,
                progress: 0,
                fraction: 0,
                cost,
            };

            economy::queue::place_request(r, w, city, order, append, request);
        })
    }
    fn purchase(
        self,
        actor: PlayerId,
        city: CityId,
        item: ProductionItem,
        currency: Currency,
    ) -> Result<(), CommandError> {
        let sim = self.sim();
        let player = sim
            .state
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        let cost = currency.quote(&sim.rules, &sim.state, actor, city, item)?;

        match currency {
            Currency::Gold if player.gold < cost => return Err("insufficient gold".into()),
            Currency::Faith if player.faith < cost => return Err("insufficient faith".into()),
            _ => {}
        }
        self.edit(|r, w, events| {
            economy::purchases::purchase_with_payment(r, w, city, item, |w| {
                let mut player = w.player_mut(actor).unwrap();
                match currency {
                    Currency::Faith => player.change_faith(-cost),
                    Currency::Gold => player.change_gold(-cost),
                }
            });
            events.push(GameEvent::ProductionCompleted { city, item });
        })
    }
}
