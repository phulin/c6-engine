//! City production queues, suspended orders, and overflow.
use super::{CityId, DistrictId, WorldMut};
use crate::state::ProductionOrder;

impl WorldMut<'_> {
    // Replacing or removing items can orphan construction requests.
    pub(super) fn queue_items_changed(&mut self, id: CityId) {
        self.prune_construction_requests(id);
        self.state.queue_changed(id);
    }

    // Cost and progress edits leave the queued items intact.
    fn update_order_progress(
        &mut self,
        id: CityId,
        index: usize,
        update: impl FnOnce(&mut ProductionOrder),
    ) {
        self.update_city(id, |city| {
            if let Some(order) = city.queue.get_mut(index) {
                update(order);
            }
        });
    }

    pub fn set_city_production_overflow(&mut self, id: CityId, stored: i32, fraction: u8) {
        self.update_city(id, |city| {
            city.production_overflow = stored;
            city.overflow_fraction = fraction;
        });
    }

    pub fn clear_city_queue(&mut self, id: CityId) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue.clear();
            city.construction_requests.clear();
        }
        self.state.queue_changed(id);
    }

    pub fn remove_city_order(&mut self, id: CityId, index: usize) -> Option<ProductionOrder> {
        let removed = self
            .state
            .cities
            .get_mut(id)
            .and_then(|city| (index < city.queue.len()).then(|| city.queue.remove(index)));
        if removed.is_some() {
            self.queue_items_changed(id);
        }
        removed
    }

    pub fn insert_city_order(&mut self, id: CityId, index: usize, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue.insert(index.min(city.queue.len()), order);
        }
        self.state.queue_changed(id);
    }

    pub fn set_city_order(&mut self, id: CityId, index: usize, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id)
            && let Some(slot) = city.queue.get_mut(index)
        {
            *slot = order;
        }
        self.queue_items_changed(id);
    }

    pub fn set_city_order_progress(
        &mut self,
        id: CityId,
        index: usize,
        progress: i32,
        fraction: u8,
    ) {
        self.update_order_progress(id, index, |order| {
            order.progress = progress;
            order.fraction = fraction;
        });
    }

    pub fn set_city_order_cost(&mut self, id: CityId, index: usize, cost: i32) {
        self.update_order_progress(id, index, |order| order.cost = cost);
    }

    pub fn set_city_queue(&mut self, id: CityId, queue: Vec<ProductionOrder>) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue = queue;
        }
        self.queue_items_changed(id);
    }

    pub fn set_city_suspended_orders(&mut self, id: CityId, orders: Vec<ProductionOrder>) {
        self.update_city(id, |city| city.suspended = orders);
    }

    pub fn set_city_order_progress_only(&mut self, id: CityId, index: usize, progress: i32) {
        self.update_order_progress(id, index, |o| o.progress = progress);
    }

    pub fn set_city_order_fraction(&mut self, id: CityId, index: usize, fraction: u8) {
        self.update_order_progress(id, index, |o| o.fraction = fraction);
    }

    pub fn set_city_order_item(
        &mut self,
        id: CityId,
        index: usize,
        item: crate::state::ProductionItem,
    ) {
        if let Some(c) = self.state.cities.get_mut(id)
            && let Some(o) = c.queue.get_mut(index)
        {
            o.item = item;
        }
        self.queue_items_changed(id);
    }

    pub fn set_city_order_near_complete(&mut self, id: CityId, remaining: i32) {
        self.update_order_progress(id, 0, |order| {
            order.progress = order.cost.saturating_sub(remaining);
        });
    }

    pub(crate) fn reorder_city_queue(&mut self, id: CityId, from: usize, to: usize, swap: bool) {
        let queue = &mut self.state.cities.get_mut(id).unwrap().queue;
        if swap {
            queue.swap(from, to);
        } else {
            let order = queue.remove(from);
            queue.insert(to, order);
        }
        self.state.queue_changed(id);
    }

    pub fn suspend_city_order(&mut self, id: CityId, order: ProductionOrder) {
        self.update_city(id, |c| {
            debug_assert!(
                !c.suspended
                    .iter()
                    .any(|o| o.item.shares_progress(order.item))
            );
            c.suspended.push(order);
        });
    }

    pub fn resume_city_front(&mut self, id: CityId, saved: Option<usize>, queued: Option<usize>) {
        self.update_city(id, |c| {
            let pending = if let Some(i) = saved {
                Some(c.suspended.swap_remove(i))
            } else if let Some(i) = queued {
                let pending = c.queue[i];
                c.queue[i].progress = 0;
                c.queue[i].fraction = 0;
                Some(pending)
            } else {
                None
            };
            if let Some(pending) = pending {
                c.queue[0].progress = pending.progress;
                c.queue[0].fraction = pending.fraction;
            }
        });
    }

    pub fn prepare_city_order(
        &mut self,
        id: CityId,
        mut order: ProductionOrder,
        request: Option<crate::state::ConstructionRequest>,
        index: usize,
        replace: bool,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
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
            if c.queue.is_empty() {
                c.previous_production = None;
            }
            if replace {
                c.queue[index] = order;
            } else {
                c.queue.insert(index, order);
            }
        }
        self.queue_items_changed(id);
    }

    pub fn credit_city_order_overflow(&mut self, id: CityId, progress: i32, fraction: u8) {
        self.update_city(id, |c| {
            let fraction = c.overflow_fraction + fraction;
            c.production_overflow = c
                .production_overflow
                .saturating_add(progress)
                .saturating_add(i32::from(fraction / 64));
            c.overflow_fraction = fraction % 64;
        });
    }

    pub fn clear_city_zoning_site(
        &mut self,
        id: CityId,
        district: DistrictId,
        queued: Option<usize>,
    ) {
        self.update_city(id, |c| {
            c.zoning.retain(|&i| i != district);
            if let Some(i) = queued {
                c.queue[i].progress = 0;
                c.queue[i].fraction = 0;
            }
        });
    }

    pub fn activate_city_zoning_order(
        &mut self,
        id: CityId,
        district: DistrictId,
        order: ProductionOrder,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.zoning.push(district);
            c.queue[0] = order;
        }
        self.state.queue_changed(id);
    }

    pub fn set_city_suspended_order_cost(&mut self, id: CityId, index: usize, cost: i32) {
        self.update_city(id, |c| c.suspended[index].cost = cost);
    }

    pub fn remove_city_orders_for_purchase(
        &mut self,
        id: CityId,
        item: crate::state::ProductionItem,
        interrupted: bool,
    ) -> bool {
        let changed = if let Some(c) = self.state.cities.get_mut(id) {
            let advance = interrupted || c.active_order().is_some_and(|o| o.item == item);
            if interrupted && !c.queue.is_empty() {
                c.queue.remove(0);
            }
            c.queue.retain(|o| o.item != item);
            c.suspended.retain(|o| o.item != item);
            advance
        } else {
            false
        };
        self.queue_items_changed(id);
        changed
    }

    pub fn prepend_city_order(&mut self, id: CityId, order: ProductionOrder) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if c.queue.is_empty() {
                c.previous_production = None;
            }
            c.queue.insert(0, order);
        }
        self.state.queue_changed(id);
    }

    pub fn transfer_city_order_progress(&mut self, id: CityId, source: ProductionOrder) {
        self.update_city(id, |c| {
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

    pub fn set_city_progress_for_item(
        &mut self,
        id: CityId,
        item: crate::state::ProductionItem,
        progress: i32,
        fraction: u8,
    ) {
        self.update_city(id, |c| {
            if let Some(copy) = c
                .queue
                .iter_mut()
                .chain(&mut c.suspended)
                .find(|o| o.item.shares_progress(item))
            {
                copy.progress = progress;
                copy.fraction = fraction;
            }
        });
    }

    pub fn finish_city_district_order(
        &mut self,
        id: CityId,
        previous: Option<crate::state::PreviousProduction>,
        overflow: (i32, u8),
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if !c.queue.is_empty() {
                c.queue.remove(0);
            }
            c.previous_production = previous;
            c.production_overflow = overflow.0;
            c.overflow_fraction = overflow.1;
        }
        self.queue_items_changed(id);
    }

    pub fn clear_city_production_overflow(&mut self, id: CityId) {
        self.set_city_production_overflow(id, 0, 0);
    }

    pub fn add_city_production_overflow(&mut self, id: CityId, amount: i64) {
        self.update_city(id, |c| {
            let (whole, fraction) = c6_core::Precise(
                c6_core::Precise::from_parts(c.production_overflow, c.overflow_fraction).0 + amount,
            )
            .clamped_parts(0);
            c.production_overflow = whole;
            c.overflow_fraction = fraction;
        });
    }

    pub fn settle_city_production_credit(
        &mut self,
        id: CityId,
        conversion: Option<(c6_rules::ProjectYield, i32)>,
        zoning: bool,
        carry: (i32, u8),
        previous: Option<Option<crate::state::PreviousProduction>>,
        cost: i32,
        progress: i64,
        repair: bool,
    ) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if let Some((kind, amount)) = conversion {
                let slot = &mut c.project_yields_q8[kind as usize];
                *slot = slot.saturating_add(amount);
            }
            c.production_overflow = if zoning { 0 } else { carry.0 };
            c.overflow_fraction = if zoning { 0 } else { carry.1 };
            if let Some(previous) = previous {
                c.previous_production = previous;
                if !c.queue.is_empty() {
                    c.queue.remove(0);
                }
            } else if let Some(order) = c.queue.first_mut() {
                order.cost = cost;
                let (whole, fraction) = if repair {
                    (0, 0)
                } else {
                    c6_core::Precise(progress).clamped_parts(i32::MIN)
                };
                order.progress = whole;
                order.fraction = fraction;
            }
        }
        if previous.is_some() {
            self.queue_items_changed(id);
        } else {
            if conversion.is_some() {
                self.state.refresh_output(id);
            }
            self.state.touch_city(id);
        }
    }

    pub fn pop_city_order_and_clear_overflow(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            if !c.queue.is_empty() {
                c.queue.remove(0);
            }
            c.production_overflow = 0;
            c.overflow_fraction = 0;
        }
        self.queue_items_changed(id);
    }

    pub fn add_city_production_salvage(&mut self, id: CityId, amount: i32) {
        self.update_city(id, |c| {
            c.production_salvage = c.production_salvage.saturating_add(amount)
        });
    }

    pub fn apply_city_production_salvage(&mut self, id: CityId) {
        self.set_city_project_yields_q8(id, [0; 4]);
        self.update_city(id, |c| {
            c.production_overflow = c
                .production_overflow
                .saturating_add(std::mem::take(&mut c.production_salvage));
        });
    }

    pub(super) fn prune_construction_requests(&mut self, id: CityId) {
        if let Some(c) = self.state.cities.get_mut(id) {
            c.construction_requests
                .retain(|req| c.queue.iter().any(|o| req.matches(o.item)));
        }
    }

    pub fn append_city_order(&mut self, id: CityId, order: ProductionOrder) {
        if let Some(city) = self.state.cities.get_mut(id) {
            city.queue.push(order);
        }
        self.state.queue_changed(id);
    }

    pub fn set_city_production_overflow_stored(&mut self, id: CityId, stored: i32) {
        self.update_city(id, |city| city.production_overflow = stored);
    }

    pub fn append_city_suspended_order(&mut self, id: CityId, order: ProductionOrder) {
        self.update_city(id, |city| {
            city.suspended.push(order);
        });
    }
}
