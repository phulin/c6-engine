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
        let mut prereq = b.prereq_building;
        let mut depth = 0;
        while let Some(kind) = prereq {
            depth += 1;
            prereq = r.building(kind).prereq_building;
        }
        income = income * (2 * depth + 1) - 128 * b.maintenance;
        let mut pv = self.stream(income, turn);
        if b.housing > 0 {
            pv += value::housing(self.v, self.c.id, b.housing, self.discount, self.horizon)
                - value::housing(self.v, self.c.id, b.housing, self.discount, turn);
        }
        if b.amenities > 0 {
            let bonus = value::amenity(self.v, self.c.id, 1, self.discount, self.horizon)
                - value::amenity(self.v, self.c.id, 1, self.discount, turn);
            pv += if b.regional.is_some() {
                bonus.min(50 * 256)
            } else {
                bonus
            };
        }
        if matches!(item, ProductionItem::RepairBuilding(_)) {
            pv *= 2;
        }
        Some(pv)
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
        let chron = self.v.player().era as i32 + 1;
        let mut income = 4 * 256 + 2 * 256 * chron - 128 * def.maintenance;
        if tile.district_kind == kind {
            income += 4 * 256 * chron;
        }
        if def.defensible {
            income += 2 * 256;
        }
        if self
            .v
            .rules()
            .buildings
            .iter()
            .any(|b| b.district == kind && b.regional.is_some())
        {
            income /= 2;
        }
        income += def
            .person_points
            .iter()
            .map(|(_, points)| 128 * i32::from(*points))
            .sum::<i32>();
        income += value::normalize(self.v.district_site_yields(kind, plot)?);
        if tile.improvement.is_some() && !tile.improvement_pillaged {
            income -= value::normalize(self.v.rules().improvement(tile.improvement).yields);
        }
        let mut pv = self.stream(income, turn);
        if def.housing > 0 {
            pv += value::housing(self.v, self.c.id, def.housing, self.discount, self.horizon)
                - value::housing(self.v, self.c.id, def.housing, self.discount, turn);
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
        (points > 0).then(|| fixed(points.saturating_mul(256), self.discount, turn))
    }
}

// ValueManager::DiscountFixedAmount, including Q8 truncation of 0.01 and -1/6.
fn fixed(amount: i32, discount: i32, turns: i32) -> i32 {
    let multiply = |a: i32, b: i32| ((i64::from(a) * i64::from(b)) >> 8) as i32;
    let linear = multiply(discount * turns, 2);
    let quadratic = multiply(multiply(linear, discount) * (turns - 1), 2);
    let cubic = multiply(multiply(quadratic, discount) * (turns - 2), 2);
    let base = 256 - linear + quadratic / 2 + multiply(cubic, -42);
    if (0..=256).contains(&base) {
        multiply(amount, base)
    } else {
        0
    }
}
