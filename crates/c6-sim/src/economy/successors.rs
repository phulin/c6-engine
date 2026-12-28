//! XP2 considers the immediate successor for training exclusions, but
//! follows the full unlocked chain for upgrades and invested production.
use super::{stockpile, trainable_unit_type};
use c6_core::UnitKind;
use c6_rules::CompiledRules;
use c6_state::{City, GameState, Player, PlayerKind, ProductionItem};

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
    Replaced { old_price: i32, admitted: bool },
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
    // UpdateUnitProgress prepends the target before assigning carryover.
    // Only work already invested in that target exempts it from reservation.
    let invested = city
        .queue
        .iter()
        .chain(&city.suspended)
        .any(|o| o.item.shares_progress(item) && o.has_progress());
    stockpile::remove_front(r, w, id);
    // UpdateUnitProgress ignores the result of prepending the successor.
    // Even when its rank fails the reservation, its type receives the
    // carryover and pays for positive progress. Keep the node through
    // accounting so invest can suspend it before checking completion.
    let admitted = invested || stockpile::reserve_front(r, w, id, item);
    w.edit_city(id, |c| {
        c.suspended.retain(|o| !o.item.shares_progress(item));
        for other in c
            .queue
            .iter_mut()
            .skip(1)
            .filter(|o| o.item.shares_progress(item))
        {
            other.progress = 0;
            other.fraction = 0;
        }
        c.queue[0].item = item;
        c.queue[0].cost = cost;
    });
    Progress::Replaced {
        old_price: order.cost,
        admitted,
    }
}
