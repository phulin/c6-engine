//! XP2 considers the immediate successor for training exclusions, but
//! follows the full unlocked chain for upgrades and invested production.
use super::{stockpile, trainable_unit_type};
use c6_core::UnitKind;
use c6_rules::CompiledRules;
use c6_state::{City, GameState, Player, PlayerKind, ProductionItem, ProductionOrder};

fn next(r: &CompiledRules, p: &Player, kind: UnitKind) -> Option<UnitKind> {
    let base = r.unit(kind).upgrade_to?;
    let unit = r.leader(p.leader).map_or(base, |l| l.unit(base));
    let def = r.unit(unit);
    (p.has_unit_prerequisites(def) && (!def.flags.unique || p.unique_units.contains(unit.index())))
        .then_some(unit)
}

pub fn available_upgrade(r: &CompiledRules, p: &Player, kind: UnitKind) -> Option<UnitKind> {
    let first = next(r, p, kind)?;
    let mut target = first;
    // CheckForUnitUpgradeCycle stops at the first successor on a cycle.
    for _ in 0..r.units.len() {
        let Some(n) = next(r, p, target) else {
            return Some(target);
        };
        target = n;
    }
    Some(first)
}

pub(super) fn superseded(
    r: &CompiledRules,
    s: &GameState,
    city: &City,
    p: &Player,
    item: ProductionItem,
) -> bool {
    if p.kind != PlayerKind::Major {
        return false;
    }
    let Some(target) = item.unit().and_then(|u| next(r, p, u)) else {
        return false;
    };
    let upgraded = match item {
        ProductionItem::Formation { rank, .. } => ProductionItem::Formation { kind: target, rank },
        _ => ProductionItem::Unit(target),
    };
    trainable_unit_type(r, p, target) && stockpile::can_purchase(r, s, p, city.id, upgraded)
}

/// A newly exposed invalid queue node is popped by OnNewFrontUnit.
/// UpdateUnitProgress instead attempts to replace an already active node.
pub(super) enum Progress {
    Normal,
    Upgrade(ProductionOrder),
    NoCredit,
}

pub(super) fn update_front(
    r: &CompiledRules,
    w: &mut c6_state::WorldMut<'_>,
    id: c6_core::CityId,
) -> Progress {
    use super::construction::{OrderCheck, can_produce, check_item};
    let s = w.state();
    let Some(city) = s.cities().get(id) else {
        return Progress::NoCredit;
    };
    let Some(order) = city.active_order().copied() else {
        return Progress::Normal;
    };
    if order.item.unit().is_none() && !matches!(order.item, ProductionItem::Project(_)) {
        return Progress::Normal;
    }
    if check_item(r, s, id, order.item, OrderCheck::Continuing).is_ok() {
        return Progress::Normal;
    }
    let player = s.players().get(city.owner).unwrap();
    // UpdateProjectProgress pops an ineligible project without crediting
    // its successor. Units may instead upgrade into a valid replacement.
    let Some(target) = order
        .item
        .unit()
        .and_then(|kind| available_upgrade(r, player, kind))
    else {
        stockpile::remove_front(r, w, id);
        super::queue::suspend(w, id, order);
        w.edit_city(id, |c| {
            c.queue.remove(0);
        });
        super::queue::activate_front(r, w, id);
        return Progress::NoCredit;
    };
    // The availability check is for the standard rank, then the actual
    // replacement retains its original formation and strategic charge.
    if can_produce(r, s, id, ProductionItem::Unit(target)).is_err() {
        return Progress::NoCredit;
    }
    let item = match order.item {
        ProductionItem::Formation { rank, .. } => ProductionItem::Formation { rank, kind: target },
        _ => ProductionItem::Unit(target),
    };
    let cost = super::city_production_cost_hundredths(r, s, city, item);
    Progress::Upgrade(ProductionOrder {
        item,
        cost,
        ..order
    })
}

/// PopFront runs all front checks before Add(PREPEND). Unlike a move
/// or swap, PREPEND leaves the intervening order's reservation intact.
/// If the new unit fails admission, the next order runs its checks again
/// before the strategic charge and carryover are applied.
pub(super) fn upgrade(
    r: &CompiledRules,
    w: &mut c6_state::WorldMut<'_>,
    id: c6_core::CityId,
    source: ProductionOrder,
    target: ProductionOrder,
) -> Option<ProductionOrder> {
    use super::queue;
    stockpile::remove_front(r, w, id);
    w.edit_city(id, |c| {
        c.queue.remove(0);
    });
    queue::activate_front(r, w, id);
    // Only pre-existing work in the target type exempts it from reservation.
    w.edit_city(id, |c| {
        if c.queue.is_empty() {
            c.previous_production = None;
        }
        c.queue.insert(
            0,
            ProductionOrder {
                progress: 0,
                fraction: 0,
                ..target
            },
        )
    });
    queue::activate_front(r, w, id);
    // Both writes happen after the intervening front checks, even if
    // the replacement could not reserve the requested formation.
    if source.has_balance() {
        w.edit_city(id, |c| {
            if let Some(copy) = c
                .queue
                .iter_mut()
                .find(|o| o.item.shares_progress(source.item))
            {
                copy.progress = source.progress;
                copy.fraction = source.fraction;
            } else {
                c.suspended.push(source);
            }
        });
    }
    let city = w.state().cities().get(id)?;
    // A surviving copy of another rank uses the same production account.
    if let Some(front) = city
        .active_order()
        .filter(|o| o.item.shares_progress(target.item))
    {
        return Some(*front);
    }
    if city
        .queue
        .iter()
        .chain(&city.suspended)
        .any(|o| o.item.shares_progress(target.item))
    {
        w.edit_city(id, |c| {
            if let Some(copy) = c
                .queue
                .iter_mut()
                .chain(&mut c.suspended)
                .find(|o| o.item.shares_progress(target.item))
            {
                copy.progress = target.progress;
                copy.fraction = target.fraction;
            }
        });
    } else {
        queue::suspend(w, id, target);
    }
    None
}
