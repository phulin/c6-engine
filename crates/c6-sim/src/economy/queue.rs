//! District sites keep their initial price and invested production across queue edits.
use c6_core::{CityId, DistrictId, DistrictKind, ImprovementKind, PlotId};
use c6_rules::CompiledRules;
use c6_state::{District, ProductionItem, ProductionOrder, WorldMut};

pub(super) fn reserve_district(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) -> DistrictId {
    if let Some(id) = world.state().board().district(plot) {
        return id;
    }
    let owner = world
        .state()
        .cities()
        .get(city)
        .expect("district city")
        .owner;
    if world
        .state()
        .players()
        .get(owner)
        .is_some_and(|p| p.district_discounts.is_none())
    {
        super::district_cost::refresh_all(rules, world, owner);
    }
    let construction_cost = super::district_cost::price(rules, world.state(), owner, kind, plot);
    let hp = if rules.district(kind).defensible {
        100
    } else {
        0
    };
    super::placement::clear_site(
        rules,
        world,
        owner,
        super::placement::feature_mask(rules.district(kind)),
        plot,
    );
    world.set_improvement(plot, ImprovementKind::NONE);
    let id = world.insert_district(District {
        construction_cost,
        suspended_progress: 0,
        suspended_fraction: 0,
        extra_regional_range: 0,
        extra_regional_production: 0,
        extra_regional_entertainment: 0,
        last_strike_turn: None,
        last_damage_turn: None,
        id: DistrictId::NONE,
        city,
        kind,
        plot,
        completed: false,
        pillaged: false,
        hp,
        max_hp: hp,
        outer_hp: 0,
        outer_max_hp: 0,
    });
    super::district_cost::refresh_type(rules, world, owner, kind);
    super::reassign_citizens(rules, world, city);
    id
}

fn site(world: &WorldMut<'_>, item: ProductionItem) -> Option<DistrictId> {
    match item {
        ProductionItem::District { plot, .. } => world.state().board().district(plot),
        ProductionItem::RepairDistrict(id) => Some(id),
        _ => None,
    }
}

pub(crate) fn suspend(world: &mut WorldMut<'_>, city: CityId, order: ProductionOrder) {
    if !order.has_progress() {
        return;
    }
    if let Some(id) = site(world, order.item) {
        world.edit_district(id, |d| {
            d.suspended_progress = order.progress;
            d.suspended_fraction = order.fraction;
        });
    } else {
        world.edit_city(city, |c| {
            debug_assert!(
                !c.suspended
                    .iter()
                    .any(|o| o.item.shares_progress(order.item))
            );
            c.suspended.push(order);
        });
    }
}

// XP2 has a single progress account for a unit or project type even when
// the queue contains several copies. The front copy owns the invested work.
fn resume_front(w: &mut WorldMut<'_>, city: CityId, order: ProductionOrder) {
    if order.has_progress() {
        return;
    }
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let saved = c
        .suspended
        .iter()
        .position(|o| o.item.shares_progress(order.item));
    let queued =
        c.queue.iter().enumerate().skip(1).find_map(|(i, o)| {
            (o.item.shares_progress(order.item) && o.has_progress()).then_some(i)
        });
    if saved.is_none() && queued.is_none() {
        return;
    }
    w.edit_city(city, |c| {
        let pending = if let Some(i) = saved {
            c.suspended.swap_remove(i)
        } else if let Some(i) = queued {
            let pending = c.queue[i];
            c.queue[i].progress = 0;
            c.queue[i].fraction = 0;
            pending
        } else {
            return;
        };
        c.queue[0].progress = pending.progress;
        c.queue[0].fraction = pending.fraction;
    });
}

pub(crate) fn place_order(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    mut order: ProductionOrder,
    append: bool,
) {
    if !append
        && let Some(previous) = world
            .state()
            .cities()
            .get(city)
            .and_then(|c| c.active_order())
            .copied()
    {
        if previous.item == order.item {
            return;
        }
        suspend(world, city, previous);
    }
    if let ProductionItem::District { kind, plot } = order.item {
        reserve_district(rules, world, city, kind, plot);
    }
    if let Some(id) = site(world, order.item)
        && world
            .state()
            .districts()
            .get(id)
            .is_some_and(|d| d.suspended_progress != 0 || d.suspended_fraction != 0)
    {
        world.edit_district(id, |d| {
            order.progress = std::mem::take(&mut d.suspended_progress);
            order.fraction = std::mem::take(&mut d.suspended_fraction);
        });
    }
    world.edit_city(city, |c| {
        if let Some(i) = c
            .suspended
            .iter()
            .position(|o| o.item.shares_progress(order.item))
        {
            let saved = c.suspended.swap_remove(i);
            order.progress = saved.progress;
            order.fraction = saved.fraction;
        }
        if append || c.queue.is_empty() {
            c.queue.push(order);
        } else {
            c.queue[0] = order;
        }
    });
    if !append
        || world
            .state()
            .cities()
            .get(city)
            .is_some_and(|c| c.queue.len() == 1)
    {
        activate_front(rules, world, city);
    }
}

/// External project/site loss must not reactivate a surviving front.
/// Rechecking that same unit would charge another reservation.
pub(crate) fn retain_orders(
    w: &mut WorldMut<'_>,
    city: CityId,
    keep: impl Fn(&ProductionOrder) -> bool,
) -> bool {
    let mut changed = false;
    w.edit_city(city, |c| {
        changed = c.active_order().is_some_and(|order| !keep(order));
        c.queue.retain(&keep);
        c.suspended.retain(keep);
    });
    changed
}

/// Queued wonders claim no land until they reach the front. A different
/// order can occupy their target in the meantime.
pub(crate) fn activate_front(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    while let Some(order) = w
        .state()
        .cities()
        .get(city)
        .and_then(|c| c.active_order())
        .copied()
    {
        resume_front(w, city, order);
        if matches!(
            order.item,
            ProductionItem::Unit(_)
                | ProductionItem::Formation { .. }
                | ProductionItem::Project(_)
                | ProductionItem::Building(_)
                | ProductionItem::RepairBuilding(_)
        ) {
            if super::construction::check_item(
                rules,
                w.state(),
                city,
                order.item,
                super::construction::OrderCheck::Front,
            )
            .is_ok()
                && super::stockpile::reserve_unit_front(rules, w, city)
            {
                if let ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) = order.item
                {
                    super::construction::buildings::place(rules, w, city, k);
                }
                return;
            }
            if let Some(front) = w
                .state()
                .cities()
                .get(city)
                .and_then(|c| c.active_order())
                .copied()
            {
                suspend(w, city, front);
            }
            w.edit_city(city, |c| {
                c.queue.remove(0);
            });
            continue;
        }
        let ProductionItem::Wonder { kind, plot } = order.item else {
            return;
        };
        if w.state()
            .board()
            .wonder_site(plot)
            .is_some_and(|site| site.kind == kind && site.city == city)
        {
            return;
        }
        if super::can_produce(rules, w.state(), city, order.item).is_ok() {
            super::wonder_construction::start(rules, w, city, kind, plot);
            return;
        }
        w.edit_city(city, |c| {
            c.queue.remove(0);
        });
    }
}

/// Interrupted construction resumes automatically after repairing the site.
pub(crate) fn prioritize_repair(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    id: DistrictId,
) {
    let d = world.state().districts().get(id).unwrap();
    let c = world.state().cities().get(city).unwrap();
    let construction = ProductionItem::District {
        kind: d.kind,
        plot: d.plot,
    };
    if let Some(index) = c.queue.iter().position(|o| o.item == construction) {
        let item = ProductionItem::RepairDistrict(id);
        let cost = super::production_cost_hundredths(rules, world.state(), c.owner, item);
        world.edit_city(city, |c| {
            c.queue.insert(
                index,
                ProductionOrder {
                    item,
                    cost,
                    progress: 0,
                    fraction: 0,
                },
            )
        });
    }
}
