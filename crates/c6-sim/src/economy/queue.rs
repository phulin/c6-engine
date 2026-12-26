//! Site reservations survive queue edits and city ownership changes.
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
    let hp = if rules.district(kind).defensible {
        100
    } else {
        0
    };
    world.set_improvement(plot, ImprovementKind::NONE);
    let id = world.insert_district(District {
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
    super::reassign_citizens(rules, world, city);
    id
}

pub(crate) fn place_order(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    order: ProductionOrder,
    append: bool,
) {
    if let ProductionItem::District { kind, plot } = order.item {
        reserve_district(rules, world, city, kind, plot);
    }
    world.edit_city(city, |c| {
        if append || c.queue.is_empty() {
            c.queue.push(order);
        } else if c.queue[0].item != order.item {
            c.queue[0] = order;
        }
    });
}

/// Interrupted construction resumes automatically after repairing the site.
pub(super) fn prioritize_repair(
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
