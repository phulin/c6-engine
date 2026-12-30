//! District sites keep their initial price and invested production across queue edits.
use crate::WorldMut;
use crate::state::{ConstructionRequest, District, ProductionItem, ProductionOrder};
use c6_core::{CityId, DistrictId, DistrictKind, PlotId};
use c6_rules::CompiledRules;

/// BuildQueue::PreCreateDistrict runs on promotion to the front and
/// on an immediate purchase, even for a previously reserved site. Refresh
/// the player quote and workers while the district is still unfinished.
pub(super) fn start_district(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) {
    if w.state().board().district(plot).is_some() {
        let owner = w.state().cities().get(city).unwrap().owner;
        super::district_cost::refresh_type(rules, w, owner, kind);
        super::reassign_citizens(rules, w, city);
    } else {
        reserve_district(rules, w, city, kind, plot);
    }
}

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
    let hp = super::defenses::district_garrison(rules.district(kind));
    // Test the original improvement before clearing it. Returning to a
    // suspended site takes the existing-district path above.
    let mut ctx = crate::modifiers::EvalContext::for_city(owner, city);
    ctx.plot.id = Some(plot);
    ctx.city.production = Some(ProductionItem::District { kind, plot });
    let per_appeal = crate::modifiers::sum_i32(
        rules,
        world.state(),
        c6_rules::TargetKind::City,
        c6_rules::Channel::DistrictPlacementGoldPerAppeal,
        &ctx,
    );
    let outer = if hp > 0 {
        world.state().cities().get(city).unwrap().outer_max_hp
    } else {
        0
    };
    let id = world.insert_district(District {
        construction_cost,
        suspended_progress: 0,
        suspended_fraction: 0,
        repair_air_slots: 0,
        extra_regional_range: 0,
        extra_regional_production: 0,
        extra_regional_entertainment: 0,
        strikes_remaining: if outer > 0 {
            crate::combat::strikes::allowance(world.state(), city)
        } else {
            0
        },
        last_damage_turn: None,
        id: DistrictId::NONE,
        city,
        kind,
        plot,
        completed: false,
        pillaged: false,
        hp,
        max_hp: hp,
        outer_hp: outer,
        outer_max_hp: outer,
    });
    // SetDistrictType attaches the unfinished district before clearing
    // the old improvement. PreCreateDistrict then removes terrain.
    super::placement::clear_improvement(rules, world, plot);
    if per_appeal != 0 {
        let appeal = crate::progression::parks::appeal(rules, world.state(), plot);
        if appeal > 0 {
            world
                .player_mut(owner)
                .unwrap()
                .change_gold(i64::from(per_appeal) * i64::from(appeal) * 100);
        }
    }
    super::placement::clear_site(
        rules,
        world,
        owner,
        super::placement::feature_mask(
            rules,
            world.state().players().get(owner).unwrap(),
            rules.district(kind),
        ),
        plot,
    );
    super::district_cost::refresh_type(rules, world, owner, kind);
    super::reassign_citizens(rules, world, city);
    id
}

/// Manager::RemoveOnePerRiverDistrictFromCities. Another player's dam
/// may have started on the same river. Completion ends the race even
/// when that city's construction is suspended.
pub(super) fn finish_dam(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) {
    let Some(river) = w.state().board().floodplain(plot).map(|f| f.river) else {
        return;
    };
    let s = w.state();
    let rivals: Vec<_> = s
        .districts()
        .iter()
        .filter_map(|(_, d)| {
            (d.kind == kind
                && !d.completed
                && d.city != city
                && s.board()
                    .floodplain(d.plot)
                    .is_some_and(|f| f.river == river))
            .then_some(d.id)
        })
        .collect();
    for id in rivals {
        if let Some(d) = w.state().districts().get(id).copied() {
            if super::district_loss::by_type(r, w, d) {
                activate_front(r, w, d.city);
            }
            super::reassign_citizens(r, w, d.city);
        }
    }
}

fn site(world: &WorldMut<'_>, city: CityId, item: ProductionItem) -> Option<DistrictId> {
    let state = world.state();
    let d = match item {
        ProductionItem::District { kind, plot } => state
            .districts()
            .get(state.board().district(plot)?)
            .filter(|d| d.kind == kind)?,
        ProductionItem::RepairDistrict(id) => state.districts().get(id)?,
        _ => return None,
    };
    (d.city == city).then_some(d.id)
}

pub(crate) fn suspend(world: &mut WorldMut<'_>, city: CityId, order: ProductionOrder) {
    if let Some(id) = site(world, city, order.item)
        && world
            .state()
            .cities()
            .get(city)
            .unwrap()
            .zoning
            .contains(&id)
    {
        super::zoning::pause(world, id, order);
        return;
    }
    if !order.has_balance() {
        return;
    }
    if let Some(id) = site(world, city, order.item) {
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
    if order.has_balance() {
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
            (o.item.shares_progress(order.item) && o.has_balance()).then_some(i)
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
    order: ProductionOrder,
    append: bool,
) {
    place_request(rules, world, city, order, append, None)
}

pub(crate) fn place_request(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    mut order: ProductionOrder,
    append: bool,
    request: Option<ConstructionRequest>,
) {
    if !append
        && let Some(previous) = world
            .state()
            .cities()
            .get(city)
            .and_then(|c| c.active_order())
            .copied()
    {
        if previous.item == order.item
            && world
                .state()
                .cities()
                .get(city)
                .unwrap()
                .construction_requests
                .iter()
                .copied()
                .find(|req| req.matches(order.item))
                == request
        {
            return;
        }
        super::stockpile::remove_front(rules, world, city);
        suspend(world, city, previous);
    }
    if let Some(id) = site(world, city, order.item)
        && world
            .state()
            .districts()
            .get(id)
            .is_some_and(|d| d.suspended_progress != 0 || d.suspended_fraction != 0)
    {
        let s = world.state();
        let c = s.cities().get(city).unwrap();
        let d = s.districts().get(id).unwrap();
        if c.zoning.contains(&id) {
            order = super::zoning::quote(s, c, d.kind, order.item, d.construction_cost);
        } else {
            order.progress = d.suspended_progress;
            order.fraction = d.suspended_fraction;
        }
        world.edit_district(id, |d| {
            d.suspended_progress = 0;
            d.suspended_fraction = 0;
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
        c.construction_requests
            .retain(|req| !req.matches(order.item));
        if let Some(request) = request {
            c.construction_requests.push(request);
        }
        // Add clears the previous type before testing a new first order.
        // Editing an existing queue or popping its front preserves it.
        if c.queue.is_empty() {
            c.previous_production = None;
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

fn admit_front(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
) -> bool {
    use super::construction::{OrderCheck, check_item};
    if check_item(rules, w.state(), city, item, OrderCheck::Front).is_ok() {
        if item.unit().is_some()
            && w.state()
                .cities()
                .get(city)
                .and_then(|c| c.active_order())
                .is_some_and(|o| o.has_progress())
        {
            return true;
        }
        if super::stockpile::reserve_front(rules, w, city, item) {
            return true;
        }
        // Only a unit failing the resource test uses the raw queue pop.
        // Projects use JustPopFront even if the reservation just failed.
        if item.unit().is_some() {
            return false;
        }
    }
    super::stockpile::remove_front(rules, w, city);
    false
}

/// BuildQueue::DoNewFrontCheck. New district and wonder plans claim no
/// land until activation. The target, the city cap and the price can all
/// change before then. Removing a stale plan promotes the following order.
pub(crate) fn activate_front(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    while let Some(order) = w
        .state()
        .cities()
        .get(city)
        .and_then(|c| c.active_order())
        .copied()
    {
        let request = w
            .state()
            .cities()
            .get(city)
            .unwrap()
            .construction_requests
            .iter()
            .copied()
            .find(|req| req.matches(order.item));
        let mut order = order;
        if let Some(req) = request {
            let Ok(target) = super::construction_target(rules, w.state(), city, req) else {
                suspend(w, city, order);
                w.edit_city(city, |c| {
                    c.queue.remove(0);
                });
                continue;
            };
            if target != order.item {
                order.item = target;
                order.cost = super::city_production_cost_hundredths(
                    rules,
                    w.state(),
                    w.state().cities().get(city).unwrap(),
                    target,
                );
                w.edit_city(city, |c| c.queue[0] = order);
            }
        }
        resume_front(w, city, order);
        if let ProductionItem::Wonder { kind, plot } = order.item {
            use super::construction::{OrderCheck, check_item};
            if request.is_some()
                || check_item(rules, w.state(), city, order.item, OrderCheck::Front).is_ok()
            {
                // A blast erases the initial repair credit. PreCreateBuilding
                // can then start an internal district at the explicit target,
                // while CheckIfBuildingFinished repairs the original building.
                if let Some(ConstructionRequest::Wonder { plot: Some(q), .. }) = request
                    && w.state().board().wonder(plot) == Some(kind)
                    && w.state().board().wonder_repair_plot(kind).is_none()
                    && !w.state().board().wonder_repair_credit(kind)
                    && !w.state().cities().get(city).unwrap().queue[0].has_progress()
                {
                    super::wonder_construction::start(rules, w, city, kind, q);
                } else if w.state().board().wonder_site(plot).is_some()
                    || w.state().board().wonder(plot) == Some(kind)
                {
                    super::reassign_citizens(rules, w, city);
                } else {
                    super::wonder_construction::start(rules, w, city, kind, plot);
                }
                return;
            }
            // A blocked restart drops the node, not the plot or investment.
            // resume_front may just have moved progress into this node.
            let front = w.state().cities().get(city).unwrap().queue[0];
            suspend(w, city, front);
        } else if admit_front(rules, w, city, order.item) {
            match order.item {
                ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) => {
                    let plot = match request {
                        Some(ConstructionRequest::Building { plot, .. }) => Some(plot),
                        _ => None,
                    };
                    super::construction::buildings::place_at(rules, w, city, k, plot);
                }
                ProductionItem::District { kind, plot } => {
                    start_district(rules, w, city, kind, plot);
                }
                _ => {}
            }
            if let Some(id) = site(w, city, order.item)
                && super::zoning::tracked(rules, w.state().districts().get(id).unwrap().kind)
            {
                super::zoning::activate(rules, w, city, id);
                return;
            }
            // Waiting orders only carry quotes. Price the new front
            // after placement, using the locked district price if any.
            let c = w.state().cities().get(city).unwrap();
            let cost = super::city_production_cost_hundredths(rules, w.state(), c, order.item);
            if cost != order.cost {
                w.edit_city(city, |c| c.queue[0].cost = cost);
            }
            return;
        } else if let Some(front) = w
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
