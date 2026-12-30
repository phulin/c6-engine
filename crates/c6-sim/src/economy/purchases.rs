//! Immediate purchases use the live construction gates, including resumed
//! district sites, but never credit previously invested production as money.
use super::{can_produce, construction::complete_immediate, district_cost, queue};
use crate::WorldMut;
use crate::modifiers::{self, EvalContext};
use crate::state::{GameState, ProductionItem};
use c6_core::{CityId, DistrictKind, PlayerId, PlotId};
use c6_rules::{Channel, CompiledRules, GovernorPromotion, TargetKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Currency {
    Gold,
    Faith,
}

impl Currency {
    /// Eligibility and price before checking the player's balance.
    pub fn quote(
        self,
        r: &CompiledRules,
        s: &GameState,
        actor: PlayerId,
        city: CityId,
        item: ProductionItem,
    ) -> Result<i64, &'static str> {
        use ProductionItem::*;
        match (self, item) {
            (Self::Faith, District { kind, plot }) => {
                faith_district_cost(r, s, actor, city, kind, plot)
                    .ok_or("district cannot be purchased with faith")
            }
            (Self::Faith, Building(kind)) => {
                crate::progression::religion::benefits::building_cost(r, s, actor, city, kind)
            }
            _ => {
                if s.cities().get(city).ok_or("unknown city")?.owner != actor {
                    return Err("city not owned");
                }
                match self {
                    Self::Faith => super::faith_order_cost(r, s, city, item),
                    Self::Gold => {
                        can_produce(r, s, city, item)?;
                        super::gold_purchase_cost_hundredths(r, s, city, item)
                            .ok_or("item cannot be purchased with gold")
                    }
                }
            }
        }
    }
}

// Buildings convert to the purchase currency first. District and unit
// definitions instead expose their already scaled whole production price.
pub(crate) fn building_price(s: &GameState, production: i32, gold: bool, discount: i32) -> i64 {
    price(
        s.game_speed().adjust(production * if gold { 4 } else { 2 }),
        discount,
    )
}

fn price(base: i32, discount: i32) -> i64 {
    let base = i64::from(base);
    let whole = (base * i64::from(100 - discount.max(0)) / 100).max(1);
    (whole - whole % 5) * 100
}

fn district(
    r: &CompiledRules,
    s: &GameState,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
    gold: bool,
) -> Option<i64> {
    let owner = s.cities().get(city)?.owner;
    let (promotion, channel) = if gold {
        (
            GovernorPromotion::Contractor,
            Channel::PurchaseDiscountPercent,
        )
    } else {
        (
            GovernorPromotion::DivineArchitect,
            Channel::FaithPurchaseDiscount,
        )
    };
    if !s
        .players()
        .get(owner)?
        .has_established_promotion(city, promotion)
        || plot.index() >= s.board().plot_count()
    {
        return None;
    }
    can_produce(r, s, city, ProductionItem::District { kind, plot }).ok()?;
    let discount = modifiers::sum_i32(
        r,
        s,
        TargetKind::City,
        channel,
        &EvalContext::for_city(owner, city),
    );
    Some(price(
        district_cost::current(r, s, owner, kind) * if gold { 4 } else { 2 },
        discount,
    ))
}

pub fn faith_district_cost(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) -> Option<i64> {
    s.cities().get(city).filter(|c| c.owner == actor)?;
    district(r, s, city, kind, plot, false)
}

pub(super) fn gold_district_cost(
    r: &CompiledRules,
    s: &GameState,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) -> Option<i64> {
    district(r, s, city, kind, plot, true)
}

#[cfg(test)]
pub(crate) fn purchase(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
) {
    purchase_with_payment(r, w, city, item, |_| {});
}

pub(crate) fn purchase_with_payment(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
    pay: impl FnOnce(&mut WorldMut<'_>),
) {
    super::stockpile::spend_minor_purchase(r, w, city, item);
    if let ProductionItem::Building(k) = item {
        // Purchase always uses GetPrereqDistrictPlotID, ignoring the
        // location of a previous explicit order for the same building.
        let c = w.state().cities().get(city).unwrap();
        if c.building_plot(k).is_some() {
            w.edit_city(city, |c| c.building_plots.retain(|&(other, _)| other != k));
        }
    }
    // XP2 delegates both currencies to XP1. FinishMoves synchronizes the
    // formation without processing the unit. CAN_MOVE_AFTER_PURCHASE is exclusive
    // to Heroes & Legends, outside the stock Gathering Storm roster.
    if let Some(unit) = complete_immediate(r, w, city, item, pay) {
        crate::movement::finish_preserving_activity(w, unit);
    }
    if matches!(item, ProductionItem::Building(_)) {
        // As with free grants, CreateBuilding calls JustRemoveBuilding
        // only for a matching queue node. Suspended work is independent.
        if w.state()
            .cities()
            .get(city)
            .unwrap()
            .queue
            .iter()
            .any(|o| o.item == item)
            && queue::retain_orders(w, city, |o| o.item != item)
        {
            queue::activate_front(r, w, city);
        }
        super::settlement::discard_invalid_orders(r, w, city);
        return;
    }
    if !matches!(item, ProductionItem::District { .. }) {
        return;
    }
    let c = w.state().cities().get(city).unwrap();
    // CreateDistrict rechecks the active zoning order at the purchased
    // plot. A different site is interrupted but keeps its investment.
    let interrupted = c.active_order().copied().filter(|o| {
        o.item != item
            && matches!(
                o.item,
                ProductionItem::District { .. } | ProductionItem::RepairDistrict(_)
            )
    });
    if interrupted.is_none() && !c.queue.iter().chain(&c.suspended).any(|o| o.item == item) {
        return;
    }
    if let Some(order) = interrupted {
        // CreateDistrict resets the purchased type's entire progress account.
        if super::zoning::kind(w.state(), order.item) != super::zoning::kind(w.state(), item) {
            queue::suspend(w, city, order);
        }
    }
    let mut advance = false;
    w.edit_city(city, |c| {
        advance = interrupted.is_some() || c.active_order().is_some_and(|o| o.item == item);
        if interrupted.is_some() {
            c.queue.remove(0);
        }
        c.queue.retain(|o| o.item != item);
        c.suspended.retain(|o| o.item != item);
    });
    if advance {
        queue::activate_front(r, w, city);
    }
}
