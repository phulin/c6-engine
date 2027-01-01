//! District sites keep their initial price and invested production across queue edits.
use crate::WorldMut;
use crate::state::{ConstructionRequest, District, ProductionItem, ProductionOrder};
use c6_core::{CityId, DistrictId, DistrictKind, PlotId};

/// BuildQueue::PreCreateDistrict runs on promotion to the front and
/// on an immediate purchase, even for a previously reserved site. Refresh
/// the player quote and workers while the district is still unfinished.
pub(super) fn start_district(w: &mut WorldMut<'_>, city: CityId, kind: DistrictKind, plot: PlotId) {
    if w.state().board().district(plot).is_some() {
        let owner = w.state().cities().get(city).unwrap().owner;
        super::district_cost::refresh_type(w, owner, kind);
        super::reassign_citizens(w, city);
    } else {
        reserve_district(w, city, city, kind, plot);
    }
}

pub(super) fn reserve_district(
    world: &mut WorldMut<'_>,
    builder: CityId,
    city: CityId,
    kind: DistrictKind,
    plot: PlotId,
) -> DistrictId {
    let rules = world.rules();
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
        super::district_cost::refresh_all(world, owner);
    }
    let construction_cost = super::district_cost::price(world.state(), owner, kind, plot);
    let hp = super::defenses::district_garrison(rules.district(kind));
    // Test the original improvement before clearing it. Returning to a
    // suspended site takes the existing-district path above.
    let mut ctx = crate::modifiers::Evaluation::for_city(world.state(), city);
    ctx.plot = Some(plot);
    ctx = ctx.producing(ProductionItem::District { kind, plot });
    let per_appeal = ctx.sum_i32(
        c6_rules::TargetKind::City,
        c6_rules::Channel::DistrictPlacementGoldPerAppeal,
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
    super::placement::clear_improvement(world, plot);
    if per_appeal != 0 {
        let appeal = crate::progression::parks::appeal(world.state(), plot);
        if appeal > 0 {
            world.change_gold(owner, i64::from(per_appeal) * i64::from(appeal) * 100);
        }
    }
    super::placement::clear_site(
        world,
        owner,
        super::placement::feature_mask(
            rules,
            world.state().players().get(owner).unwrap(),
            rules.district(kind),
        ),
        plot,
    );
    super::district_cost::refresh_type(world, owner, kind);
    // PreCreateDistrict reallocates the queue owner, even when another
    // city hosts a connecting Canal for the Panama Canal wonder.
    super::reassign_citizens(world, builder);
    id
}

/// Manager::RemoveOnePerRiverDistrictFromCities. Another player's dam
/// may have started on the same river. Completion ends the race even
/// when that city's construction is suspended.
pub(super) fn finish_dam(w: &mut WorldMut<'_>, city: CityId, kind: DistrictKind, plot: PlotId) {
    let Some(river) = w.state().board().floodplain(plot).map(|f| f.river) else {
        return;
    };
    let s = w.state();
    let rivals: Vec<_> = s
        .players()
        .iter()
        .filter(|(_, p)| p.alive)
        .flat_map(|(_, p)| p.cities.iter().copied())
        .filter(|&other| other != city)
        .collect();
    for other in rivals {
        let s = w.state();
        let Some(id) = s.cities().get(other).and_then(|c| {
            c.districts.iter().copied().find(|&id| {
                s.districts().get(id).is_some_and(|d| {
                    d.kind == kind
                        && !d.completed
                        && s.board()
                            .floodplain(d.plot)
                            .is_some_and(|f| f.river == river)
                })
            })
        }) else {
            continue;
        };
        if let Some(d) = w.state().districts().get(id).copied() {
            if super::district_loss::by_type(w, d) {
                activate_front(w, d.city);
            }
            super::reassign_citizens(w, d.city);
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
        world.set_district_suspended(id, order.progress, order.fraction);
    } else {
        world.suspend_city_order(city, order);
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
    w.resume_city_front(city, saved, queued);
}

pub(crate) fn place_request(
    world: &mut WorldMut<'_>,
    city: CityId,
    mut order: ProductionOrder,
    placement: crate::state::QueuePlacement,
    request: Option<ConstructionRequest>,
) {
    use crate::state::QueuePlacement::*;
    let c = world.state().cities().get(city).unwrap();
    let len = c.queue.len();
    let (index, replace) = match placement {
        Exclusive => {
            let previous = c.queue.clone();
            if len != 0 {
                super::stockpile::remove_front(world, city);
                for old in previous {
                    suspend(world, city, old);
                }
                world.clear_city_queue(city);
            }
            (0, false)
        }
        Append => (len, false),
        Insert(i) => (i.min(len), false),
        Replace(i) => (i.min(len), i < len),
    };
    if replace {
        let previous = world.cities().get(city).unwrap().queue[index];
        if previous.item == order.item
            && world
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
        if index == 0 {
            super::stockpile::remove_front(world, city);
        }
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
        world.set_district_suspended(id, 0, 0);
    }
    world.prepare_city_order(city, order, request, index, replace);
    if index == 0 {
        activate_front(world, city);
    }
}

/// External project/site loss must not reactivate a surviving front.
/// Rechecking that same unit would charge another reservation.
pub(crate) fn retain_orders(
    w: &mut WorldMut<'_>,
    city: CityId,
    keep: impl Fn(&ProductionOrder) -> bool,
) -> bool {
    let c = w.state().cities().get(city).unwrap();
    let changed = c.active_order().is_some_and(|order| !keep(order));
    let queue = c.queue.iter().copied().filter(|o| keep(o)).collect();
    let suspended = c.suspended.iter().copied().filter(|o| keep(o)).collect();
    w.set_city_queue(city, queue);
    w.set_city_suspended_orders(city, suspended);
    changed
}

fn admit_front(w: &mut WorldMut<'_>, city: CityId, item: ProductionItem) -> bool {
    use super::construction::{OrderCheck, check_item};
    if check_item(w.state(), city, item, OrderCheck::Front).is_ok() {
        if item.unit().is_some()
            && w.state()
                .cities()
                .get(city)
                .and_then(|c| c.active_order())
                .is_some_and(|o| o.has_progress())
        {
            return true;
        }
        if super::stockpile::reserve_front(w, city, item) {
            return true;
        }
        // Only a unit failing the resource test uses the raw queue pop.
        // Projects use JustPopFront even if the reservation just failed.
        if item.unit().is_some() {
            return false;
        }
    }
    super::stockpile::remove_front(w, city);
    false
}

/// BuildQueue::DoNewFrontCheck. New district and wonder plans claim no
/// land until activation. The target, the city cap and the price can all
/// change before then. Removing a stale plan promotes the following order.
pub(crate) fn activate_front(w: &mut WorldMut<'_>, city: CityId) {
    let rules = w.rules();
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
            let Ok(target) = super::construction_target(w.state(), city, req) else {
                suspend(w, city, order);
                w.remove_city_order(city, 0);
                continue;
            };
            if target != order.item {
                order.item = target;
                order.cost = super::city_production_cost_hundredths(
                    w.state(),
                    w.state().cities().get(city).unwrap(),
                    target,
                );
                w.set_city_order(city, 0, order);
            }
        }
        resume_front(w, city, order);
        if let ProductionItem::Wonder { kind, plot } = order.item {
            use super::construction::{OrderCheck, check_item};
            if request.is_some()
                || check_item(w.state(), city, order.item, OrderCheck::Front).is_ok()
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
                    super::wonder_construction::start(w, city, kind, q);
                } else if w.state().board().wonder_site(plot).is_some()
                    || w.state().board().wonder(plot) == Some(kind)
                {
                    super::reassign_citizens(w, city);
                } else {
                    super::wonder_construction::start(w, city, kind, plot);
                }
                return;
            }
            // A blocked restart drops the node, not the plot or investment.
            // resume_front may just have moved progress into this node.
            let front = w.state().cities().get(city).unwrap().queue[0];
            suspend(w, city, front);
        } else if admit_front(w, city, order.item) {
            match order.item {
                ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) => {
                    let plot = match request {
                        Some(ConstructionRequest::Building { plot, .. }) => Some(plot),
                        _ => None,
                    };
                    super::construction::buildings::place_at(w, city, k, plot);
                }
                ProductionItem::District { kind, plot } => {
                    start_district(w, city, kind, plot);
                }
                ProductionItem::RepairDistrict(id) => {
                    let d = w.state().districts().get(id).unwrap();
                    start_district(w, city, d.kind, d.plot);
                }
                _ => {}
            }
            if let Some(id) = site(w, city, order.item)
                && super::zoning::tracked(rules, w.state().districts().get(id).unwrap().kind)
            {
                super::zoning::activate(w, city, id);
                return;
            }
            // Waiting orders only carry quotes. Price the new front
            // after placement, using the locked district price if any.
            let c = w.state().cities().get(city).unwrap();
            let cost = super::city_production_cost_hundredths(w.state(), c, order.item);
            if cost != order.cost {
                w.set_city_order_cost(city, 0, cost);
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
        w.remove_city_order(city, 0);
    }
}

/// Interrupted construction resumes automatically after repairing the site.
pub(crate) fn prioritize_repair(world: &mut WorldMut<'_>, city: CityId, id: DistrictId) {
    let d = world.state().districts().get(id).unwrap();
    let c = world.state().cities().get(city).unwrap();
    let construction = ProductionItem::District {
        kind: d.kind,
        plot: d.plot,
    };
    if let Some(index) = c.queue.iter().position(|o| o.item == construction) {
        let item = ProductionItem::RepairDistrict(id);
        let cost = super::production_cost_hundredths(world.state(), c.owner, item);
        world.insert_city_order(
            city,
            index,
            ProductionOrder {
                item,
                cost,
                progress: 0,
                fraction: 0,
            },
        );
    }
}
