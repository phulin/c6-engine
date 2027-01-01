//! Contextual arithmetic shared by the generated channel functions.
use super::*;
impl Evaluation<'_> {
    pub(super) fn completed_count(&self, role: c6_rules::DistrictRole) -> i32 {
        self.city.map_or(0, |city| {
            city.districts
                .iter()
                .filter_map(|&id| self.state.districts().get(id))
                .filter(|d| d.completed && self.state.rules().district(d.kind).role == role)
                .count() as i32
        })
    }
    pub(super) fn highest_alliance(&self) -> i32 {
        self.state
            .living_allies(self.owner())
            .map(|(id, _)| {
                i32::from(
                    self.state
                        .diplomacy()
                        .get(self.owner(), id)
                        .alliance_level(self.state.game_speed()),
                )
            })
            .max()
            .unwrap_or(0)
    }
    pub(super) fn origin_specialties(&self, trade: bool, y: Yields) -> Yields {
        let count = self
            .city
            .map_or(0, |c| resources::specialties(self.state, c, trade));
        multiple(y, count)
    }
    pub(super) fn destination_specialties(
        &self,
        observed: Option<(LocalResources, u8)>,
        y: Yields,
    ) -> Yields {
        let count = observed.map(|d| d.1).or_else(|| {
            let (_, c) = self.state.city_at_plot(self.plot?)?;
            Some(resources::specialties(self.state, c, true))
        });
        multiple(y, count.unwrap_or(0))
    }
    pub(super) fn origin_resource(&self, class: c6_rules::ResourceClass, y: Yields) -> Yields {
        multiple(
            y,
            self.city
                .map_or(0, |c| LocalResources::count(self.state, c).get(class)),
        )
    }
    pub(super) fn destination_resource(
        &self,
        deposits: &mut Option<LocalResources>,
        class: c6_rules::ResourceClass,
        y: Yields,
    ) -> Yields {
        if deposits.is_none()
            && let Some((_, c)) = self.plot.and_then(|p| self.state.city_at_plot(p))
        {
            *deposits = Some(LocalResources::count(self.state, c));
        }
        multiple(y, deposits.map_or(0, |d| d.get(class)))
    }
    pub(super) fn assigned_income(
        &self,
        destination: bool,
        y: Yields,
        applies: impl Fn(&crate::state::Board, PlotId) -> bool,
    ) -> Yields {
        let city = if destination {
            self.plot
                .and_then(|p| self.state.city_at_plot(p))
                .map(|(_, c)| c)
        } else {
            self.city
        };
        let mut total = Yields::ZERO;
        if let Some(c) = city {
            for p in resources::assigned_plots(self.state, c) {
                if applies(self.state.board(), p) {
                    total += y;
                }
            }
        }
        total
    }
    pub(super) fn adjacent_income(
        &self,
        y: Yields,
        applies: impl Fn(&crate::state::Board, PlotId) -> bool,
    ) -> Yields {
        let b = self.state.board();
        let mut total = Yields::ZERO;
        if let Some(plot) = self.plot.or_else(|| self.city.map(|c| c.plot)) {
            for p in b
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
            {
                if applies(b, p) {
                    total += y;
                }
            }
        }
        total
    }
    pub(super) fn per_major_trading_partner(&self, y: Yields) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        if let Some(city) = self.city.map(|c| c.id) {
            let mut partners = c6_core::BitMask64::default();
            for route in state.routes_at(city) {
                if route.origin == city
                    && let Some(dest) = state.cities().get(route.destination)
                    && dest.owner != self.owner()
                    && !partners.contains(dest.owner.index())
                    && state
                        .players()
                        .get(dest.owner)
                        .is_some_and(|p| p.alive && p.kind == crate::state::PlayerKind::Major)
                {
                    partners.insert(dest.owner.index());
                    total += y;
                }
            }
        }
        total
    }
    pub(super) fn per_origin_follower(&self, y: Yields) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        if let Some(origin) = self.city
            && let Some(owner) = state.players().get(origin.owner)
            && let Some(religion) = owner
                .religion
                .or_else(|| crate::progression::culture::majority_religion(state, owner))
        {
            total += y.scale_percent((i32::from(origin.followers(religion)) - 1) * 100);
        }
        total
    }
    pub(super) fn trade_progress_difference(&self, n: u8) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        if let Some(origin) = self.player
            && let Some(other) = self
                .plot
                .and_then(|p| state.board().owner(p))
                .and_then(|owner| state.players().get(owner))
            && other.kind == PlayerKind::Major
        {
            let grant = |delta: u32| delta.div_ceil(u32::from(n)) as i32 * 100;
            total.science += grant(other.techs.count().saturating_sub(origin.techs.count()));
            total.culture += grant(other.civics.count().saturating_sub(origin.civics.count()));
        }
        total
    }
    pub(super) fn per_earned_great_person(&self, percent: Yields, cap: i32) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        let n = state
            .great_people()
            .past
            .iter()
            .filter(|entry| {
                entry
                    .recipient
                    .is_some_and(|(owner, _)| owner == self.owner())
            })
            .count() as i32;
        let capped = |v: i32| (v * n).min(cap);
        total += Yields {
            food: capped(percent.food),
            production: capped(percent.production),
            gold: capped(percent.gold),
            science: capped(percent.science),
            culture: capped(percent.culture),
            faith: capped(percent.faith),
        };
        total
    }
    pub(super) fn per_improved_resource_type(
        &self,
        class: Option<c6_rules::ResourceClass>,
        y: Yields,
    ) -> Yields {
        let mut total = Yields::ZERO;
        for _ in 0..improved_types(self, class).count() {
            total += y;
        }
        total
    }
    pub(super) fn per_city_terrain_pair(&self, t: c6_rules::Terrain, y: Yields) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        // CalculateYieldPerTerrainType counts assigned plots, worked
        // or idle, in the first three rings and floors the total.
        if let Some(city) = self.city {
            let board = state.board();
            let count = city
                .territory
                .iter()
                .filter(|&&p| {
                    board.terrain(p) == t
                        && board.city_owner(p) == Some(city.id)
                        && board.geometry().distance(city.plot, p)
                            <= crate::economy::CITY_WORK_RADIUS
                })
                .count();
            for _ in 0..count / 2 {
                total += y;
            }
        }
        total
    }
    pub(super) fn per_territory_terrain(&self, t: c6_rules::Terrain, y: Yields) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        if let Some(city) = self.city {
            for &p in &city.territory {
                if state.board().terrain(p) == t
                    && state.board().geometry().distance(city.plot, p) <= 3
                {
                    total += y;
                }
            }
        }
        total
    }
    pub(super) fn per_foreign_route_passing_through(&self, y: Yields) -> Yields {
        let mut total = Yields::ZERO;
        if let Some(c) = self.city {
            total += y.scale_percent((c.foreign_routes_passing_through as i32 - 1) * 100);
        }
        total
    }
    pub(super) fn per_population(&self, y: Yields) -> Yields {
        let mut total = Yields::ZERO;
        if let Some(c) = self.city {
            total += y.scale_percent((i32::from(c.population) - 1) * 100);
        }
        total
    }
    pub(super) fn per_envoy(&self, y: Yields) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        for (id, p) in state.players().iter() {
            if p.alive && p.kind == PlayerKind::CityState {
                let count = state.effective_envoys(self.owner(), id);
                total += y.scale_percent((count - 1) * 100);
            }
        }
        total
    }
    pub(super) fn per_suzerainty(&self, y: Yields) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        for (id, p) in state.players().iter() {
            if p.alive
                && p.kind == PlayerKind::CityState
                && state.suzerain(id) == Some(self.owner())
            {
                total += y;
            }
        }
        total
    }
    pub(super) fn per_adjacent_terrain_pair(&self, t: c6_rules::Terrain, y: Yields) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        if let Some(plot) = self.plot {
            let pairs = state
                .board()
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(|p| p.into_option())
                .filter(|&p| state.board().terrain(p) == t)
                .count()
                / 2;
            for _ in 0..pairs {
                total += y;
            }
        }
        total
    }
    pub(super) fn per_wonder(&self, y: Yields) -> Yields {
        let state = self.state;
        let mut total = Yields::ZERO;
        if let Some(c) = self.city {
            for &plot in &c.territory {
                if state.board().operating_wonder(plot).is_some() {
                    total += y;
                }
            }
        }
        total
    }
}
fn multiple(y: Yields, count: u8) -> Yields {
    (0..count).fold(Yields::ZERO, |sum, _| sum + y)
}
