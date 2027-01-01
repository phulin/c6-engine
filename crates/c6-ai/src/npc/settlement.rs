//! City-state Homeland settlement. Stock minors have no opening
//! PlotEvaluations, so no strictly positive strategic site displaces
//! a legal start. Plan all recruits before issuing the first order.
use super::*;
use c6_sim::{MovementOrder, movement::SpatialScratch};

/// Priority 3 recruits once before founding. An arrival reward or a later
/// purchase must not join the pass already underway.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Plan {
    pub(super) roster: Vec<UnitId>,
    orders: Option<Vec<Order>>,
    pub(super) next_recruit: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Order {
    Found(UnitId),
    Move(UnitId, PlotId),
}

impl Plan {
    pub(super) fn new(roster: Vec<UnitId>) -> Self {
        Self {
            roster,
            orders: None,
            next_recruit: 0,
        }
    }
}

impl Activation {
    pub(super) fn settle(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if self.homeland_pass().settlers.is_none() {
            // Before founding no tactical controller has claimed the troops.
            let roster = v
                .units_in_slot_order()
                .filter_map(|(id, u)| {
                    let flags = &v.rules().unit(u.kind).flags;
                    (self.available(id) && !flags.spy && !flags.is_trader).then_some(id)
                })
                .collect();
            self.homeland_pass().settlers = Some(Plan::new(roster));
        }
        if self.homeland_pass().settlers.as_ref()?.orders.is_none() {
            let mut orders = Vec::new();
            let mut queries = None;
            for (id, u) in v.units_in_slot_order() {
                if !v.rules().unit(u.kind).flags.can_found_city || !self.homeland_recruit(v, u) {
                    continue;
                }
                let q = queries.get_or_insert_with(|| v.spatial_queries(std::mem::take(scratch)));
                if v.player().cities.is_empty() {
                    self.done.push(id);
                    if v.can_found_city(id) {
                        orders.push(Order::Found(id));
                    } else if let Some(to) = fallback(v, self.stops(id), u.plot, rng) {
                        orders.push(Order::Move(id, to));
                    }
                } else {
                    // Settlers with an existing home do not found a second
                    // city. Compare alternate distances to their centers.
                    let nearest = v
                        .owned_cities()
                        .filter_map(|(city, c)| {
                            let p = q.alternate_by_city(id, city, 3)?;
                            Some((v.distance(c.plot, p), v.distance(c.plot, u.plot), p))
                        })
                        .min_by_key(|&(d, _, _)| d);
                    if let Some((d, old, to)) = nearest
                        && d < old
                    {
                        orders.push(Order::Move(id, to));
                    }
                }
            }
            if let Some(q) = queries {
                *scratch = q.into_scratch(None);
            }
            orders.reverse();
            self.homeland_pass().settlers.as_mut()?.orders = Some(orders);
        }
        while let Some(order) = self
            .homeland_pass()
            .settlers
            .as_mut()?
            .orders
            .as_mut()?
            .pop()
        {
            match order {
                Order::Found(settler) if v.can_found_city(settler) => {
                    return Some(Command::Unit(UnitOrder::FoundCity {
                        settler,
                        name: v.player().name.clone(),
                    }));
                }
                Order::Move(unit, destination)
                    if v.own_unit(unit)
                        .is_some_and(|u| !u.movement.is_zero() && u.plot != destination) =>
                {
                    return Some(Command::Movement(if v.player().cities.is_empty() {
                        MovementOrder::MoveTo { unit, destination }
                    } else {
                        MovementOrder::ProjectedMove {
                            unit,
                            destination,
                            known_only: false,
                            avoid_land_danger: false,
                            avoid_hostile: false,
                        }
                    }));
                }
                _ => {}
            }
        }
        None
    }
}

fn fallback(
    v: &PlayerView<'_>,
    stops: &[tactics::Stop],
    start: PlotId,
    rng: &mut c6_sim::DecisionDraws,
) -> Option<PlotId> {
    // The planner includes the source at weight zero.
    let mut choices = Vec::new();
    let mut distant = false;
    for at in stops {
        let p = at.plot;
        if at.turn == 0 {
            choices.push((
                p,
                v.distance(start, p) * if v.minor_unclaimed(p) { 5 } else { 1 },
            ));
        } else if v.observed_found_site(p) {
            if !distant {
                choices.clear();
                distant = true;
            }
            choices.push((p, 100 / (at.turn + 1)));
        }
    }
    if choices.is_empty() {
        return None;
    }
    let total = choices.iter().map(|c| c.1).sum::<u32>() as u16;
    let mut draw = rng.below(u32::from(total));
    let mut selected = start;
    for (p, weight) in choices {
        selected = p;
        if draw < weight {
            break;
        }
        draw -= weight;
    }
    (selected != start).then_some(selected)
}
