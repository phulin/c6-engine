use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::state::{CitizenFocus, ConstructionRequest, ProductionItem, ProductionOrder};
use crate::{
    CaptureDisposition,
    economy::{self, Currency},
    lifecycle,
};
use c6_core::{CityId, PlotId};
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
    Produce {
        append: bool,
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
    PurchasePlot {
        city: CityId,
        plot: PlotId,
    },
    Purchase {
        currency: Currency,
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
}

impl Dispatch<'_> {
    pub(in crate::engine) fn city(self, command: &CityOrder) -> Result<(), CommandError> {
        let actor = self.actor;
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
                return self.edit(|w| w.edit_city(city, |c| c.name = candidate));
            }
            CityOrder::ResolveCapture { city, disposition } => {
                lifecycle::ownership::validate_disposition(s, actor, city, disposition)?;
                return self.edit(|w| {
                    lifecycle::ownership::resolve(w, city, disposition);
                });
            }
            CityOrder::Purchase {
                city,
                item,
                currency,
            } => {
                let cost = currency.quote(r, s, actor, city, item)?;

                match currency {
                    Currency::Gold if player.gold < cost => return Err("insufficient gold".into()),
                    Currency::Faith if player.faith < cost => {
                        return Err("insufficient faith".into());
                    }
                    _ => {}
                }
                return self.edit(|w| {
                    economy::purchases::purchase_with_payment(w, city, item, |w| {
                        let player = w.player_mut(actor).unwrap();
                        match currency {
                            Currency::Faith => player.change_faith(-cost),
                            Currency::Gold => player.change_gold(-cost),
                        }
                    });
                    w.observe(crate::Observation::ProductionCompleted { city, item });
                });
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
                return self.edit(|w| {
                    let changes_front = (from == 0 || to == Some(0)) && to != Some(from);
                    if changes_front {
                        economy::stockpile::remove_front(w, city);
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
                        economy::queue::activate_front(w, city);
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
            CityOrder::Produce { city, item, append } => {
                let c = owned(city)?;
                economy::can_produce(r, s, city, item)?;
                (c, item, append, None)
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
                return self.edit(|w| {
                    economy::purchase_plot(w, city, plot, cost);
                });
            }
            CityOrder::SwapTileOwner { city, plot } => {
                if !economy::citizens::can_swap(r, s, actor, city, plot) {
                    return Err("cannot swap tile owner".into());
                }
                return self.edit(|w| economy::borders::annex(w, city, plot));
            }
            CityOrder::ManageCitizen { city, plot } => {
                let locked = economy::citizens::next_lock(r, s, actor, city, plot)
                    .ok_or("cannot assign citizen to plot")?;
                return self.edit(|w| economy::citizens::lock(w, city, plot, locked));
            }
            CityOrder::SetCitizenFocus { city, focus } => {
                owned(city)?;
                return self.edit(|w| {
                    w.edit_city(city, |c| c.citizen_focus = focus);
                    economy::reassign_citizens(w, city);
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
        self.edit(|w| {
            let order = ProductionOrder {
                item,
                progress: 0,
                fraction: 0,
                cost,
            };

            economy::queue::place_request(w, city, order, append, request);
        })
    }
}
