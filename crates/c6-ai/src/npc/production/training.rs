//! One submitted request is shared by Economic and all CityBuild receivers.
//! Their references survive changes of turn, roster order and city ownership.
use super::*;
use crate::npc::{MinorSeat, NpcOperation};
use c6_core::UnitId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Request {
    pub(in crate::npc) slot: usize,
    // Each of the approach and final airstrike nodes owns a contract.
    pub(in crate::npc) airstrike: Option<bool>,
    pub(in crate::npc) kind: UnitKind,
    pub(in crate::npc) bid: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Source {
    Assault(Request),
    Order(CityId),
    District(CityId),
    Worker(CityId, PlotId),
    Railroad,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Receipt {
    pub(super) source: Source,
    pub(super) item: ProductionItem,
    pub(super) value: i32,
    pub(super) cities: Vec<CityId>,
    pub(super) working: Option<CityId>,
    after: Option<UnitId>,
}

fn validates(
    v: &PlayerView<'_>,
    c: &City,
    item: ProductionItem,
    source: Source,
    defensive: bool,
    submitting: bool,
) -> bool {
    use ProductionItem::*;
    match item {
        Unit(k) => {
            let d = v.rules().unit(k);
            if submitting
                && d.melee == 0
                && c.active_order().is_some_and(|o| o.item.unit() == Some(k))
            {
                return false;
            }
            if defensive && (d.melee == 0 || d.bombard > 0 || d.promotion_class == UnitClass::Recon)
            {
                return false;
            }
            if matches!(source, Source::Assault(_))
                && !v.production_turns(c.id, item).is_some_and(|t| t <= 10)
            {
                return false;
            }
            if d.domain == c6_rules::Domain::Sea
                && !v.coastal_city(c.id)
                && !c
                    .districts
                    .iter()
                    .filter_map(|&id| v.own_district(id))
                    .any(|site| {
                        site.completed
                            && v.rules().district(site.kind).role == DistrictRole::Harbor
                            && v.remembered_plot(site.plot)
                                .is_some_and(|p| p.feature != c6_rules::Feature::Lake)
                    })
            {
                return false;
            }
        }
        Building(k) | RepairBuilding(k) if defensive => {
            let b = v.rules().building(k);
            if b.defense == 0 && b.outer_defense_hp == 0 {
                return false;
            }
        }
        District { kind, .. } if defensive && !v.rules().district(kind).defensible => return false,
        RepairDistrict(id)
            if defensive
                && !v
                    .own_district(id)
                    .is_some_and(|d| v.rules().district(d.kind).defensible) =>
        {
            return false;
        }
        _ => {}
    }
    v.production_cost(c.id, item).is_some()
}

impl Contracts {
    pub(in crate::npc) fn wants_bomber(&self, slot: usize, approaching: bool) -> bool {
        !self.receipts.iter().any(|r| matches!(r.source, Source::Assault(a) if a.slot == slot && a.airstrike == Some(approaching)) && (r.working.is_some() || !r.cities.is_empty()))
    }

    pub(in crate::npc) fn working(&self, slot: usize, kind: UnitKind) -> bool {
        self.receipts.iter().any(|r| {
            r.working.is_some()
                && matches!(r.source,Source::Assault(a) if a.slot==slot && a.kind==kind)
        })
    }

    pub(in crate::npc) fn worker_origin(&self, city: CityId) -> Option<CityId> {
        self.receipts.iter().find_map(|r| match r.source {
            Source::Worker(c, _) if c == city => r.working,
            _ => None,
        })
    }

    pub(super) fn remember_build(&mut self, city: CityId, value: i32) {
        self.build_values.retain(|&(id, _)| id != city);
        self.build_values.push((city, value));
    }

    pub(super) fn receive(
        &mut self,
        v: &PlayerView<'_>,
        reviews: &crate::npc::homeland::Reviews,
        source: Source,
        item: ProductionItem,
        value: i32,
    ) {
        if self
            .receipts
            .iter()
            .any(|r| r.source == source && r.item == item)
        {
            return;
        }
        self.receipts.retain(|r| r.source != source);
        let mut cities = Vec::new();
        for (id, c) in v.cities_in_slot_order() {
            if matches!(source,Source::Order(required)|Source::District(required) if id!=required) {
                continue;
            }
            let defensive = reviews.get(c).is_some_and(|r| r.defensive(c));
            if !validates(v, c, item, source, defensive, true) {
                continue;
            }
            cities.push(id);
            // ReceiveContract compares the original whole-point trigger,
            // before any city's Update can raise the shared present value.
            let last = self
                .build_values
                .iter()
                .find(|&&(city, _)| city == id)
                .map_or(0, |&(_, score)| score);
            if !c.queue.is_empty()
                && v.turn() <= c.founded_turn.saturating_add(1)
                && value > last
                && !self.clear.iter().any(|(city, _)| *city == id)
            {
                self.clear
                    .push((id, c.queue.iter().map(|o| o.item).collect()));
            }
        }
        self.receipts.push(Receipt {
            source,
            item,
            value,
            cities,
            working: None,
            after: None,
        });
    }

    // Reserve Plot is evaluated in controller slot order, which can differ
    // from trigger creation order after temporary slots are reused.
    fn claim_site(&mut self, v: &PlayerView<'_>, event: Event) {
        let city = event.city();
        let Some(index) = self
            .districts
            .iter()
            .position(|g| g.city == city && g.reservation == Reservation::Pending)
        else {
            return;
        };
        let district = self.districts[index];
        self.districts[index].reservation = Reservation::Held;
        let Some((plot, value)) = self
            .reservation(v, city)
            .filter(|(plot, _)| *plot == district.plot)
        else {
            return;
        };
        if event == Event::Worker(city) && !replaces(district.value, value) {
            // District fails its first reservation.
            self.districts.remove(index);
        } else if event == Event::District(city) && replaces(value, district.value) {
            self.districts[index].reservation = Reservation::Displaced;
        } else {
            self.workers.retain(|g| g.city != city);
            self.retire(Source::Worker(city, plot));
        }
    }

    pub(in crate::npc) fn receive_event(
        &mut self,
        v: &PlayerView<'_>,
        reviews: &crate::npc::homeland::Reviews,
        event: Event,
    ) {
        if matches!(event, Event::Worker(_) | Event::District(_)) {
            self.claim_site(v, event);
        }
        match event {
            Event::Attack(..) => unreachable!("handled by the city attack node"),
            Event::Order(city) => {
                if let Some((item, value)) = self.accepted(city) {
                    self.receive(v, reviews, Source::Order(city), item, value);
                }
            }
            Event::District(city) => {
                if let Some(&goal) = self
                    .districts
                    .iter()
                    .find(|g| g.city == city && g.stage == Stage::Build)
                {
                    self.receive(
                        v,
                        reviews,
                        Source::District(city),
                        goal.item(v),
                        goal.value / 256 * 256,
                    );
                }
            }
            Event::Worker(city) => {
                if let Some((builder, value)) = self.builder_request(v, city)
                    && let Some((plot, _)) = self.reservation(v, city)
                {
                    self.receive(
                        v,
                        reviews,
                        Source::Worker(city, plot),
                        ProductionItem::Unit(builder),
                        value / 256 * 256,
                    );
                }
            }
        }
    }

    pub(in crate::npc) fn next_clear(&mut self, v: &PlayerView<'_>) -> Option<CityOrder> {
        // A suspended Clear owns only the original orders. Never cancel
        // a replacement if a reaction rebuilt the queue between commands.
        while let Some((id, remaining)) = self.clear.first_mut() {
            let city = *id;
            if !remaining.is_empty()
                && v.own_city(city)
                    .is_some_and(|c| c.queue.iter().map(|o| o.item).eq(remaining.iter().copied()))
            {
                remaining.pop();
                return Some(CityOrder::CancelProduction {
                    city,
                    index: remaining.len(),
                });
            }
            self.clear.remove(0);
        }
        None
    }

    pub(super) fn choose_contract(
        &mut self,
        v: &PlayerView<'_>,
        c: &City,
        eval: &Evaluation<'_>,
        buildings: &BuildingBids,
    ) -> Option<(usize, i32, ProductionItem)> {
        let mut best = None;
        for index in 0..self.receipts.len() {
            let r = &mut self.receipts[index];
            if r.working.is_some() || !r.cities.contains(&c.id) {
                continue;
            }
            if !validates(v, c, r.item, r.source, eval.military.defensive, false) {
                // QueueNextBuild releases this city's handle permanently.
                r.cities.retain(|&id| id != c.id);
                continue;
            }
            let score = match r.source {
                Source::Assault(a) => eval.assault_bid(a.kind, r.value),
                Source::Order(city) => self.order_request(v, city, eval, buildings).map(|x| x.0),
                Source::District(city) => {
                    self.district_request(v, city, eval, buildings).map(|x| x.0)
                }
                Source::Worker(_, _) | Source::Railroad => Some(r.value),
            };
            let Some(score) = score else { continue };
            let r = &mut self.receipts[index];
            r.value = r.value.max(score);
            if best.is_none_or(|(_, old, _)| r.value > old) {
                best = Some((index, r.value, r.item));
            }
        }
        best
    }

    pub(super) fn begin(&mut self, v: &PlayerView<'_>, city: CityId, index: usize) {
        let r = &mut self.receipts[index];
        r.working = Some(city);
        r.after = v.player().training_reports.last().map(|r| r.2);
        if let Source::Order(_) = r.source {
            let item = r.item;
            self.started(city, item);
        }
    }

    pub(super) fn retire(&mut self, source: Source) {
        self.receipts.retain(|r| r.source != source);
        match source {
            Source::Assault(a) => self.assaults.retain(|&r| r != a),
            Source::Order(city) => self.orders.retain(|g| g.city != city),
            Source::District(city) => self.districts.retain(|g| g.city != city),
            Source::Worker(..) | Source::Railroad => {}
        }
    }

    pub(super) fn review_work(
        &mut self,
        v: &PlayerView<'_>,
        c: &City,
        eval: &Evaluation<'_>,
        buildings: &BuildingBids,
    ) -> bool {
        let Some(r) = self.receipts.iter_mut().find(|r| r.working == Some(c.id)) else {
            return false;
        };
        if matches!(r.item, ProductionItem::Unit(_))
            && !validates(v, c, r.item, r.source, eval.military.defensive, false)
        {
            let source = r.source;
            self.retire(source);
            return true;
        }
        let current = match r.item {
            ProductionItem::Unit(k) => eval.unit(k),
            ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) => buildings.score(k),
            _ => None,
        };
        if let Some(value) = current {
            r.value = r.value.max(value)
        }
        false
    }
}

impl MinorSeat {
    pub(in crate::npc) fn review_training(&mut self, v: &PlayerView<'_>) {
        let active = &mut self.development;
        active.review_cities(v);
        active.assaults.retain(|r| {
            self.patrols.iter().flatten().any(|p| p.slot == r.slot && p.request == Some(r.kind)) ||
            self.operations.iter().any(|op| {
                matches!(op, NpcOperation::Assault(f) if f.slot == r.slot && (r.airstrike.is_some() || f.request == Some(r.kind)))
            })
        });
        let mut retired = Vec::new();
        active.receipts.retain_mut(|r| {
            r.cities.retain(|&id| v.own_city(id).is_some());
            match r.source {
                Source::Assault(a) => active.assaults.contains(&a),
                Source::Order(city) => active.orders.iter().any(|g| g.city == city),
                Source::District(city) => active
                    .districts
                    .iter()
                    .any(|g| g.city == city && g.stage == Stage::Build && g.item(v) == r.item),
                Source::Railroad => active.railroad.is_some(),
                Source::Worker(city, plot) => {
                    active.workers.iter().any(|w| w.awaiting(v, city, plot))
                }
            }
        });
        for r in &active.receipts {
            let Some(city) = r.working else { continue };
            // A matching grant or purchase cannot fulfill a training subscription.
            let trained = v
                .player()
                .training_reports
                .iter()
                .find(|&&(origin, kind, id)| {
                    origin == city
                        && Some(kind) == r.item.unit()
                        && r.after.is_none_or(|old| id > old)
                })
                .map(|r| r.2);
            if trained.is_none()
                && v.own_city(city)
                    .and_then(|c| c.active_order())
                    .is_some_and(|o| o.item.shares_progress(r.item))
            {
                continue;
            }
            let unit = trained.filter(|&id| v.own_unit(id).is_some());
            match r.source {
                Source::Assault(a) => {
                    if let Some(NpcOperation::Assault(f)) = self
                        .operations
                        .iter_mut()
                        .find(|op| matches!(op,NpcOperation::Assault(f) if f.slot==a.slot))
                    {
                        if let Some(id) = unit
                            && !f.units.contains(&id)
                        {
                            f.units.push(id)
                        }
                        if a.airstrike.is_none() {
                            f.request = None;
                        }
                    } else if let Some(p) =
                        self.patrols.iter_mut().flatten().find(|p| p.slot == a.slot)
                    {
                        if let Some(id) = unit
                            && !p.members.contains(&id)
                        {
                            p.members.push(id);
                        }
                        p.request = None;
                    }
                }
                Source::Railroad => {
                    if let Some(job) = &mut active.railroad {
                        job.engineer = unit;
                    }
                }
                Source::Worker(owner, plot) => {
                    if let Some(id) = unit
                        && let Some(w) = active
                            .workers
                            .iter_mut()
                            .find(|w| w.awaiting(v, owner, plot))
                    {
                        w.assign_trained(id)
                    }
                }
                _ => {}
            }
            retired.push(r.source);
        }
        for source in retired {
            active.retire(source)
        }
        for i in 0..active.assaults.len() {
            let a = active.assaults[i];
            active.receive(
                v,
                &self.reviews,
                Source::Assault(a),
                ProductionItem::Unit(a.kind),
                a.bid,
            );
        }
    }
}

#[cfg(test)]
mod tests;
