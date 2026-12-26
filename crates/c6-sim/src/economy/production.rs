//! Production accounting for turn yields, chops and harvests.
use crate::modifiers::{self, EvalContext};
use c6_core::CityId;
use c6_rules::{Channel, CompiledRules};
use c6_state::{City, GameState, ProductionItem, WorldMut};

// The common denominator of hundredth-unit credits and Q8 multipliers is
// 6400. This keeps both the public hundredths and every fractional Q8 tick
// through queue edits, salvage, overflow and checkpointing.
const CENT: i64 = 64;
const TICK: i64 = 25;
const ONE: i64 = 256;

fn value(cents: i32, fraction: u8) -> i64 {
    i64::from(cents) * CENT + i64::from(fraction)
}

fn split(value: i64) -> (i32, u8) {
    let v = value.clamp(0, i64::from(i32::MAX) * CENT);
    ((v / CENT) as i32, (v % CENT) as u8)
}

fn multiplier(rules: &CompiledRules, state: &GameState, city: &City, item: ProductionItem) -> i64 {
    let mut ctx = EvalContext::for_city(city.owner, city.id);
    let mut scale = ONE;
    let channel = match item {
        ProductionItem::Unit(k) => {
            ctx.target_unit_kind = Some(k);
            Channel::UnitProductionPercent
        }
        ProductionItem::Building(_) | ProductionItem::RepairBuilding(_) => {
            Channel::BuildingProductionPercent
        }
        ProductionItem::District { .. } | ProductionItem::RepairDistrict(_) => {
            Channel::DistrictProductionPercent
        }
        ProductionItem::Wonder { .. } => Channel::WonderProductionPercent,
        ProductionItem::Project(k) => {
            if rules.project(k).space.is_some() {
                scale += i64::from(modifiers::production_bonus_q8(
                    rules,
                    state,
                    Channel::SpaceProductionPercent,
                    &ctx,
                ));
            }
            Channel::ProjectProductionPercent
        }
    };
    (scale + i64::from(modifiers::production_bonus_q8(rules, state, channel, &ctx))).max(0)
}

/// AddProgress applies item bonuses to the current credit plus any previous
/// overflow. Only this credit, before item bonuses, can overflow again.
pub(super) fn invest(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: CityId,
    gain: i32,
) -> Option<ProductionItem> {
    let state = w.state();
    let city = state.cities().get(id)?;
    let incoming = value(gain.max(0), 0);
    let available = incoming + value(city.production_overflow, city.overflow_fraction);
    let Some(order) = city.active_order() else {
        if incoming > 0 {
            w.edit_city(id, |c| {
                (c.production_overflow, c.overflow_fraction) = split(available)
            });
        }
        return None;
    };
    let item = order.item;
    let variable = match item {
        ProductionItem::Project(k) => rules.project(k).progress_target_percent.is_some(),
        ProductionItem::Unit(k) => rules.unit(k).cost_progression != 0,
        _ => false,
    };
    let cost = if variable {
        super::production_cost_hundredths(rules, state, city.owner, item)
    } else {
        order.cost
    };
    let scale = multiplier(rules, state, city, item);
    let credit = if scale == ONE {
        available
    } else {
        ((available / TICK) * scale / ONE) * TICK
    };
    let progress = value(order.progress, order.fraction);
    let remaining = (value(cost, 0) - progress).max(0);
    let completed = credit >= remaining;
    if progress == 0 && credit > 0 {
        super::stockpile::spend(rules, w, city.owner, item);
    }
    w.edit_city(id, |c| {
        (c.production_overflow, c.overflow_fraction) = if completed {
            split(incoming - remaining)
        } else {
            (0, 0)
        };
        if completed {
            c.queue.remove(0);
        } else {
            let order = &mut c.queue[0];
            order.cost = cost;
            (order.progress, order.fraction) = split(progress + credit);
        }
    });
    completed.then_some(item)
}
