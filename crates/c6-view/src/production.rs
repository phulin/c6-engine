//! Construction choices, formation orders and Faith costs.
use super::*;

/// The recurring city output and its immutable source. A forecast cannot
/// outlive the observation, or be applied to another city.
#[derive(Clone, Copy)]
pub struct ProductionForecast<'a> {
    view: &'a PlayerView<'a>,
    city: &'a City,
    yields: Yields,
    production_q8: i64,
    net_amenities: i32,
    pub base_nonfood_q8: [i32; 5],
}
impl<'a> ProductionForecast<'a> {
    pub fn view(self) -> &'a PlayerView<'a> {
        self.view
    }
    pub fn city(self) -> &'a City {
        self.city
    }
    /// Specialty districts already placed and the current population limit.
    pub fn district_capacity(self) -> economy::DistrictCapacity {
        economy::district_capacity(self.view.sim.state(), self.city)
    }
    pub fn net_amenities(self) -> i32 {
        self.net_amenities
    }
    pub fn yields(self) -> Yields {
        self.yields
    }
    pub fn building_output_before_happiness(self, kind: c6_core::BuildingKind) -> Option<Yields> {
        economy::building_output_before_happiness(self.view.sim.state(), self.city.id, kind)
    }

    pub fn turns(self, item: ProductionItem) -> Option<i32> {
        self.turns_with_bonus(item, 0)
    }
    pub fn unit_turns_with_bonus(self, unit: c6_core::UnitKind, percent: u8) -> Option<i32> {
        self.turns_with_bonus(ProductionItem::Unit(unit), percent)
    }
    /// A future building may still require a district, prerequisite or
    /// research. Only production_cost and actual orders test readiness.
    pub fn prospective_building(self, kind: c6_core::BuildingKind) -> Option<ProductionItem> {
        economy::forecast_building(self.view.sim.state(), self.city, kind)
    }

    /// GetTurnsLeft for an unplaced prerequisite, without attributing a
    /// specific plot's river or natural wonder to it.
    pub fn unplaced_district_turns(self, kind: c6_core::DistrictKind) -> Option<i32> {
        if !self.view.rules().content.district_enabled(kind) {
            return None;
        }
        self.estimate(
            ProductionItem::District {
                kind,
                plot: PlotId::NONE,
            },
            0,
        )
    }

    fn turns_with_bonus(self, item: ProductionItem, percent: u8) -> Option<i32> {
        self.view.production_city(self.city.id, item)?;
        self.estimate(item, percent)
    }
    pub fn estimate(self, item: ProductionItem, percent: u8) -> Option<i32> {
        let v = self.view;
        let c = self.city;
        // Only major civilizations have an envoy schedule. Their Militaristic
        // and Industrial flats and Kilwa percentages depend on the candidate.
        if v.player.kind == PlayerKind::Major {
            economy::forecast_turns(v.sim.state(), c, item, percent)
        } else {
            economy::production_turns_q8(v.sim.state(), c, item, self.production_q8, percent)
        }
    }
}

impl<'a> PlayerView<'a> {
    // GetChanceOfNuclearAccident(1) excludes minor accidents. Major and
    // catastrophic have identical frequencies, so the earlier threshold wins.
    pub fn reactor_risk(&self, city: CityId) -> Option<(i32, i32)> {
        let c = self.own_city(city)?;
        let s = self.sim.state();
        let d = &s.climate().disasters;
        let reactor = d.reactors.iter().find(|r| r.city == city && r.age > 20)?;
        let frequency = if d.intensity == c6_rules::disasters::Intensity::Minimal {
            2
        } else {
            1
        };
        Some((
            s.game_speed().inverse_q8(256) * (reactor.age as i32 - 20) * frequency,
            c6_sim::diplomacy::loyalty::captured_identity_pressure_q8(s, c, self.actor),
        ))
    }
    pub fn npc_plot_price(&self, city: CityId, plot: PlotId) -> Option<i32> {
        if !self.is_discovered(plot) {
            return None;
        }
        Some(
            (economy::settlement::plot_quote(self.sim.state(), self.actor, city, plot)? / 100)
                as i32,
        )
    }
    pub fn foreign_continent(&self, city: CityId) -> bool {
        let b = self.sim.state().board();
        self.own_city(city)
            .zip(self.own_city(self.player.capital))
            .is_some_and(|(c, h)| b.continent(c.plot) != b.continent(h.plot))
    }
    pub fn npc_open_borders_value(&self) -> i32 {
        let s = self.sim.state();
        s.players()
            .iter()
            .filter(|&(id, p)| {
                p.alive && p.kind == PlayerKind::CityState && s.suzerain(id) != Some(self.actor)
            })
            .count() as i32
            * 10
    }
    pub fn npc_plunder_amounts(&self) -> [i32; 2] {
        let s = self.sim.state();
        let mut sums = [0, 0];
        if self.player.kind == PlayerKind::Major {
            return sums;
        }
        for (id, owner, _, _, _) in self.retaliation_defenses() {
            if !self.is_at_war(owner) {
                continue;
            }
            let Some(c) = s.cities().get(id).filter(|c| c.owner == owner) else {
                continue;
            };
            for &did in &c.districts {
                if let Some(d) = s.districts().get(did) {
                    sums[0] += i32::from(s.rules().district(d.kind).plunder_amount);
                }
            }
            for &p in s.board().improvement_order(owner) {
                if let Some(k) = s.board().improvement(p) {
                    sums[1] += i32::from(s.rules().improvement(k).plunder_amount);
                }
            }
        }
        sums
    }
    pub fn own_ranged_strength(&self, id: CityId) -> Option<i32> {
        self.own_city(id)?;
        Some(combat::city_strike_strength(self.sim.state(), id))
    }
    pub fn base_upgrade_price(&self, old: c6_core::UnitKind) -> Option<i64> {
        economy::actions::base_upgrade_price(self.sim.state(), self.actor, old)
    }

    /// Repairs, trainable units and constructible buildings, in menu order.
    pub fn iter_city_construction(
        &self,
        city: CityId,
    ) -> impl Iterator<Item = ProductionItem> + '_ {
        use ProductionItem::*;
        self.sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                let allowed = move |item: &ProductionItem| {
                    economy::can_produce(self.sim.state(), city, *item).is_ok()
                };
                let repairs = c.districts.iter().copied().map(RepairDistrict).chain(
                    c.pillaged_buildings
                        .iter_ones()
                        .map(|i| RepairBuilding(self.rules().buildings[i].kind)),
                );
                let uniques = self
                    .player
                    .unique_units
                    .iter_ones()
                    .filter_map(|i| self.rules().units.get(i))
                    .filter(|d| d.flags.unique && d.trainable())
                    .map(|d| d.kind);
                let units = self.rules().trainable_units.iter().copied().chain(uniques);
                let ranks = economy::training_ranks(self.sim.state(), c);
                repairs
                    .chain(units.flat_map(move |kind| {
                        std::iter::once(Unit(kind)).chain(
                            ranks
                                .into_iter()
                                .flatten()
                                .map(move |rank| Formation { kind, rank }),
                        )
                    }))
                    .chain(self.rules().available_buildings().map(|b| Building(b.kind)))
                    .filter(allowed)
            })
    }

    /// One representative legal site per district and wonder.
    pub fn iter_producible_items(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| {
                let projects = self
                    .rules()
                    .available_projects()
                    .map(|p| ProductionItem::Project(p.kind))
                    .filter(move |item| {
                        economy::can_produce(self.sim.state(), city, *item).is_ok()
                    });
                self.iter_city_construction(city)
                    .chain(economy::district_sites(self.sim.state(), c, self.player))
                    .chain(economy::wonder_sites(self.sim.state(), c, self.player))
                    .chain(projects)
            })
    }
}

impl<'a> PlayerView<'a> {
    /// Unlocked successor before the treasury, location and movement checks.
    pub fn upgrade_target(&self, unit: UnitId) -> Option<c6_core::UnitKind> {
        let u = self.own_unit(unit)?;
        if self.player().kind == c6_sim::state::PlayerKind::Barbarian {
            return None;
        }
        economy::available_upgrade(self.rules(), self.player(), u.kind)
    }

    pub fn upgrade_price(&self, unit: UnitId) -> Option<i64> {
        Some(economy::actions::upgrade_preview(self.sim.state(), self.own_unit(unit)?)?.1)
    }

    pub fn influence_per_turn(&self) -> i32 {
        c6_sim::diplomacy::influence_per_turn(self.sim.state(), self.actor).unwrap_or_default()
    }

    /// The economic controller evaluates affordability before the command
    /// manager rejects a spent unit. Only return terms for the acting seat.
    pub fn upgrade_terms(&self, unit: UnitId) -> Option<i64> {
        economy::actions::upgrade_terms(self.sim.state(), self.actor, unit)
            .ok()
            .map(|plan| plan.gold_cost_hundredths)
    }

    /// Legal replacement and its current treasury debit in hundredths of gold.
    pub fn upgrade_quote(&self, unit: UnitId) -> Option<(c6_core::UnitKind, i64)> {
        let plan = economy::actions::prepare_upgrade(self.sim.state(), self.actor, unit).ok()?;
        Some((plan.next_kind, plan.gold_cost_hundredths))
    }

    /// Per-turn accumulation after current military demand, before industry.
    pub fn net_military_supply(&self, resource: c6_core::ResourceKind) -> Option<i32> {
        self.rules().resources.get(resource.index())?;
        let gross = *self.strategic_accumulation().get(resource.index())?;
        let demand = self
            .owned_units()
            .filter(|(id, _)| {
                !self
                    .sim
                    .state()
                    .unit_grants(*id)
                    .ignore_resource_maintenance
            })
            .map(|(_, u)| self.rules().unit(u.kind))
            .filter(|d| d.prereq_resource == Some(resource))
            .map(|d| i32::from(d.resource_upkeep))
            .sum::<i32>();
        Some(gross - demand)
    }

    pub fn free_city_power(&self, city: CityId) -> Option<i32> {
        let c = self
            .sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        Some(economy::power::free_power(self.sim.state(), c))
    }

    /// Prospective domestic gains on the current map, including grants.
    pub fn strategic_accumulation(&self) -> [i32; 64] {
        economy::stockpile::accumulation(self.sim.state(), self.player)
    }

    pub fn aerodrome_capacity(&self, city: CityId) -> Option<(i32, i32)> {
        self.sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        combat::air::observed_aerodrome_capacity(self.sim.state(), city)
    }
    pub fn trained_copies(&self, city: CityId, kind: c6_core::UnitKind) -> Option<i32> {
        self.sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        self.rules().units.get(kind.index())?;
        Some(c6_sim::economy::trained_copies(
            self.sim.state(),
            city,
            kind,
        ))
    }
    pub fn can_build_rail(&self, unit: UnitId) -> bool {
        self.player.has_tech(c6_core::TechKind::SteamPower)
            && economy::routes::prepare(self.sim.state(), self.actor, unit).is_some()
    }
    pub fn unit_maintenance_discount(&self) -> i32 {
        use c6_sim::modifiers::Evaluation;
        Evaluation::for_player(self.sim.state(), self.actor).sum_i32(
            c6_rules::TargetKind::Player,
            c6_rules::Channel::MaintenanceDiscount,
        )
    }
    pub fn coastal_city(&self, city: CityId) -> bool {
        self.sim.state().cities().get(city).is_some_and(|c| {
            c.owner == self.actor && self.sim.state().board().is_coastal_land(c.plot)
        })
    }

    pub fn current_loyalty_rate_q8(&self, city: CityId) -> Option<i32> {
        self.sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        Some(diplomacy::loyalty::loyalty_per_turn_q8(
            self.sim.state(),
            city,
        ))
    }

    pub fn can_train_naval(&self, city: CityId) -> bool {
        self.sim
            .state()
            .cities()
            .get(city)
            .is_some_and(|c| c.owner == self.actor && economy::can_train_naval(self.sim.state(), c))
    }

    /// Minor city planning considers revealed adjacent land, even under fog.
    pub fn district_expansion_site(&self, plot: PlotId) -> bool {
        let b = self.sim.state().board();
        self.player.kind == PlayerKind::CityState
            && plot.index() < self.plot_count()
            && self.is_discovered(plot)
            && b.owner(plot).is_none()
            && self
                .neighbors(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|p| b.owner(p) == Some(self.actor))
    }

    fn can_evaluate_district_plot(&self, plot: PlotId) -> bool {
        plot.index() < self.plot_count()
            && ((self.is_visible(plot) && self.sim.state().board().owner(plot) == Some(self.actor))
                || self.district_expansion_site(plot))
    }

    pub fn district_site_valid(
        &self,
        city: CityId,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> bool {
        let Some(c) = self
            .sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
        else {
            return false;
        };
        let Some(d) = self
            .rules()
            .districts
            .get(kind.index())
            .filter(|_| self.rules().content.district_enabled(kind))
        else {
            return false;
        };
        if d.cost <= 0
            || d.unique && !self.player.unique_districts.contains(kind.index())
            || self
                .rules()
                .leader(self.player.leader)
                .is_some_and(|leader| leader.district(kind) != kind)
        {
            return false;
        }
        ((c.territory.contains(&plot) && self.is_visible(plot))
            || self.district_expansion_site(plot))
            && plot != c.plot
            && self.distance(c.plot, plot) <= economy::CITY_WORK_RADIUS
            && !self.sim.state().board().has_structure(plot)
            && !self.sim.state().in_park(plot)
            && economy::forecast_district_terrain(self.sim.state(), c, self.player, d, plot).is_ok()
    }

    /// Production estimate for owned terrain before an unlock. Orders
    /// must still pass the full city eligibility query.
    pub fn district_forecast_cost(
        &self,
        city: CityId,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<i32> {
        if !self.district_site_valid(city, kind, plot)
            || self.sim.state().board().natural_wonder(plot).is_some()
        {
            return None;
        }
        let c = self.sim.state().cities().get(city)?;
        let d = self.rules().district(kind);
        if !economy::district_limit_allows(self.sim.state(), self.player, kind)
            || c.districts
                .iter()
                .filter_map(|&id| self.own_district(id))
                .any(|built| {
                    d.exclusive_with == Some(built.kind) || !d.repeatable && built.kind == kind
                })
        {
            return None;
        }
        Some(economy::city_production_cost_hundredths(
            self.sim.state(),
            c,
            ProductionItem::District { kind, plot },
        ))
    }

    pub fn district_site_housing(&self, kind: c6_core::DistrictKind, plot: PlotId) -> Option<i32> {
        let d = self
            .rules()
            .districts
            .get(kind.index())
            .filter(|_| self.rules().content.district_enabled(kind))?;
        if !self.can_evaluate_district_plot(plot) {
            return None;
        }
        let bonus = if d.appeal_housing.is_empty() {
            0
        } else {
            let appeal = progression::parks::appeal(self.sim.state(), plot);
            d.appeal_housing
                .iter()
                .find(|(minimum, _)| appeal >= *minimum)
                .map_or(0, |(_, n)| *n)
        };
        let aqueduct = 2 * i32::from(d.role == c6_rules::DistrictRole::Aqueduct);
        Some(d.housing + aqueduct + bonus)
    }

    pub fn owned_identity_pressure_q8(&self, city: CityId) -> Option<i32> {
        Some(diplomacy::loyalty::identity_pressure_q8(
            self.sim.state(),
            self.own_city(city)?,
        ))
    }

    /// Completed and in-progress wonders. A repair can leave additional
    /// internal districts but the city owns only one instance per type.
    pub fn own_wonder_count(&self, city: CityId) -> usize {
        let Some(c) = self.own_city(city) else {
            return 0;
        };
        c.territory
            .iter()
            .filter(|&&p| {
                self.sim
                    .state()
                    .board()
                    .wonder(p)
                    .is_some_and(|k| self.sim.state().wonder_city(k) == Some(city))
                    || self.sim.state().board().wonder_site(p).is_some_and(|site| {
                        site.city == city && !self.sim.state().wonder_ever_built(site.kind)
                    })
            })
            .count()
    }

    pub fn owns_wonder_in(&self, city: CityId) -> bool {
        self.sim.state().cities().get(city).is_some_and(|c| {
            c.owner == self.actor
                && c.territory.iter().any(|&plot| {
                    self.sim
                        .state()
                        .board()
                        .wonder(plot)
                        .is_some_and(|kind| self.sim.state().wonder_city(kind) == Some(city))
                })
        })
    }

    pub fn own_city_threat_profile(&self, city: CityId) -> Option<(i32, i32)> {
        self.own_city(city)?;
        combat::city_threat_profile(self.sim.state(), city)
    }

    pub fn own_city_defense(&self, city: CityId) -> Option<i32> {
        self.own_city_defense_profile(city)
            .map(|(defense, _)| defense)
    }

    /// Includes suspended sites and pillaged districts owned by this seat.
    pub fn own_district_at(&self, plot: PlotId) -> Option<c6_sim::state::District> {
        if plot.index() >= self.plot_count() {
            return None;
        }
        self.own_district(self.sim.state().board().district(plot)?)
    }

    pub fn own_district(&self, id: c6_core::DistrictId) -> Option<c6_sim::state::District> {
        let d = self.sim.state().district_snapshot(id)?;
        self.sim
            .state()
            .cities()
            .get(d.city)
            .filter(|c| c.owner == self.actor)?;
        Some(d)
    }

    /// Current district output before contributions from its buildings.
    pub fn own_district_yields(&self, id: c6_core::DistrictId) -> Option<Yields> {
        let d = self.own_district(id)?;
        if d.completed
            && !d.pillaged
            && (!self.is_visible(d.plot)
                || self.sim.state().board().owner(d.plot) != Some(self.actor))
        {
            return None;
        }
        economy::district_output(self.sim.state(), id)
    }

    fn production_city(&self, city: CityId, item: ProductionItem) -> Option<&'a City> {
        let c = self
            .sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)?;
        use ProductionItem::*;
        let valid = match item {
            District { kind, plot } => {
                self.rules().content.district_enabled(kind)
                    && (c.territory.contains(&plot) || self.district_expansion_site(plot))
            }
            Wonder { kind, plot } => {
                kind.index() < self.rules().wonders.len() && c.territory.contains(&plot)
            }
            Unit(k) | Formation { kind: k, .. } => k.index() < self.rules().units.len(),
            Building(k) | RepairBuilding(k) => self.rules().content.building_enabled(k),
            Project(k) => self.rules().content.project_enabled(k),
            RepairDistrict(id) => c.districts.contains(&id),
        };
        valid.then_some(c)
    }

    /// Permanent type restrictions for this seat, before research, city and stock checks.
    pub fn trainable_unit_type(&self, kind: c6_core::UnitKind) -> bool {
        economy::trainable_unit_type(self.rules(), self.player, kind)
    }

    /// Era used by promotion-class training policies, including start-era fallback.
    pub fn unit_training_era(&self, kind: c6_core::UnitKind) -> c6_rules::Era {
        self.rules()
            .unit(kind)
            .training_era(self.sim.state().start_era())
    }

    /// Check the unit type and naval access for a combat production forecast.
    /// Does not authorize an order. Live training still requires all prerequisites.
    pub fn potential_combat_unit(&self, city: CityId, kind: c6_core::UnitKind) -> bool {
        self.own_city(city).is_some()
            && self.trainable_unit_type(kind)
            && self.rules().unit(kind).is_combat()
            && (self.rules().unit(kind).domain != c6_rules::Domain::Sea
                || self.can_train_naval(city))
    }

    /// Gross Q8 rates before paying upkeep, with the same city forecasts.
    pub fn income_and_production(&self) -> (economy::IncomeQ8, Vec<ProductionForecast<'_>>) {
        let mut cities = Vec::with_capacity(self.player.cities.len());
        let rates = economy::treasury::production_inputs(
            self.sim.state(),
            self.actor,
            |id, yields, net_amenities, production_q8, base_nonfood_q8| {
                if let Some(city) = self.own_city(id) {
                    cities.push(ProductionForecast {
                        view: self,
                        city,
                        yields,
                        net_amenities,
                        base_nonfood_q8,
                        production_q8,
                    });
                }
            },
        );
        (rates, cities)
    }

    /// Estimate at this city's current output even if prerequisites are
    /// pending. Use production_cost separately for start eligibility.
    pub fn production_turns(&self, city: CityId, item: ProductionItem) -> Option<i32> {
        let c = self.production_city(city, item)?;
        economy::forecast_turns(self.sim.state(), c, item, 0)
    }

    /// Cost in hundredths of production for an item that can start now.
    pub fn production_cost(&self, city: CityId, item: ProductionItem) -> Option<i32> {
        let c = self.production_city(city, item)?;
        economy::can_produce(self.sim.state(), city, item).ok()?;
        Some(economy::city_production_cost_hundredths(
            self.sim.state(),
            c,
            item,
        ))
    }

    pub fn district_base_yields(&self, k: c6_core::DistrictKind, p: PlotId) -> Yields {
        if !self.is_visible(p) {
            return Yields::ZERO;
        }
        economy::district_adjacency_yields(self.sim.state(), k, p)
    }
    pub fn district_site_yields(
        &self,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<Yields> {
        if !self.rules().content.district_enabled(kind)
            || plot.index() >= self.plot_count()
            || !self.is_discovered(plot)
            || self.sim.state().board().owner(plot) != Some(self.actor)
                && !self.district_expansion_site(plot)
        {
            return None;
        }
        Some(economy::district_adjacency_for(
            self.sim.state(),
            self.actor,
            kind,
            plot,
            None,
        ))
    }

    /// Net changes to neighboring improvements, including thresholds
    /// such as one yield for every two adjacent districts.
    pub fn district_neighbor_change(
        &self,
        kind: c6_core::DistrictKind,
        plot: PlotId,
    ) -> Option<Yields> {
        if !self.rules().content.district_enabled(kind) {
            return None;
        }
        if !self.can_evaluate_district_plot(plot) {
            return None;
        }
        let mut delta = Yields::ZERO;
        for n in self
            .neighbors(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
        {
            let Some(m) = self.remembered_plot(n) else {
                continue;
            };
            if !self.is_visible(n)
                || m.owner() != Some(self.actor)
                || m.improvement.is_none()
                || m.improvement_pillaged
            {
                continue;
            }
            let d = self.rules().improvement(m.improvement);
            delta += economy::improvement_adjacency_with_site(
                self.sim.state(),
                n,
                d,
                Some((plot, kind)),
            ) - economy::improvement_adjacency(self.sim.state(), n, d);
        }
        Some(delta)
    }

    pub fn city_tourism(&self, city: CityId) -> Option<i32> {
        self.own_city(city)?;
        progression::culture::city_tourism_per_turn(self.sim.state(), city)
    }

    /// Count visible, passable plots assigned to this city in its three rings.
    /// An optional building modifier restricts this to plots satisfying its
    /// actual placement condition. No worker assignment is required.
    pub fn city_plot_count(
        &self,
        city: CityId,
        effect: Option<(c6_core::BuildingKind, usize)>,
    ) -> Option<i32> {
        use c6_sim::modifiers::Evaluation;
        self.own_city(city)?;
        let predicate = if let Some((kind, index)) = effect {
            if !self.rules().content.building_enabled(kind) {
                return None;
            }
            let m = self.rules().building(kind).modifiers.get(index)?;
            if m.target != c6_rules::TargetKind::Plot || m.channel != c6_rules::Channel::YieldFlat {
                return None;
            }
            Some((kind, index))
        } else {
            None
        };
        let board = self.sim.state().board();
        let mut ctx = Evaluation::for_city(self.sim.state(), city);
        Some(
            self.city_radius(city)
                .filter(|&p| {
                    if self.visible_owning_city(p) != Some(city)
                        || board.blocked_feature(p)
                        || board.terrain(p) == c6_rules::Terrain::Mountain
                    {
                        return false;
                    }
                    ctx.plot = Some(p);
                    predicate.is_none_or(|(kind, index)| {
                        ctx.condition(c6_rules::ModifierSource::Building(kind), index)
                    })
                })
                .count() as i32,
        )
    }

    /// Project the building's own yield, prior to specialist reassignment.
    pub fn building_output(&self, city: CityId, kind: c6_core::BuildingKind) -> Option<Yields> {
        self.own_city(city)?;
        if !self.rules().content.building_enabled(kind) {
            return None;
        }
        economy::building_output(self.sim.state(), city, kind)
    }

    pub fn opening_growth(&self) -> i32 {
        self.sim.state().start_era().opening().growth as i32
    }
    pub fn project_bids(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.rules()
            .available_projects()
            .filter(move |p| {
                self.own_city(city).is_some()
                    && economy::project_bid(self.sim.state(), city, p.kind)
            })
            .map(|p| ProductionItem::Project(p.kind))
    }
    pub fn iter_city_projects(&self, city: CityId) -> impl Iterator<Item = ProductionItem> + '_ {
        self.rules()
            .available_projects()
            .map(|p| ProductionItem::Project(p.kind))
            .filter(move |item| self.production_cost(city, *item).is_some())
    }

    pub fn city_radius(&self, city: CityId) -> impl Iterator<Item = PlotId> + '_ {
        self.sim
            .state()
            .cities()
            .get(city)
            .filter(|c| c.owner == self.actor)
            .into_iter()
            .flat_map(move |c| self.sim.state().board().geometry().city_plots(c.plot))
    }

    pub fn has_great_people_available(&self) -> bool {
        c6_rules::GreatPersonClass::TIMELINE
            .into_iter()
            .any(|k| self.sim.state().great_people().offer(k).is_some())
    }

    pub fn game_progress_percent(&self) -> i32 {
        let tech = self.player.techs.count() as usize * 100 / self.rules().techs.len().max(1);
        let civic = self.player.civics.count() as usize * 100 / self.rules().civics.len().max(1);
        tech.max(civic).min(100) as i32
    }
}

impl PlayerView<'_> {
    /// Tourism generated by works held by this city, including theming.
    pub fn work_tourism(&self, city: CityId) -> Option<i32> {
        let city = self.own_city(city)?;
        Some(progression::works::owner_output(self.sim.state(), city).1)
    }
}
