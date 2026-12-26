//! Production values use Q8. Keep the production delay distinct from the
//! prerequisite lookahead.
use super::*;
use c6_core::{BuildingKind, DistrictKind, ProjectKind};

pub(super) struct Evaluation<'a> {
    v: &'a PlayerView<'a>,
    c: &'a City,
    military: &'a Military,
    discount: i32,
    horizon: i32,
    production: i32,
}

impl<'a> Evaluation<'a> {
    pub fn new(v: &'a PlayerView<'a>, c: &'a City, military: &'a Military) -> Self {
        let speed = v.game_speed();
        Self {
            v,
            c,
            military,
            discount: speed.inverse_q8(512),
            horizon: speed.adjust(100),
            production: v.city_yields(c.id).production,
        }
    }

    fn delay(&self, item: ProductionItem) -> Option<i32> {
        let cost = self.v.production_cost(self.c.id, item)?;
        let invested = self
            .c
            .suspended
            .iter()
            .find(|q| q.item.shares_progress(item))
            .map_or(0, |q| q.progress);
        if self.production <= 0 {
            return None;
        }
        let mut turns = ((cost - invested - self.c.production_overflow).max(0) + self.production
            - 1)
            / self.production;
        if let ProductionItem::Unit(k) = item {
            let unit = self.v.rules().unit(k);
            if unit.prereq_tech.is_some() || unit.prereq_civic.is_some() {
                turns += 5;
            }
        }
        if self.c.active_order().is_some_and(|q| q.item != item) {
            turns += 10;
        }
        (turns < self.horizon).then_some(turns)
    }

    fn stream(&self, amount: i32, start: i32) -> i32 {
        value::income(amount, self.discount, self.horizon)
            - value::income(amount, self.discount, start)
    }
    pub fn unit(&self, k: UnitKind) -> Option<i32> {
        let income = self.military.unit_income(self.v, self.v.rules().unit(k))?;
        Some(self.stream(income, self.delay(ProductionItem::Unit(k))?))
    }

    pub fn building(&self, k: BuildingKind, item: ProductionItem) -> Option<i32> {
        let turn = self.delay(item)?;
        let r = self.v.rules();
        let b = r.building(k);
        let mut income = value::normalize(b.yields) + 256 * self.v.player().era as i32;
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
            if self.military.major_war {
                urgency += 2 + 4 * i32::from(self.military.threat.is_some());
            }
            if self.military.outmatched {
                urgency *= 2;
            }
            if self.c.has_building(k) && self.c.outer_hp < self.c.outer_max_hp {
                urgency *= 4;
            }
            income += 256 * urgency;
        }
        income += 256 * b.defense;
        if b.work_slots > 0 {
            use c6_state::works::Venue;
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
        income = income * (2 * depth + 1) - 128 * b.maintenance;
        let mut pv = self.stream(income, turn);
        let v = self.v;
        let range = b.regional.as_ref().map_or(0, |g| u32::from(g.range));
        let cities = || {
            v.owned_cities()
                .filter(|(_, c)| v.distance(self.c.plot, c.plot) <= range)
        };
        if b.amenities > 0 {
            let amenity = |city| {
                value::amenity(v, city, 1, self.discount, self.horizon)
                    - value::amenity(v, city, 1, self.discount, turn)
            };
            pv += if range > 1 {
                cities()
                    .map(|(id, _)| amenity(id))
                    .sum::<i32>()
                    .min(50 * 256)
            } else {
                amenity(self.c.id)
            };
        } else if range >= 2 {
            if b.plant
                .as_ref()
                .is_some_and(|plant| v.player().strategic_amount(plant.fuel) <= 0)
            {
                pv = 0;
            } else {
                pv *= cities()
                    .filter(|(id, c)| b.plant.is_none() || *id == self.c.id || !c.fully_powered(r))
                    .count() as i32;
            }
        }
        let demand = i32::from(b.power_demand);
        if demand > 0
            && v.free_city_power(self.c.id)? < i32::from(self.c.required_power(r)) + demand
        {
            let gains = v.strategic_accumulation();
            let mut fuels = c6_core::BitMask64::EMPTY;
            let possible = r
                .buildings
                .iter()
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
        if b.housing > 0 {
            pv += value::housing(v, self.c.id, b.housing, self.discount, self.horizon)
                - value::housing(v, self.c.id, b.housing, self.discount, turn);
        }
        if matches!(item, ProductionItem::RepairBuilding(_)) {
            pv *= 2;
        }
        Some(pv)
    }

    fn competing_adjacency(&self, kind: DistrictKind, plot: PlotId) -> i32 {
        // Other districts can have higher adjacency even before unlock.
        self.v
            .rules()
            .districts
            .iter()
            .filter(|d| {
                d.kind != kind
                    && d.cost > 0
                    && !d.unique
                    && matches!(
                        d.role,
                        DistrictRole::Campus
                            | DistrictRole::HolySite
                            | DistrictRole::CommercialHub
                            | DistrictRole::Harbor
                            | DistrictRole::TheaterSquare
                            | DistrictRole::IndustrialZone
                    )
            })
            .filter(|d| {
                !self
                    .c
                    .districts
                    .iter()
                    .filter_map(|&id| self.v.own_district(id))
                    .any(|other| other.kind == d.kind)
                    && self.v.district_site_valid(self.c.id, d.kind, plot)
            })
            .filter_map(|d| self.v.district_site_yields(d.kind, plot))
            .map(value::normalize)
            .max()
            .unwrap_or(0)
    }

    fn region_coverage(&self, kind: DistrictKind, plot: PlotId) -> Option<i32> {
        let range = self
            .v
            .rules()
            .buildings
            .iter()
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

    pub fn district(
        &self,
        kind: DistrictKind,
        plot: PlotId,
        item: ProductionItem,
        favored: bool,
    ) -> Option<i32> {
        let def = self.v.rules().district(kind);
        if self.military.defensive && !def.defensible {
            return None;
        }
        let turn = self.delay(item)?;
        let tile = self.v.remembered_plot(plot)?;
        if def.coastal_only && tile.feature == c6_rules::Feature::Lake {
            return None;
        }
        use c6_sim::BuilderAction;
        let v = self.v;
        let mut pv = 0;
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
        pv -= value::intact(v, self.c.id, plot, self.discount, turn, self.horizon)?;
        let end = if def.role == DistrictRole::Dam {
            self.horizon
        } else {
            v.improvement_horizon(plot, self.horizon)?
        };
        if end <= turn {
            return Some(pv);
        }
        let chron = self.v.player().era as i32 + 1;
        let mut income = 4 * 256 + 2 * 256 * chron;
        if tile.district_kind == kind {
            income += 4 * 256 * chron;
        }
        if def.defensible {
            income += if def.role == DistrictRole::Center {
                4 * 256
            } else {
                2 * 256
            };
        }
        let adjacency = value::normalize(v.district_site_yields(kind, plot)?);
        income += adjacency;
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
        if def.role == DistrictRole::Harbor && !v.can_train_naval(self.c.id) {
            let first = !v.owned_cities().any(|(id, _)| v.can_train_naval(id));
            income += 5 * 256 * (1 + i32::from(first));
        }
        income -= 128 * def.maintenance;
        income += def
            .person_points
            .iter()
            .map(|(_, points)| 128 * i32::from(*points))
            .sum::<i32>();
        pv +=
            value::income(income, self.discount, end) - value::income(income, self.discount, turn);
        let housing = v.district_site_housing(kind, plot)?;
        if housing > 0 {
            pv += value::housing(v, self.c.id, housing, self.discount, end)
                - value::housing(v, self.c.id, housing, self.discount, turn);
        }
        if matches!(item, ProductionItem::RepairDistrict(_)) {
            if self.c.plot == plot {
                pv += 50_000 * 256;
            }
            pv *= 2;
        }
        Some(if favored { pv * 3 / 2 } else { pv })
    }

    pub fn project(&self, k: ProjectKind) -> Option<i32> {
        let turn = self.delay(ProductionItem::Project(k))?;
        let def = self.v.rules().project(k);
        let mut points = 0;
        if def.repair_outer_defenses {
            let mut count = 0;
            let mut damage = self.c.outer_max_hp - self.c.outer_hp;
            for d in self
                .c
                .districts
                .iter()
                .filter_map(|&d| self.v.own_district(d))
                .filter(|d| d.completed)
            {
                count += 1;
                damage = damage.max(d.outer_max_hp - d.outer_hp);
            }
            points = 10 * i32::from(damage) * count * i32::from(self.c.population);
        }
        if let Some(activity) = &def.activity {
            let progress = self.v.game_progress_percent();
            for &(_, base) in &activity.points {
                let base = i32::from(base);
                let target = base * i32::from(activity.points_target_percent) / 100;
                points += 2 * (base + (target - base) * progress / 100);
            }
        }
        (points > 0).then(|| value::fixed(points.saturating_mul(256), self.discount, turn))
    }
}
