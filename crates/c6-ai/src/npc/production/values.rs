//! Production values use Q8. Keep the production delay distinct from the
//! prerequisite lookahead.
mod buildings;
mod effects;
#[cfg(test)]
mod independent;
use super::*;
pub(super) use buildings::BuildingBids;
use c6_core::{BuildingKind, DistrictKind, ProjectKind};
#[cfg(test)]
pub(super) use effects::tests::with_city;

use crate::npc::development::Research;

// Off-turn prices survive save/resume and changes to labor and the live roster.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::npc) struct CityBids {
    pub(in crate::npc) city: CityId,
    pub(in crate::npc) generation: u32,
    pub(in crate::npc) best_purchase: Option<PlotId>,
    pub(super) curve: Vec<value::Boundary>,
    buildings: BuildingBids,
    items: Vec<(ProductionItem, i32)>,
}
pub(in crate::npc) struct Evaluation<'a> {
    bids: Option<&'a CityBids>,
    targets: Option<&'a crate::npc::CityTargets>,
    gold_bonus: i64,
    curve: Option<&'a [value::Boundary]>,
    pub(super) v: &'a PlayerView<'a>,
    c: &'a City,
    pub(in crate::npc) military: Military,
    pub(in crate::npc) forecast: c6_view::ProductionForecast<'a>,
    outputs: &'a [c6_view::ProductionForecast<'a>],
    research: Research<'a>,
    discount: i32,
    horizon: i32,
    production: i32,
    best_trade: i32,
}

impl<'a> Evaluation<'a> {
    pub fn new(
        v: &'a PlayerView<'a>,
        forecast: c6_view::ProductionForecast<'a>,
        outputs: &'a [c6_view::ProductionForecast<'a>],
        research: Research<'a>,
        military: Military,
        best_trade: i32,
    ) -> Self {
        let speed = v.game_speed();
        Self {
            bids: None,
            targets: None,
            gold_bonus: gold_bonus(v),
            curve: None,
            v,
            c: forecast.city(),
            research,
            outputs,
            forecast,
            military,
            best_trade,
            discount: speed.inverse_q8(512),
            horizon: speed.adjust(100),
            production: forecast.yields().production,
        }
    }

    pub(super) fn priced(mut self, prices: &'a [CityBids]) -> Self {
        self.bids = prices
            .iter()
            .find(|b| b.city == self.c.id && b.generation == self.c.ownership_generation);
        self
    }
    pub(super) fn off_turn(
        mut self,
        previous: &'a [CityBids],
        bonus: i64,
        targets: &'a crate::npc::CityTargets,
    ) -> CityBids {
        self.gold_bonus = bonus;
        self.targets = Some(targets);
        self.curve = Some(
            previous
                .iter()
                .find(|b| b.city == self.c.id && b.generation == self.c.ownership_generation)
                .map_or(&[], |b| b.curve.as_slice()),
        );
        let buildings = BuildingBids::new(&self);
        let mut items = Vec::new();
        for item in self
            .v
            .iter_city_construction(self.c.id)
            .filter(|i| matches!(i, ProductionItem::Unit(_)))
            .chain(self.v.project_bids(self.c.id))
        {
            let score = match item {
                ProductionItem::Unit(k) => self.unit(k),
                ProductionItem::Project(k) => self.project(k),
                _ => None,
            };
            if let Some(score) = score {
                items.push((item, score));
            }
        }
        district_bids(self.v, self.c, &self, &buildings, |k, p, n| {
            items.push((district_item(self.v.own_district_at(p), k, p), n))
        });
        CityBids {
            city: self.c.id,
            best_purchase: crate::npc::tactics::workers::best_purchase(
                self.v,
                &self.military,
                self.c.id,
            ),
            generation: self.c.ownership_generation,
            curve: value::Housing::forecast(self.v, self.forecast).boundaries(),
            buildings,
            items,
        }
    }
    fn score(&self, item: ProductionItem, compute: impl FnOnce() -> Option<i32>) -> Option<i32> {
        match self.bids {
            Some(b) => b.items.iter().find(|x| x.0 == item).map(|x| x.1),
            None => compute(),
        }
    }
    fn gold(&self, n: i32) -> i32 {
        value::weighted_gold(self.gold_bonus, n)
    }
    fn yields(&self, y: c6_core::Yields) -> i32 {
        value::weighted_yields(self.gold_bonus, y)
    }
    fn housing(&self, delta: i32, start: i32, end: i32) -> i32 {
        let h = value::Housing::forecast(self.v, self.forecast);
        match self.curve {
            None => h.interval(delta, self.discount, start, end),
            Some(curve) => h.with_curve(curve, delta, self.discount, start, end),
        }
    }
    fn delay(&self, item: ProductionItem) -> Option<i32> {
        if let ProductionItem::District { kind, plot } = item {
            self.v
                .production_cost(self.c.id, item)
                .or_else(|| self.v.district_forecast_cost(self.c.id, kind, plot))?
        } else {
            self.v.production_cost(self.c.id, item)?
        };
        let mut turns = self.forecast.estimate(item, 0)?;
        if let ProductionItem::District { kind, .. } = item {
            let d = self.v.rules().district(kind);
            let research = self.research;
            turns += d
                .prereq_tech
                .map_or(0, |t| research.tech(self.v, t))
                .max(d.prereq_civic.map_or(0, |c| research.civic(self.v, c)));
        }
        (turns < self.horizon).then_some(turns)
    }

    fn stream(&self, amount: i32, start: i32) -> i32 {
        value::income(amount, self.discount, self.horizon)
            - value::income(amount, self.discount, start)
    }
    /// A Trader has an instantaneous valuation at completion. Capacity
    /// grants instead add up to 30 turns of discounted income.
    pub(in crate::npc) fn trade_route(&self, extra: i32, start: i32, end: i32) -> i32 {
        let count = self
            .v
            .owned_units()
            .filter(|(_, u)| self.v.rules().unit(u.kind).flags.is_trader)
            .count() as i32;
        if count >= self.v.trade_capacity() as i32 + extra {
            return 0;
        }
        let end = end.min(start + 30);
        let pv = if end == start {
            value::fixed(self.best_trade, self.discount, start)
        } else {
            value::income(self.best_trade, self.discount, end)
                - value::income(self.best_trade, self.discount, start)
        };
        // NPCs have no dedication awarding era score per completed route.
        4 * pv
    }

    // UnitRequestContract::Validate checks the unformed unit and its
    // ten-turn training limit separately from the tree's waiting clock.
    pub(super) fn assault_bid(&self, k: UnitKind, bid: i32) -> Option<i32> {
        let d = self.v.rules().unit(k);
        if self.military.defensive
            && (d.melee == 0 || d.bombard > 0 || d.promotion_class == UnitClass::Recon)
        {
            return None;
        }
        let item = ProductionItem::Unit(k);
        self.v.production_cost(self.c.id, item)?;
        (d.promotion_class == UnitClass::AirBomber || self.forecast.turns(item)? <= 10)
            .then(|| bid.max(self.unit(k).unwrap_or(0)))
    }

    pub fn unit(&self, k: UnitKind) -> Option<i32> {
        self.score(ProductionItem::Unit(k), || {
            self.v.production_cost(self.c.id, ProductionItem::Unit(k))?;
            self.unit_value(k, None)
        })
    }

    /// CityPlotEvaluation also computes bids for units with pending
    /// prerequisites. QueueNextBuild separately filters legal orders.
    pub fn potential_unit(&self, k: UnitKind) -> Option<i32> {
        self.v.potential_combat_unit(self.c.id, k).then_some(())?;
        self.unit_value(k, Some(&self.research))
    }
    fn unit_value(&self, k: UnitKind, research: Option<&Research>) -> Option<i32> {
        let u = self.v.rules().unit(k);
        // The prerequisite building loop takes a minimum initialized at zero.
        // A missing building adds no positive delay to a unit forecast.
        let tech = u
            .prereq_tech
            .map_or(0, |t| 5 + research.map_or(0, |r| r.tech(self.v, t)));
        let civic = u
            .prereq_civic
            .map_or(0, |c| 5 + research.map_or(0, |r| r.civic(self.v, c)));
        let switching = self
            .c
            .active_order()
            .is_some_and(|q| q.item.unit() != Some(k));
        let delay = tech.max(civic) + 10 * i32::from(switching);
        if delay >= self.horizon {
            return None;
        }
        let turn = self
            .forecast
            .turns(ProductionItem::Unit(k))?
            .saturating_add(delay);
        if turn >= self.horizon {
            return None;
        }
        self.unit_at(k, turn)
    }

    fn unit_at(&self, k: UnitKind, turn: i32) -> Option<i32> {
        let u = self.v.rules().unit(k);
        let income = if u.flags.is_trader {
            if !self.military.major_war && self.v.player().units.len() >= 6 {
                return None;
            }
            self.trade_route(0, turn, turn) * self.v.trained_copies(self.c.id, k)?
        } else {
            self.military.unit_income(self.v, self.c, u)?
        };
        let convoy =
            if k == UnitKind::SupplyConvoy && !self.v.owned_units().any(|(_, u)| u.kind == k) {
                self.v
                    .units_in_slot_order()
                    .take(51)
                    .filter(|(_, u)| {
                        let d = self.v.rules().unit(u.kind);
                        d.domain == c6_rules::Domain::Land && d.is_combat()
                    })
                    .filter_map(|(id, _)| self.v.current_unit_cost(id))
                    .map(|cost| (0.33_f32 * cost as f32) as i32 * 256)
                    .max()
                    .unwrap_or(0)
            } else {
                0
            };
        Some(self.stream(income, turn) + convoy)
    }

    fn building_at(&self, k: BuildingKind, turn: i32, repair: bool) -> i32 {
        let r = self.v.rules();
        let b = r.building(k);
        let mut income = self.yields(
            self.forecast
                .building_output_before_happiness(k)
                .unwrap_or(b.yields),
        );
        if self.building_era_bonus_applies(b) {
            income += 256 * self.v.player().era as i32;
        }
        income += b
            .person_points
            .iter()
            .map(|(_, points)| 128 * i32::from(*points))
            .sum::<i32>();
        if b.outer_defense_hp > 0 {
            let mut urgency = 1
                + i32::from(self.c.population / 5)
                + i32::from(self.c.districts.len() >= 2)
                + 2 * i32::from(self.c.id == self.v.player().capital)
                + i32::from(self.v.owns_wonder_in(self.c.id))
                + self.military.threat.unwrap_or(0);
            // Only the numeric priority is local. The wartime bonus
            // checks all cities and stacks once, even for a safe center.
            let (war, outmatched) = self.v.minor_wall_pressure(self.c.id).unwrap_or_default();
            if war {
                urgency += 2 + 4 * i32::from(self.military.any_threat);
            }
            if outmatched {
                urgency *= 2;
            }
            if self.c.has_building(k) && self.c.outer_hp < self.c.outer_max_hp {
                urgency *= 4;
            }
            income += 256 * urgency;
        }
        income += 256 * b.defense;
        if b.work_slots > 0 {
            use c6_sim::state::works::Venue;
            let available = self.v.iter_work_slots().any(|slot| {
                let collection = match slot.venue {
                    Venue::Building(id) => r.building(id).collection,
                    Venue::Wonder(id) => r.wonder(id).collection,
                };
                collection == b.collection
                    && self
                        .v
                        .owned_cities()
                        .any(|(id, c)| id == slot.city && !c.works.iter().any(|w| w.slot == slot))
            });
            // Every standard Great Work pseudo-yield is ten.
            let mut slots = i32::from(b.work_slots) * 256 * 35 / 100;
            if available {
                slots = slots * 80 / 100;
            }
            income += slots * 10;
        }
        let mut prereq = b.prereq_building;
        let mut depth = 0;
        while let Some(kind) = prereq {
            depth += 1;
            prereq = r.building(kind).prereq_building;
        }
        income = income * (2 * depth + 1) - self.gold(256 * b.maintenance);
        let mut pv = self.stream(income, turn);
        let v = self.v;
        let range = b.regional.as_ref().map_or(0, |g| u32::from(g.range));
        let cities = || {
            self.outputs
                .iter()
                .copied()
                .filter(|c| v.distance(self.c.plot, c.city().plot) <= range)
        };
        if b.amenities > 0 {
            let amenity = |city| {
                value::amenity(city, 1, self.discount, self.horizon)
                    - value::amenity(city, 1, self.discount, turn)
            };
            pv += if range > 1 {
                cities().map(amenity).sum::<i32>().min(50 * 256)
            } else {
                amenity(self.forecast)
            };
        } else if range >= 2 {
            if b.plant
                .as_ref()
                .is_some_and(|plant| v.available_strategic_resource(plant.fuel) <= 0)
            {
                pv = 0;
            } else {
                pv *= cities()
                    .filter(|f| {
                        b.plant.is_none() || f.city().id == self.c.id || !f.city().fully_powered(r)
                    })
                    .count() as i32;
            }
        }
        let demand = i32::from(b.power_demand);
        if demand > 0
            && v.free_city_power(self.c.id).unwrap_or(0)
                < i32::from(self.c.required_power(r)) + demand
        {
            let gains = v.strategic_accumulation();
            let mut fuels = c6_core::BitMask64::EMPTY;
            let possible = r
                .available_buildings()
                .filter_map(|b| b.plant.as_ref())
                .filter_map(|plant| {
                    let i = plant.fuel.index();
                    if fuels.contains(i) {
                        return None;
                    }
                    fuels.insert(i);
                    Some(gains[i].max(0) * i32::from(plant.output_per_fuel))
                })
                .sum::<i32>();
            if possible < demand {
                pv -= self.stream(self.production * 128 / 100, turn);
            }
        }
        if b.blocks_coastal_flooding {
            let mut flood = 0;
            for &plot in &self.c.territory {
                if v.lowland(plot).is_some() && v.submerged(plot) == Some(false) {
                    flood += 100;
                    if v.remembered_plot(plot)
                        .is_some_and(|p| p.district_kind.is_some())
                    {
                        flood += 1500;
                    }
                }
            }
            if flood == 0 {
                pv = 0;
            } else {
                pv += flood * 256;
            }
        }
        for unit in r
            .units
            .iter()
            .filter(|u| u.prereq_building == Some(k) && u.kind != UnitKind::Archaeologist)
        {
            pv += self.unit_at(unit.kind, turn).unwrap_or(-9999 * 256);
        }
        if b.housing > 0 {
            pv += self.housing(b.housing, turn, self.horizon);
        }
        pv += self.building_effects(b, turn);
        if repair {
            pv *= 2;
        }
        pv
    }

    fn competing_adjacency(&self, kind: DistrictKind, plot: PlotId) -> i32 {
        // Other districts can have higher adjacency even before unlock.
        self.v
            .rules()
            .available_districts()
            .filter(|d| d.kind != kind)
            .filter(|d| {
                !self
                    .c
                    .districts
                    .iter()
                    .filter_map(|&id| self.v.own_district(id))
                    .any(|other| {
                        other.kind == d.kind
                            || self.v.rules().district(other.kind).replaces == Some(d.kind)
                    })
                    && self.v.district_site_valid(self.c.id, d.kind, plot)
            })
            .filter_map(|d| self.v.district_site_yields(d.kind, plot))
            .map(|y| self.yields(y))
            .max()
            .unwrap_or(0)
    }

    fn region_coverage(&self, kind: DistrictKind, plot: PlotId) -> Option<i32> {
        let range = self
            .v
            .rules()
            .available_buildings()
            .filter(|b| b.district == kind && !b.unique)
            .filter_map(|b| b.regional.as_ref().map(|a| u32::from(a.range)))
            .max()
            .filter(|&n| n > 0)?;
        let extra = self
            .v
            .owned_cities()
            .filter(|(id, c)| {
                *id != self.c.id
                    && self.v.distance(plot, c.plot) <= range
                    && !self
                        .v
                        .owned_cities()
                        .flat_map(|(_, c)| &c.districts)
                        .filter_map(|&id| self.v.own_district(id))
                        .any(|d| d.kind == kind && self.v.distance(d.plot, c.plot) <= range)
            })
            .count();
        Some(extra as i32 + 1)
    }

    pub(super) fn district(
        &self,
        kind: DistrictKind,
        plot: PlotId,
        item: ProductionItem,
        scoring: DistrictScoring<'_>,
    ) -> Option<i32> {
        self.score(item, || {
            let def = self.v.rules().district(kind);
            let turn = self.delay(item)?;
            let tile = self.v.remembered_plot(plot)?;
            if def.coastal_only && tile.feature == c6_rules::Feature::Lake {
                return None;
            }
            use c6_sim::BuilderAction;
            let v = self.v;
            let mut pv = if tile.owner().is_none() {
                -value::fixed(
                    v.npc_plot_price(self.c.id, plot)? * 128,
                    self.discount,
                    turn,
                )
            } else {
                0
            };
            if !def.requires_forest && tile.feature != c6_rules::Feature::None {
                pv += value::harvest(
                    v,
                    plot,
                    BuilderAction::RemoveFeature,
                    self.discount,
                    turn,
                    self.horizon,
                )
                .unwrap_or(0);
            }
            if tile.resource.is_some() {
                pv += value::harvest(
                    v,
                    plot,
                    BuilderAction::HarvestResource,
                    self.discount,
                    turn,
                    self.horizon,
                )?;
            }
            pv -= value::intact(
                v,
                || value::Housing::forecast(v, self.forecast),
                plot,
                self.discount,
                turn,
                self.horizon,
            )?;
            let end = if def.role == DistrictRole::Dam {
                self.horizon
            } else {
                v.improvement_horizon(plot, self.horizon)?
            };
            let finalize = |mut pv: i32| {
                if matches!(item, ProductionItem::RepairDistrict(_)) {
                    if self.c.plot == plot {
                        pv += 50_000 * 256;
                    }
                    pv *= 2;
                }
                if scoring.favored == Some(kind) {
                    pv = pv * 3 / 2;
                }
                // Building bids are attributed after CityPlotEvaluation
                // applies the repair and preference factors to the site.
                if pv > 0 {
                    let bonus = scoring.buildings.districts[kind.index()];
                    if bonus > 0 && plot == self.c.plot {
                        pv = 0;
                    }
                    pv += bonus;
                }
                pv
            };
            if end <= turn {
                return Some(finalize(pv));
            }
            let chron = self.v.player().era as i32 + 1;
            // GrandStrategic::PseudoYieldBonus adds half the era chronology
            // before ValueManager applies its open-capacity and repair bonuses.
            let base = 4 * 256 + 2 * 256 * chron;
            let mut income = base;
            if !def.specialty || scoring.open_slot {
                income += base * chron / 2;
            }
            if tile.district_kind == kind {
                income += base * chron;
            }
            if def.defensible {
                income += if def.role == DistrictRole::Center {
                    4 * 256
                } else {
                    2 * 256
                };
            }
            let adjacency = self.yields(v.district_site_yields(kind, plot)?);
            income += adjacency;
            if tile.owner().is_some() {
                income += self.yields(v.district_base_yields(kind, plot));
            }
            if def.role != DistrictRole::Aqueduct {
                let other = self.competing_adjacency(kind, plot);
                if other > adjacency {
                    income -= other;
                }
            }
            if let Some(covered) = self.region_coverage(kind, plot) {
                income = income * covered / 2;
            }
            if def.appeal != 0
                && v.neighbors(plot)
                    .into_iter()
                    .filter(|p| p.is_some())
                    .filter_map(|p| v.remembered_plot(p))
                    .any(|p| {
                        p.district_kind.is_some() && v.rules().district(p.district_kind).housing > 0
                    })
            {
                income += 128 * i32::from(def.appeal);
            }
            let domain = match def.role {
                DistrictRole::Encampment => Some(c6_rules::Domain::Land),
                DistrictRole::Harbor => Some(c6_rules::Domain::Sea),
                DistrictRole::Aerodrome => Some(c6_rules::Domain::Air),
                _ => None,
            };
            if let Some(domain) = domain {
                use c6_rules::Domain::*;
                let can_train = |id| match domain {
                    Land => true,
                    Sea => v.can_train_naval(id),
                    Air => v.aerodrome_capacity(id).is_some_and(|(_, n)| n > 0),
                };
                let known = v.owned_cities().any(|(id, _)| can_train(id));
                if !can_train(self.c.id) {
                    income += 5
                        * (1 + i32::from(!known))
                        * match domain {
                            Sea => {
                                if self.military.naval {
                                    384
                                } else {
                                    0
                                }
                            }
                            Air => 3 * 256,
                            Land => 256,
                        };
                }
                for d in &v.rules().units {
                    if if known {
                        d.prereq_resource
                            .is_some_and(|r| v.available_strategic_resource(r) == 1)
                    } else {
                        d.domain == domain
                    } {
                        pv += self.potential_unit(d.kind).unwrap_or(0).max(0);
                    }
                }
            }
            income -= self.gold(256 * def.maintenance);
            income += def
                .person_points
                .iter()
                .map(|(_, points)| 128 * i32::from(*points))
                .sum::<i32>();
            pv += value::income(income, self.discount, end)
                - value::income(income, self.discount, turn);
            let change = self.yields(v.district_neighbor_change(kind, plot)?);
            pv += value::income(change, self.discount, end)
                - value::income(change, self.discount, turn);
            let housing = v.district_site_housing(kind, plot)?;
            if housing > 0 {
                pv += self.housing(housing, turn, end);
            }
            pv += self.formation_value(&def.modifiers);
            Some(finalize(pv))
        })
    }

    pub fn project(&self, k: ProjectKind) -> Option<i32> {
        self.score(ProductionItem::Project(k), || {
            let turns = self.forecast.estimate(ProductionItem::Project(k), 0)?;
            self.project_at(k, turns, self.horizon)
        })
    }

    fn project_at(&self, k: ProjectKind, turn: i32, end: i32) -> Option<i32> {
        use c6_rules::{PlantProject, SpaceProject, WeaponProject};
        use c6_sim::state::congress::Stage;
        let v = self.v;
        let r = v.rules();
        let def = r.project(k);
        let space = &v.player().space;
        if turn >= end
            || def.once_per_player
                && (def
                    .space
                    .is_some_and(|m| space.space_stage > m.required_stage())
                    || matches!(def.weapon,Some(WeaponProject::Unlock(device)) if v.player().arsenal.weapon_programs[device as usize]))
        {
            return None;
        }
        let mut points = 0;
        // XP2 includes each descendant at a floor of 200, even when
        // its completion lies beyond the current forecast horizon.
        for child in r.available_projects().filter(|p| p.prerequisite == Some(k)) {
            let future = self
                .forecast
                .turns(ProductionItem::Project(child.kind))
                .and_then(|delay| self.project_at(child.kind, turn + delay, end));
            points += future.unwrap_or(0).max(200 * 256);
            if matches!(child.weapon, Some(WeaponProject::Produce(..)))
                || matches!(child.space, Some(SpaceProject::LagrangeLaser(_)))
            {
                let base = 25 * 256;
                let weight = base + 25 * 128 * self.military.major_wars;
                points += 250 * weight + 500 * (weight - base);
            }
        }
        if let Some(mission) = def.space {
            let level = i32::from(mission.required_stage()) + 1;
            let advanced = i32::from(space.space_stage)
                + i32::from(space.lagrange_lasers > 0)
                + i32::from(v.owned_cities().any(|(_, c)| c.terrestrial_lasers > 0));
            points += 100 * 256 * (level * level + advanced);
        }
        if let Some(activity) = &def.activity {
            let progress = v.game_progress_percent();
            for &(_, base) in &activity.points {
                let base = i32::from(base);
                let target = base * i32::from(activity.points_target_percent) / 100;
                points += 2 * 256 * (base + (target - base) * progress / 100);
            }
        }
        if def.repair_outer_defenses {
            let mut count = 0;
            let mut damage = self.c.outer_max_hp - self.c.outer_hp;
            for d in self
                .c
                .districts
                .iter()
                .filter_map(|&id| v.own_district(id))
                .filter(|d| d.completed)
            {
                count += 1;
                damage = damage.max(d.outer_max_hp - d.outer_hp);
            }
            points +=
                (10 * i32::from(damage) * count * i32::from(self.c.population)).saturating_mul(256);
        }
        let mut emergencies = 0;
        if def.aid_score != 0 {
            emergencies += v
                .emergencies()
                .filter(|e| {
                    e.key.kind.aid() && e.stage == Stage::Active && e.score(v.actor()).is_some()
                })
                .count() as i32;
        }
        if let Some((kind, _)) = def.competition {
            emergencies += v
                .competitions()
                .filter(|e| {
                    e.kind == kind && e.stage == Stage::Active && e.score(v.actor()).is_some()
                })
                .count() as i32;
        }
        points += 50 * 256 * (1 + v.player().era as i32) * emergencies;
        let mut pv = value::fixed(points, self.discount, turn);
        if k == ProjectKind::EarthSatellite {
            // ExploreMapEffect rounds the two discounted amounts separately.
            for ticks in [
                (v.plot_count() - v.player().discovered.iter_ones().count()) as i32 * 256,
                (v.plot_count() - v.player().visible.iter_ones().count()) as i32 * 128,
            ] {
                pv += c6_core::Q8::floor_whole(value::fixed(ticks, self.discount, turn));
            }
        }
        if def.citizen_pressure_q8 != 0 && v.current_loyalty_rate_q8(self.c.id)? < 0 {
            let rate = i32::from(def.citizen_pressure_q8) * i32::from(self.c.population);
            pv += value::income(rate, self.discount, turn) - value::income(rate, self.discount, 0);
        }
        if let Some(PlantProject::Recommission(_)) = def.plant
            && let Some((chance, pressure)) = v.reactor_risk(self.c.id)
            && let Some(worth) = self
                .targets
                .and_then(|t| t.own_value(v, self.c.id, pressure))
        {
            let rate = (((i64::from(chance) * 2 >> 8) * i64::from(worth)) >> 8) as i32;
            pv += c6_core::Q8::floor_whole(
                value::income(rate, self.discount, end) - value::income(rate, self.discount, turn),
            );
        }
        if let Some(PlantProject::Convert { create, consume }) = def.plant {
            pv += self.building_at(create, turn, false);
            let mut any = false;
            for k in consume {
                if self.c.has_building(k) {
                    any = true;
                    pv -= self.building_at(k, turn, false);
                }
            }
            if !any {
                return None;
            }
        }
        Some(pv)
    }
}

#[cfg(test)]
mod assaults {
    use super::*;

    #[test]
    fn duel_minors_do_not_plan_an_aerodrome_or_an_armory_district() {
        use c6_rules::CityState::{Bologna, MohenjoDaro};
        for minor in [MohenjoDaro, Bologna] {
            with_city(
                |w, actor, _| {
                    w.set_city_state_identity(actor, Some(minor));
                },
                |eval| {
                    let buildings = BuildingBids::new(eval);
                    let plan = DistrictScoring::new(eval.forecast, eval.v, &buildings);
                    let rules = eval.v.rules();
                    assert!(plan.considers(rules.district(plan.favored.unwrap())));
                    for role in [DistrictRole::Aerodrome, DistrictRole::Encampment] {
                        let district = rules
                            .available_districts()
                            .find(|d| d.role == role && !d.unique)
                            .unwrap();
                        assert!(!plan.considers(district));
                    }
                },
            );
        }
    }

    #[test]
    fn requested_support_checks_unlock_and_single_unit_training_time_before_competing() {
        for (masonry, overflow, valid) in
            [(false, 6400, false), (true, 0, false), (true, 6400, true)]
        {
            with_city(
                |w, actor, city| {
                    if masonry {
                        w.grant_tech(actor, c6_core::TechKind::Masonry);
                    }
                    w.set_city_production_overflow_stored(city, overflow);
                },
                |eval| {
                    let ram = c6_core::UnitKind::BatteringRam;
                    assert_eq!(
                        eval.assault_bid(ram, 8000),
                        valid.then(|| 8000.max(eval.unit(ram).unwrap()))
                    );
                    let mut military = eval.military.clone();
                    military.defensive = true;
                    let defense = Evaluation::new(
                        eval.v,
                        eval.forecast,
                        eval.outputs,
                        eval.research,
                        military,
                        0,
                    );
                    assert!(defense.assault_bid(ram, 8000).is_none());
                },
            );
        }
    }

    #[test]
    fn retained_reinforcement_must_still_be_available_and_match_the_request() {
        with_city(
            |w, actor, _| {
                w.grant_tech(actor, c6_core::TechKind::Masonry);
            },
            |eval| {
                let request = |previous| {
                    eval.military
                        .reinforcement(eval.v, c6_core::PlayerId::new(1), previous, |k| {
                            if k == c6_core::UnitKind::Warrior {
                                Some(false)
                            } else if k == c6_core::UnitKind::BatteringRam {
                                Some(true)
                            } else {
                                None
                            }
                        })
                };
                assert_eq!(request(None), Some(c6_core::UnitKind::BatteringRam));
                assert_eq!(
                    request(Some(c6_core::UnitKind::Warrior)),
                    Some(c6_core::UnitKind::Warrior)
                );
                assert_eq!(
                    request(Some(c6_core::UnitKind::Slinger)),
                    Some(c6_core::UnitKind::BatteringRam)
                );
            },
        );
    }
}
