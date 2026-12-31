use crate::engine::CommandError;
use crate::engine::dispatch::Dispatch;
use crate::state::{ConstructionRequest, FocusDirective, ProductionItem, ProductionOrder};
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
        placement: crate::state::QueuePlacement,
    },
    Produce {
        placement: crate::state::QueuePlacement,
        city: CityId,
        item: ProductionItem,
    },
    MoveProduction {
        city: CityId,
        from: usize,
        to: usize,
    },
    SwapProduction {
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
        directive: FocusDirective,
        enabled: bool,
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
        let s = &sim.state;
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
        let (c, item, placement, request) = match *command {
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
                if let Some(w) = &mut self.world() {
                    w.set_city_name(city, candidate);
                }
                return Ok(());
            }
            CityOrder::ResolveCapture { city, disposition } => {
                lifecycle::ownership::validate_disposition(s, actor, city, disposition)?;
                if let Some(w) = &mut self.world() {
                    lifecycle::ownership::resolve(w, city, disposition);
                }
                return Ok(());
            }
            CityOrder::Purchase {
                city,
                item,
                currency,
            } => {
                let cost = currency.quote(s, actor, city, item)?;

                match currency {
                    Currency::Gold if player.gold < cost => return Err("insufficient gold".into()),
                    Currency::Faith if player.faith < cost => {
                        return Err("insufficient faith".into());
                    }
                    _ => {}
                }
                if let Some(w) = &mut self.world() {
                    economy::purchases::purchase_with_payment(
                        w,
                        city,
                        item,
                        Some((currency, cost)),
                    );
                }
                return Ok(());
            }
            CityOrder::CancelProduction { city, index } => {
                let queue = &owned(city)?.queue;
                let Some(last) = queue.len().checked_sub(1) else {
                    return Ok(());
                };
                let index = index.min(last);
                if let Some(w) = &mut self.world() {
                    if index == 0 {
                        economy::stockpile::remove_front(w, city);
                    }
                    let order = w.state().cities().get(city).unwrap().queue[index];
                    economy::queue::suspend(w, city, order);
                    w.remove_city_order(city, index);
                    if index == 0 {
                        economy::queue::activate_front(w, city);
                    }
                }
                return Ok(());
            }
            CityOrder::MoveProduction { city, from, to }
            | CityOrder::SwapProduction { city, from, to } => {
                let c = owned(city)?;
                if from == to || from.max(to) >= c.queue.len() {
                    return Err("invalid production queue edit".into());
                }
                let swap = matches!(command, CityOrder::SwapProduction { .. });
                let changes_front = from == 0 || to == 0;
                if let Some(w) = &mut self.world() {
                    if changes_front {
                        economy::stockpile::remove_front(w, city);
                    }
                    w.reorder_city_queue(city, from, to, swap);
                    if changes_front {
                        economy::queue::activate_front(w, city);
                    }
                }
                return Ok(());
            }
            CityOrder::Construct {
                city,
                request,
                placement,
            } => {
                let c = owned(city)?;
                let item = economy::construction_target(s, city, request)?;
                (c, item, placement, Some(request))
            }
            CityOrder::Produce {
                city,
                item,
                placement,
            } => {
                let c = owned(city)?;
                economy::can_produce(s, city, item)?;
                (c, item, placement, None)
            }
            CityOrder::PurchasePlot { city, plot } => {
                let cost = economy::plot_purchase_cost(s, actor, city, plot)
                    .ok_or("plot cannot be purchased")?;
                if player.gold < cost {
                    return Err("insufficient gold".into());
                }
                // CanStart needs at least one offer on the purchasing city's
                // own border. Start can then target a sister city's border.
                if economy::purchasable_plots(s, actor, city).next().is_none() {
                    return Err("city has no purchasable plots".into());
                }
                if let Some(w) = &mut self.world() {
                    economy::purchase_plot(w, city, plot, cost);
                }
                return Ok(());
            }
            CityOrder::SwapTileOwner { city, plot } => {
                if !economy::citizens::can_swap(s, actor, city, plot) {
                    return Err("cannot swap tile owner".into());
                }
                if let Some(w) = &mut self.world() {
                    economy::borders::annex(w, city, plot);
                }
                return Ok(());
            }
            CityOrder::ManageCitizen { city, plot } => {
                let locked = economy::citizens::next_lock(s, actor, city, plot)
                    .ok_or("cannot assign citizen to plot")?;
                if let Some(w) = &mut self.world() {
                    economy::citizens::lock(w, city, plot, locked);
                }
                return Ok(());
            }
            CityOrder::SetCitizenFocus {
                city,
                directive,
                enabled,
            } => {
                owned(city)?;
                if let Some(w) = &mut self.world() {
                    w.set_city_citizen_focus(city, directive, enabled);
                    economy::reassign_citizens(w, city);
                }
                return Ok(());
            }
        };

        let city = c.id;
        let cost = economy::city_production_cost_hundredths(s, c, item);
        if placement != crate::state::QueuePlacement::Exclusive
            && !matches!(
                item,
                ProductionItem::Unit(_)
                    | ProductionItem::Formation { .. }
                    | ProductionItem::Project(_)
            )
            && c.queue
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    placement != crate::state::QueuePlacement::Replace(*i)
                        && (*i == 0 || !matches!(item, ProductionItem::Building(_)))
                })
                .map(|(_, o)| o)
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
        if let Some(w) = &mut self.world() {
            let order = ProductionOrder {
                item,
                progress: 0,
                fraction: 0,
                cost,
            };

            economy::queue::place_request(w, city, order, placement, request);
        }
        Ok(())
    }
}
