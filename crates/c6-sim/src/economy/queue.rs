//! District sites keep their initial price and invested production across queue edits.
use c6_core::{CityId, DistrictId, DistrictKind, ImprovementKind, PlotId, WonderKind};
use c6_rules::CompiledRules;
use c6_state::{District, ProductionItem, ProductionOrder, WorldMut};

pub(super) fn reserve_district(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) -> DistrictId {
    reserve_site(rules, world, city, kind, plot, None)
}

pub(super) fn reserve_site(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
    wonder: Option<WonderKind>,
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
    let construction_cost = match wonder {
        Some(w) if rules.district(kind).internal_only => rules.wonder(w).cost,
        _ => super::district_cost::price(rules, world.state(), owner, kind, plot),
    };
    let hp = if rules.district(kind).defensible {
        100
    } else {
        0
    };
    super::placement::clear_site(
        rules,
        world,
        owner,
        match wonder {
            Some(w) if rules.district(kind).internal_only => rules.wonder(w).feature_mask,
            _ => super::placement::feature_mask(rules.district(kind)),
        },
        plot,
    );
    world.set_improvement(plot, ImprovementKind::NONE);
    let id = world.insert_district(District {
        construction_cost,
        wonder,
        suspended_progress: 0,
        last_strike_turn: None,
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
        ProductionItem::Wonder { plot, kind } => {
            world.state().board().district(plot).filter(|&id| {
                world
                    .state()
                    .districts()
                    .get(id)
                    .is_some_and(|d| d.wonder == Some(kind))
            })
        }
        ProductionItem::RepairDistrict(id) => Some(id),
        _ => None,
    }
}

pub(crate) fn suspend(world: &mut WorldMut<'_>, order: ProductionOrder) {
    if let Some(id) = site(world, order.item)
        && order.progress > 0
    {
        world.edit_district(id, |d| d.suspended_progress = order.progress);
    }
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
        suspend(world, previous);
    }
    if let ProductionItem::District { kind, plot } = order.item {
        reserve_district(rules, world, city, kind, plot);
    }
    if let Some(id) = site(world, order.item)
        && world
            .state()
            .districts()
            .get(id)
            .is_some_and(|d| d.suspended_progress != 0)
    {
        world.edit_district(id, |d| {
            order.progress = std::mem::take(&mut d.suspended_progress)
        });
    }
    world.edit_city(city, |c| {
        if append || c.queue.is_empty() {
            c.queue.push(order);
        } else {
            c.queue[0] = order;
        }
    });
    if matches!(order.item, ProductionItem::Wonder { .. }) {
        activate_front(rules, world, city);
    }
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
        let ProductionItem::Wonder { kind, plot } = order.item else {
            return;
        };
        if site(w, order.item)
            .and_then(|id| w.state().districts().get(id))
            .is_some_and(|d| rules.district(d.kind).internal_only && d.city == city)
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
                },
            )
        });
    }
}
