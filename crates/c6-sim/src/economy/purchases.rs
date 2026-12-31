//! Immediate purchases use the live construction gates, including resumed
//! district sites, but never credit previously invested production as money.
use super::{can_produce, construction::complete_immediate, district_cost, queue};
use crate::WorldMut;
use crate::modifiers::Evaluation;
use crate::state::{GameState, ProductionItem};
use c6_core::{CityId, DistrictKind, PlayerId, PlotId};
use c6_rules::{Channel, GovernorPromotion, TargetKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Currency {
    Gold,
    Faith,
}

impl Currency {
    /// Eligibility and price before checking the player's balance.
    pub fn quote(
        self,
        s: &GameState,
        actor: PlayerId,
        city: CityId,
        item: ProductionItem,
    ) -> Result<i64, &'static str> {
        use ProductionItem::*;
        match (self, item) {
            (Self::Faith, District { kind, plot }) => {
                faith_district_cost(s, actor, city, kind, plot)
                    .ok_or("district cannot be purchased with faith")
            }
            (Self::Faith, Building(kind)) => {
                crate::progression::religion::benefits::building_cost(s, actor, city, kind)
            }
            _ => {
                if s.cities().get(city).ok_or("unknown city")?.owner != actor {
                    return Err("city not owned");
                }
                match self {
                    Self::Faith => super::faith_order_cost(s, city, item),
                    Self::Gold => {
                        can_produce(s, city, item)?;
                        super::gold_purchase_cost_hundredths(s, city, item)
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
    s: &GameState,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
    gold: bool,
) -> Option<i64> {
    let c = s.cities().get(city)?;
    let owner = c.owner;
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
    let first = c
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| d.kind == kind);
    if gold && first.is_some_and(|d| d.pillaged) {
        return None;
    }
    // Divine Architect checks the damaged site's zoning eligibility but
    // purchases the district itself. It does not issue a repair order.
    let site = s
        .board()
        .district(plot)
        .and_then(|id| s.districts().get(id));
    let check = if !gold
        && let Some(d) =
            site.filter(|d| d.city == city && d.kind == kind && d.pillaged && d.completed)
        && s.rules().district(kind).role != c6_rules::DistrictRole::Center
    {
        ProductionItem::RepairDistrict(d.id)
    } else {
        ProductionItem::District { kind, plot }
    };
    can_produce(s, city, check).ok()?;
    let discount = Evaluation::for_city(s, owner, city).sum_i32(TargetKind::City, channel);
    Some(price(
        district_cost::current(s, owner, kind) * if gold { 4 } else { 2 },
        discount,
    ))
}

pub fn faith_district_cost(
    s: &GameState,
    actor: PlayerId,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) -> Option<i64> {
    s.cities().get(city).filter(|c| c.owner == actor)?;
    district(s, city, kind, plot, false)
}

pub(super) fn gold_district_cost(
    s: &GameState,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) -> Option<i64> {
    district(s, city, kind, plot, true)
}

#[cfg(test)]
pub(crate) fn purchase(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) {
    purchase_with_payment(w, city, item, None);
}

pub(crate) fn purchase_with_payment(
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
    payment: Option<(super::purchases::Currency, i64)>,
) {
    super::stockpile::spend_minor_purchase(w, city, item);
    if let ProductionItem::Building(k) = item {
        // Purchase always uses GetPrereqDistrictPlotID, ignoring the
        // location of a previous explicit order for the same building.
        let c = w.state().cities().get(city).unwrap();
        if c.building_plot(k).is_some() {
            w.clear_city_building_plot(city, k);
        }
    }
    // XP2 delegates both currencies to XP1. FinishMoves synchronizes the
    // formation without processing the unit. CAN_MOVE_AFTER_PURCHASE is exclusive
    // to Heroes & Legends, outside the stock Gathering Storm roster.
    if let Some(unit) = complete_immediate(w, city, item, payment) {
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
            queue::activate_front(w, city);
        }
        super::settlement::discard_invalid_orders(w, city);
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
    let advance = w.remove_city_orders_for_purchase(city, item, interrupted.is_some());
    if advance {
        queue::activate_front(w, city);
    }
}
