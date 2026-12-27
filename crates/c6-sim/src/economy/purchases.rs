//! Immediate purchases use the live construction gates, including resumed
//! district sites, but never credit previously invested production as money.
use super::{can_produce, complete_item, district_cost, queue};
use crate::{
    SimRuntime,
    modifiers::{self, EvalContext},
};
use c6_core::{CityId, DistrictKind, PlayerId, PlotId};
use c6_rules::{Channel, CompiledRules, GovernorPromotion, TargetKind};
use c6_state::{GameState, ProductionItem, WorldMut};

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

pub(crate) fn purchase(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    city: CityId,
    item: ProductionItem,
) {
    super::stockpile::spend_minor_purchase(r, w, city, item);
    complete_item(r, w, rt, city, item);
    // Unlike repeatable unit training, a completed site/building retires
    // its queue entry and any invested progress in the same account.
    if matches!(
        item,
        ProductionItem::Building(_) | ProductionItem::District { .. }
    ) {
        let c = w.state().cities().get(city).unwrap();
        let front = c.active_order().is_some_and(|o| o.item == item);
        if c.queue.iter().chain(&c.suspended).any(|o| o.item == item) {
            w.edit_city(city, |c| {
                c.queue.retain(|o| o.item != item);
                c.suspended.retain(|o| o.item != item);
            });
            if front {
                queue::activate_front(r, w, city);
            }
        }
    }
}
