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
    #[serde(default)]
    corridor: Option<c6_sim::economy::trade::ObservedItinerary>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(super) struct Trade {
    known: Vec<Center>,
    origins: Vec<Connections>,
    posts: Vec<Center>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
struct Connections {
    city: CityId,
    paths: Vec<Quote>,
    failed: Vec<Center>,
    /// A visible city may go back into fog before it gets a path check.
    #[serde(default)]
    markets: Vec<(Center, c6_sim::economy::trade::ForeignMarket)>,
}

impl Connections {
    fn update(&mut self, v: &PlayerView<'_>, known: &[Center], posts: &[PlotId]) {
        self.paths
            .retain(|offer| known.contains(&offer.destination));
        self.failed.retain(|center| known.contains(center));
        // Potential yields are a public endpoint quote. Record those even
        // for cities outside this turn's path-check budget, and only
        // refresh them while the endpoint is visible.
        self.markets
            .retain(|(c, _)| known.contains(c) && !v.is_visible(c.plot));
        self.markets.extend(known.iter().filter_map(|&c| {
            (c.owner != v.actor() && v.is_visible(c.plot)).then(|| {
                v.foreign_market(self.city, c.city)
                    .map(|market| (c, market))
            })?
        }));
        let initial = self.paths.is_empty();
        let mut checked = 0;
        for &dest in known {
            if dest.city == self.city || !v.is_discovered(dest.plot) || self.failed.contains(&dest)
            {
                continue;
            }
            let market = if dest.owner == v.actor() {
                None
            } else {
                let Some((_, market)) = self.markets.iter().find(|(c, _)| *c == dest) else {
                    continue;
                };
                Some(market)
            };
            let existing = self.paths.iter_mut().find(|q| q.destination == dest);
            // AI/Trade/City::Update tests every destination if the city has
            // no known path. Only new candidates spend the two checks.
            if existing.is_none() && !initial {
                checked += 1;
                if checked > 2 {
                    continue;
                }
            }
            let prior = existing.as_ref().and_then(|q| q.corridor.as_ref());
            let offer = v.trade_bid(self.city, dest.city, market, posts, prior);
            let Some(offer) = offer else {
                if existing.is_none() {
                    self.failed.push(dest)
                }
                continue;
            };
            let domestic = dest.owner == v.actor();
            let normalized = |q: c6_sim::economy::trade::RouteYieldsQ8| {
                q.food + q.production + q.gold / 2 + q.science + q.culture + q.faith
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
            let q = Quote {
                destination: dest,
                base: normalized(offer.forecast_q8) + incoming,
                rank: (normalized(offer.dispatched_q8) + incoming) * factor,
                corridor: offer.corridor,
            };
            if let Some(old) = existing {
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
        let own = v.owned_cities().map(|(city, c)| Center {
            city,
            owner: v.actor(),
            plot: c.plot,
        });
        let others = v.iter_visible_foreign_cities().map(|c| Center {
            city: c.id,
            owner: c.owner,
            plot: c.plot,
        });
        let mut now: Vec<_> = own.chain(others).collect();
        now.sort_by_key(|c| v.first_visible_city_site(c.city).unwrap_or(c.plot));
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
        let posts: Vec<_> = self
            .posts
            .iter()
            .filter(|p| !v.is_at_war(p.owner))
            .map(|p| p.plot)
            .collect();
        for &city in &v.player().cities {
            let row = if let Some(i) = self.origins.iter().position(|o| o.city == city) {
                i
            } else {
                self.origins.push(Connections {
                    city,
                    paths: vec![],
                    failed: vec![],
                    markets: vec![],
                });
                self.origins.len() - 1
            };
            let origin = &mut self.origins[row];
            origin.update(v, &self.known, &posts);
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

    pub(super) fn dispatch(
        &self,
        v: &PlayerView<'_>,
        units: &mut Vec<UnitId>,
        done: &mut Vec<UnitId>,
    ) -> Option<UnitOrder> {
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
            let posts: Vec<_> = self
                .posts
                .iter()
                .filter(|p| !v.is_at_war(p.owner))
                .map(|p| p.plot)
                .collect();
            let mut offers: Vec<_> = self
                .known
                .iter()
                .filter(|dest| dest.owner == v.actor() || !v.is_at_war(dest.owner))
                .filter_map(|dest| city.paths.iter().find(|q| q.destination == *dest))
                .map(|q| (self.rank(v, q), q))
                .collect();
            ranking::order(&mut offers);
            for (_, q) in offers {
                let Center {
                    city: destination,
                    owner,
                    plot,
                } = q.destination;
                if v.can_send_trader_via(
                    trader,
                    destination,
                    owner,
                    plot,
                    &posts,
                    q.corridor.as_ref(),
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
        .filter_map(|(id, _)| {
            (!done.contains(&id) && v.idle_trader_origin(id).is_some()).then_some(id)
        })
        .collect();
    units.reverse();
    units
}
