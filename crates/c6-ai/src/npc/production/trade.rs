//! City trade knowledge and low-priority recruitment. Per-seat memory
//! preserves discovery order before ranking all available offers.
mod ranking;
use super::*;
use c6_core::{PlayerId, UnitId};
use c6_sim::UnitOrder;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Center {
    city: CityId,
    owner: PlayerId,
    plot: PlotId,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Quote {
    destination: Center,
    base: i32,
    rank: i32,
    // A completed connection is never reconsidered by City::Update.
    rail_value: Option<i32>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Trade {
    known: Vec<Center>,
    origins: Vec<Connections>,
    posts: Vec<Center>,
    railroad_after: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub(in crate::npc) struct Railroad {
    from: CityId,
    to: CityId,
    value: i32,
    pub(in crate::npc) engineer: Option<UnitId>,
    wait: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Connections {
    city: CityId,
    paths: Vec<Quote>,
    failed: Vec<Center>,
}

fn quote(v: &PlayerView<'_>, dest: Center, offer: c6_sim::economy::trade::Offer) -> Quote {
    let domestic = dest.owner == v.actor();
    let normalized = |q: c6_sim::economy::trade::RouteYieldsQ8| {
        let gold = (i64::from(q.gold / 2) * (256 + super::gold_bonus(v)) >> 8) as i32;
        q.food + q.production + gold + q.science + q.culture + q.faith
    };
    let incoming = if domestic {
        normalized(offer.received_q8)
    } else {
        0
    };
    let factor = if domestic {
        if offer.connected_by_road { 1 } else { 3 }
    } else {
        1
    };
    Quote {
        destination: dest,
        rail_value: Some(0),
        base: normalized(offer.forecast_q8) + incoming,
        rank: (normalized(offer.dispatched_q8) + incoming) * factor,
    }
}

impl Connections {
    fn update(
        &mut self,
        v: &PlayerView<'_>,
        search: &mut c6_sim::economy::trade::Search<'_>,
        known: &[Center],
    ) {
        self.paths
            .retain(|offer| known.contains(&offer.destination));
        self.failed.retain(|center| known.contains(center));
        let initial = self.paths.is_empty();
        let mut checked = 0;
        for &dest in known {
            if dest.city == self.city || !v.is_discovered(dest.plot) || self.failed.contains(&dest)
            {
                continue;
            }
            let existing = self.paths.iter_mut().find(|q| q.destination == dest);
            // AI/Trade/City::Update tests every destination if the city has
            // no known path. Only new candidates spend the two checks.
            if existing.is_none() && !initial {
                checked += 1;
                if checked > 2 {
                    continue;
                }
            }
            let offer = search.minor_bid(
                self.city,
                dest.city,
                dest.owner,
                dest.plot,
                existing.is_none(),
            );
            let Some(offer) = offer else {
                if existing.is_none() {
                    self.failed.push(dest)
                }
                continue;
            };
            let mut q = quote(v, dest, offer);
            if let Some(old) = existing {
                // New CityTradeConnections start at zero. Only an update
                // of an existing domestic path values a railroad.
                if dest.owner == v.actor()
                    && let Some(from) = v.own_city(self.city)
                    && let Some(to) = v.own_city(dest.city)
                {
                    q.rail_value = (old.rail_value.is_some()
                        && !search.rail_connected(self.city, dest.city))
                    .then(|| 100 * i32::from(from.population.max(to.population)));
                }
                *old = q
            } else {
                self.paths.push(q)
            }
        }
        if checked == 0 {
            self.failed.clear()
        }
    }
}

impl Trade {
    pub(super) fn observe(&mut self, v: &PlayerView<'_>) {
        let now: Vec<_> = v
            .trade_targets()
            .map(|(city, owner, plot)| Center { city, owner, plot })
            .collect();
        self.known.retain(|c| {
            now.contains(c)
                || (c.owner != v.actor()
                    && !v.is_visible(c.plot)
                    && v.remembered_plot(c.plot).is_some_and(|m| {
                        m.owner() == Some(c.owner) && m.district_city == Some(c.city)
                    })
                    && !now.iter().any(|n| n.city == c.city))
        });
        for center in now {
            if !self.known.contains(&center) {
                self.known.push(center)
            }
        }
        self.origins.retain(|o| v.player().cities.contains(&o.city));
        self.posts
            .retain(|p| self.known.contains(p) && !v.is_visible(p.plot));
        for center in &self.known {
            if center.owner != v.actor()
                && !self.posts.contains(center)
                && v.observed_trading_post(center.city)
            {
                self.posts.push(*center);
            }
        }
        let mut search = v.trade_search();
        for &city in &v.player().cities {
            let row = if let Some(i) = self.origins.iter().position(|o| o.city == city) {
                i
            } else {
                self.origins.push(Connections {
                    city,
                    paths: vec![],
                    failed: vec![],
                });
                self.origins.len() - 1
            };
            let origin = &mut self.origins[row];
            origin.update(v, &mut search, &self.known);
        }
    }

    pub(super) fn best(&self, v: &PlayerView<'_>) -> i32 {
        self.origins
            .iter()
            .filter(|row| v.own_city(row.city).is_some())
            .flat_map(|city| city.paths.iter())
            .filter(|q| {
                if q.destination.owner == v.actor() {
                    v.own_city(q.destination.city).is_some()
                } else {
                    !v.is_at_war(q.destination.owner)
                }
            })
            .map(|q| q.base)
            .max()
            .unwrap_or(0)
            .max(0)
    }

    fn rank(&self, v: &PlayerView<'_>, q: &Quote) -> i32 {
        if q.destination.owner != v.actor()
            && !self.posts.iter().any(|p| p.owner == q.destination.owner)
        {
            2 * q.rank
        } else {
            q.rank
        }
    }

    pub(super) fn request_railroad(&mut self, v: &PlayerView<'_>) -> Option<Railroad> {
        if !v.player().has_tech(TechKind::SteamPower) || v.turn() < self.railroad_after {
            return None;
        }
        let mut best = 0;
        let mut job = None;
        for row in &self.origins {
            let Some(from) = v.own_city(row.city) else {
                continue;
            };
            for q in &row.paths {
                if let Some(value) = q.rail_value
                    && value > best
                    && let Some(to) = v.own_city(q.destination.city)
                {
                    best = value;
                    job = Some(Railroad {
                        from: from.id,
                        to: to.id,
                        value: best,
                        engineer: None,
                        wait: 0,
                    });
                }
            }
        }
        if job.is_some() {
            self.railroad_after = v.turn() + v.game_speed().adjust(10) as u32 + 1;
        }
        job
    }

    pub(super) fn dispatch(
        &self,
        v: &PlayerView<'_>,
        units: &mut Vec<UnitId>,
        done: &mut Vec<UnitId>,
    ) -> Option<UnitOrder> {
        let mut search = None;
        while let Some(trader) = units.pop() {
            let Some(origin) = v.idle_trader_origin(trader) else {
                continue;
            };
            // ManageTradeRoutes processes an idle unit in a city even
            // when every candidate is illegal. Do not spend its moves.
            done.push(trader);
            let Some(city) = self.origins.iter().find(|o| o.city == origin) else {
                continue;
            };
            let mut offers: Vec<_> = self
                .known
                .iter()
                .filter(|dest| dest.owner == v.actor() || !v.is_at_war(dest.owner))
                .filter_map(|dest| city.paths.iter().find(|q| q.destination == *dest))
                .filter_map(|q| {
                    let d = q.destination;
                    let offer = search
                        .get_or_insert_with(|| v.trade_search())
                        .minor_bid(origin, d.city, d.owner, d.plot, false)?;
                    Some((self.rank(v, &quote(v, d, offer)), q))
                })
                .collect();
            ranking::order(&mut offers);
            for (_, q) in offers {
                let Center {
                    city: destination,
                    owner,
                    plot,
                } = q.destination;
                if search.get_or_insert_with(|| v.trade_search()).can_send(
                    trader,
                    destination,
                    owner,
                    plot,
                ) {
                    return Some(UnitOrder::EstablishTradeRoute {
                        trader,
                        destination,
                    });
                }
            }
        }
        None
    }
}

/// GetMyUnits freezes owner-slot order at recruitment. A replacement
/// inserted into a released slot does not inherit the old unit's turn.
pub(super) fn recruit(v: &PlayerView<'_>, done: &[UnitId]) -> Vec<UnitId> {
    let mut units: Vec<_> = v
        .units_in_slot_order()
        .filter_map(|(id, _)| (!done.contains(&id) && v.idle_trader(id)).then_some(id))
        .collect();
    units.reverse();
    units
}

// Build Railroad first recruits or trains an engineer. Only then does
// ChooseRailroadTarget look up the original pair's stored trade path.
impl Contracts {
    pub(super) fn run_railroad(
        &mut self,
        v: &PlayerView<'_>,
        reviews: &crate::npc::homeland::Reviews,
        done: &mut Vec<UnitId>,
    ) -> Option<Command> {
        let mut job = self.railroad.take()?;
        let kind = UnitKind::MilitaryEngineer;
        let engineer = if let Some(id) = job.engineer {
            v.own_unit(id).map(|_| id)
        } else {
            v.units_in_slot_order().find_map(|(id, u)| {
                (u.kind == kind && !done.contains(&id) && !self.protects(id)).then_some(id)
            })
        };
        let Some(engineer) = engineer else {
            if job.engineer.is_some()
                || v.own_city(job.from).is_none()
                || v.own_city(job.to).is_none()
            {
                self.retire(Source::Railroad);
                return None;
            }
            if let Some(receipt) = self.receipts.iter().find(|r| r.source == Source::Railroad) {
                if receipt.working.is_some() {
                    job.wait = 0;
                } else if job.wait >= 5 {
                    self.retire(Source::Railroad);
                    return None;
                } else {
                    job.wait += 1;
                }
            } else {
                self.receive(
                    v,
                    reviews,
                    Source::Railroad,
                    ProductionItem::Unit(kind),
                    job.value * 256,
                );
            }
            self.railroad = Some(job);
            return None;
        };
        self.retire(Source::Railroad);
        let destination = v.trade_search().rail_target(job.from, job.to)?;
        job.engineer = Some(engineer);
        self.railroad = Some(job);
        let u = v.own_unit(engineer)?;
        if done.contains(&engineer) || u.movement.is_zero() {
            return None;
        }
        done.push(engineer);
        if u.plot == destination {
            Some(Command::Unit(UnitOrder::BuildRoute { engineer }))
        } else {
            Some(Command::Movement(c6_sim::MovementOrder::ProjectedMove {
                unit: engineer,
                destination,
                known_only: true,
                avoid_land_danger: true,
            }))
        }
    }
}
