//! City-state Homeland settlement. Stock minors have no opening
//! PlotEvaluations, so no strictly positive strategic site displaces
//! a legal start. Plan all recruits before issuing the first order.
use super::*;
use c6_sim::{
    MovementOrder,
    movement::{SpatialQueries, SpatialScratch},
};

/// Priority 3 recruits once before founding. An arrival reward or a later
/// purchase must not join the pass already underway.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Plan {
    pub(super) roster: Vec<UnitId>,
    orders: Vec<Order>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum Order {
    Found(UnitId),
    Move(UnitId, PlotId),
}

impl Activation {
    pub(super) fn settle(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if self.homeland_pass().settlers.is_none() {
            let mut orders = Vec::new();
            let mut queries = None;
            for (id, u) in v.owned_units() {
                if !v.rules().unit(u.kind).flags.can_found_city || !self.homeland_recruit(v, u) {
                    continue;
                }
                let q = queries
                    .get_or_insert_with(|| v.spatial_queries_with_scratch(std::mem::take(scratch)));
                if v.player().cities.is_empty() {
                    self.done.push(id);
                    if v.can_found_city(id) {
                        orders.push(Order::Found(id));
                    } else if let Some(to) = fallback(v, q, id, u.plot, rng) {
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
            // Both passes recruit once. Later rewards, captures and
            // purchases wait for the next controller recruitment.
            let opening = self.phase() == ActivationPhase::Setup;
            let roster = v
                .owned_units()
                .filter_map(|(id, u)| {
                    let flags = &v.rules().unit(u.kind).flags;
                    let eligible = if opening {
                        self.available(id) && !flags.spy && !flags.is_trader
                    } else {
                        self.homeland_recruit(v, u)
                    };
                    eligible.then_some(id)
                })
                .collect();
            self.homeland_pass().settlers = Some(Plan { roster, orders });
        }
        while let Some(order) = self.homeland_pass().settlers.as_mut()?.orders.pop() {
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
                    return Some(Command::Movement(MovementOrder::MoveTo {
                        unit,
                        destination,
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
    q: &mut SpatialQueries<'_>,
    id: UnitId,
    start: PlotId,
    rng: &mut Rng,
) -> Option<PlotId> {
    // Planning includes the current tile, omitted by reach. Its weight is
    // zero, but an isolated valid stop still consumes the singleton draw.
    let mut choices = vec![(start, 0u32)];
    let mut distant = false;
    for at in q.reach(id, 2) {
        let p = at.plot;
        if at.turn == 0 {
            let m = v.remembered_plot(p)?;
            choices.push((
                p,
                v.distance(start, p) * if m.owner().is_none() { 5 } else { 1 },
            ));
        } else if v.observed_found_site(p) {
            if !distant {
                choices.clear();
                distant = true;
            }
            choices.push((p, 100 / (at.turn + 1)));
        }
    }
    let total = choices.iter().map(|c| c.1).sum::<u32>() as u16;
    let mut draw = rng.draw_index(usize::from(total.max(1))) as u32;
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
