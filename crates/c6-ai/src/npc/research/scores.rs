//! XP2 ValueManager contributions for a single research goal. Values
//! are Q8. The benefits of earlier unlocks are aggregated separately.
use super::*;
use crate::npc::{Sighting, production::Military, tactics::workers, value};
use c6_rules::{Domain, UnitDef, WeaponProject};
use c6_state::{City, ProductionItem};

#[derive(Clone, Copy)]
pub(super) enum Goal {
    Tech(TechKind),
    Civic(CivicKind),
}
impl Goal {
    fn unlocks(self, tech: Option<TechKind>, civic: Option<CivicKind>) -> bool {
        match self {
            Self::Tech(k) => tech == Some(k),
            Self::Civic(k) => civic == Some(k),
        }
    }
}

const ONE: i32 = 256;
pub(super) struct Scores {
    research: Research,
    horizon: i32,
    discount: i32,
    armies: Vec<Military>,
}

impl Scores {
    pub fn new(v: &PlayerView<'_>, memory: &[Sighting], research: Research) -> Self {
        Self {
            research,
            horizon: v.game_speed().adjust(100),
            discount: v.game_speed().inverse_q8(2 * ONE),
            armies: v
                .owned_cities()
                .map(|(_, city)| Military::assess(v, city, memory))
                .collect(),
        }
    }
    fn stream(&self, amount: i32, start: i32) -> i32 {
        value::income(amount, self.discount, self.horizon)
            - value::income(amount, self.discount, start)
    }
    fn bid(
        &self,
        v: &PlayerView<'_>,
        city: &City,
        military: &Military,
        d: &UnitDef,
    ) -> Option<i32> {
        if d.domain == Domain::Sea && !v.can_train_naval(city.id) {
            return None;
        }
        let output = military.unit_income(v, city, d)?;
        let item = ProductionItem::Unit(d.kind);
        let research = &self.research;
        let mut at = d
            .prereq_tech
            .map_or(0, |t| research.tech(v, t))
            .max(d.prereq_civic.map_or(0, |c| research.civic(v, c)))
            + 5;
        if let Some(building) = d.prereq_building
            && !city.has_building(building)
        {
            let b = v.rules().building(building);
            at += b
                .prereq_tech
                .map_or(0, |t| research.tech(v, t))
                .max(b.prereq_civic.map_or(0, |c| research.civic(v, c)));
            let needed = ProductionItem::Building(building);
            at = at.saturating_add(v.production_turns(city.id, needed)?);
            if !city
                .active_order()
                .is_some_and(|q| q.item.shares_progress(needed))
            {
                at = at.saturating_add(10)
            }
        }
        if city
            .active_order()
            .is_some_and(|q| !q.item.shares_progress(item))
        {
            at = at.saturating_add(10)
        }
        at = at.saturating_add(v.production_turns(city.id, item)?);
        (at < self.horizon).then(|| self.stream(output, at))
    }

    fn military(&self, v: &PlayerView<'_>, d: &UnitDef, tech: bool) -> i32 {
        if !d.trainable()
            || d.flags.major_civ_only
            || d.flags.unique && !v.player().unique_units.contains(d.kind.index())
        {
            return 0;
        }
        let mut total = 0;
        let mut count = 0;
        for ((_, city), military) in v.owned_cities().zip(&self.armies) {
            if let Some(bid) = self.bid(v, city, military, d)
                && bid > 0
            {
                total += if tech { bid.min(50 * ONE) } else { bid };
                count += 1;
            }
        }
        let average = total / count.max(1);
        let mut score = average * if tech { 10 } else { 1 };
        for (_, u) in v
            .owned_units()
            .filter(|(_, u)| v.rules().unit(u.kind).upgrade_to == Some(d.kind))
        {
            let price = v.base_upgrade_price(u.kind).unwrap();
            score += (average - (price * 128 / 100) as i32).max(20 * ONE);
        }
        score
    }

    fn projects(&self, v: &PlayerView<'_>, tech: TechKind, turns: i32) -> i32 {
        let mut sum = 0;
        for project in v
            .rules()
            .projects
            .iter()
            .filter(|p| p.prereq_tech == Some(tech))
        {
            let amount = if project.space.is_some() {
                let mut depth = 1;
                let mut parent = project.prerequisite;
                while let Some(id) = parent {
                    depth += 1;
                    parent = v.rules().project(id).prerequisite;
                }
                // Space race weight 100, then the Q8 representation of 0.1.
                100 * depth * depth * 25
            } else {
                ONE
            };
            sum += self.stream(amount, turns);
            if matches!(project.weapon, Some(WeaponProject::Produce(..))) {
                sum += self.stream(25 * ONE, turns)
            }
        }
        sum
    }
    fn resources(&self, v: &PlayerView<'_>, tech: TechKind, turns: i32) -> i32 {
        let mut score = 0;
        for resource in &v.rules().resources {
            let k = resource.kind;
            let valid = |improvement: c6_core::ImprovementKind| {
                let Some(d) = v.rules().improvements.get(improvement.index()) else {
                    return false;
                };
                d.prereq_tech == Some(tech) && d.civilization.is_none() && d.city_state.is_none()
            };
            if !valid(resource.improvement) && !resource.water_improvement.is_some_and(valid) {
                continue;
            }
            if v.owned_cities()
                .flat_map(|(_, c)| &c.territory)
                .any(|&plot| {
                    v.remembered_plot(plot)
                        .is_some_and(|m| m.resource == k && m.improvement.is_none())
                })
            {
                score += workers::resource(v, k, turns, 1)
            }
        }
        score
    }
    pub fn solo(&self, v: &PlayerView<'_>, goal: Goal, turns: i32) -> i32 {
        let tech = matches!(goal, Goal::Tech(_));
        if turns > self.horizon || !tech && turns == self.horizon {
            return -9999 * ONE;
        }
        let r = v.rules();
        let era = v.world_era() as i32;
        let mut score = match goal {
            Goal::Tech(t) => {
                let d = r.tech(t);
                let mut base = 5;
                if t == v.stock_ids().sailing || t == v.stock_ids().celestial_navigation {
                    base += 1
                }
                if d.allows_embark {
                    base += 5
                }
                base *= 1 + (era - d.era as i32).max(0);
                self.stream(base * ONE, turns)
                    + self.projects(v, t, turns)
                    + self.resources(v, t, turns)
            }
            Goal::Civic(c) => {
                let d = r.civic(c);
                let mut base = self.stream(5 * ONE, turns);
                // Government favor is valued on the activation horizon.
                let govt = |favor: i32| self.stream(favor * 179, 0);
                let current = r
                    .governments
                    .get(v.player().government.index())
                    .map_or(0, |g| govt(g.favor));
                for g in r.governments.iter().filter(|g| g.prereq_civic == Some(c)) {
                    let candidate = govt(g.favor);
                    base += (candidate - current).max(candidate / 2);
                }
                base *= (era - d.era as i32).max(1);
                if d.unlocks_formation.is_some() {
                    base += 100 * ONE
                }
                // The policy contribution has a floor even for an empty list.
                base + 20 * ONE
            }
        };
        for d in &r.units {
            if goal.unlocks(d.prereq_tech, d.prereq_civic) {
                score += self.military(v, d, tech)
            }
        }
        for d in &r.buildings {
            if !d.unique && !d.worship && goal.unlocks(d.prereq_tech, d.prereq_civic) {
                score += self.stream(128, turns)
            }
        }
        for d in &r.wonders {
            if goal.unlocks(d.prereq_tech, d.prereq_civic) {
                score += self.stream(ONE, turns)
            }
        }
        for d in &r.districts {
            if !d.unique && goal.unlocks(d.prereq_tech, d.prereq_civic) {
                score += self.stream(2 * ONE, turns)
            }
        }
        score
    }
}
