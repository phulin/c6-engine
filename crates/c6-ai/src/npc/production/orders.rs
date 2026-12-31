//! The Build City Building event competes for a military unit or building
//! independently of the district and improvement event trees.
use super::*;
use c6_core::CivicKind;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
enum RequestStage {
    Research,
    Accepted,
    Working,
}

/// Keep only the chosen contract, its retained priority and timeout.
/// The next observation supplies current eligibility and competing bids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct OrderGoal {
    pub(super) city: CityId,
    item: ProductionItem,
    value: i32,
    stage: RequestStage,
    waited: u8,
}

impl OrderGoal {
    fn unlock(self, v: &PlayerView<'_>) -> (Option<TechKind>, Option<CivicKind>) {
        use ProductionItem::*;
        let (t, c) = match self.item {
            Unit(k) => {
                let u = v.rules().unit(k);
                (u.prereq_tech, u.prereq_civic)
            }
            Building(k) | RepairBuilding(k) => {
                let b = v.rules().building(k);
                (b.prereq_tech, b.prereq_civic)
            }
            _ => return (None, None),
        };
        (
            t.filter(|&k| !v.player().has_tech(k)),
            c.filter(|&k| !v.player().has_civic(k)),
        )
    }

    fn matches(self, item: ProductionItem) -> bool {
        self.item.shares_progress(item)
    }

    fn active(self, v: &PlayerView<'_>, forecast: c6_view::ProductionForecast<'_>) -> bool {
        use ProductionItem::*;
        match self.item {
            Unit(k) => v.potential_combat_unit(self.city, k),
            Building(k) | RepairBuilding(k) => forecast.prospective_building(k) == Some(self.item),
            _ => false,
        }
    }

    // Both manager decorators allow five updates after submission.
    // Ongoing work resets the clock. An interrupted build ends its claim.
    fn advance(&mut self, stage: RequestStage, underway: bool) -> bool {
        if self.stage == RequestStage::Working && stage != self.stage {
            return false;
        }
        if self.stage != stage || underway {
            self.waited = 0;
        } else if self.waited >= 5 {
            return false;
        } else {
            self.waited += 1;
        }
        self.stage = stage;
        true
    }
}

impl Contracts {
    pub(super) fn accepted(&self, city: CityId) -> Option<(ProductionItem, i32)> {
        self.orders
            .iter()
            .find(|g| g.city == city && g.stage == RequestStage::Accepted)
            .map(|g| (g.item, g.value))
    }

    pub(in crate::npc) fn order_goals<'a>(
        &'a self,
        v: &'a PlayerView<'_>,
    ) -> impl Iterator<Item = (Option<TechKind>, Option<CivicKind>, i32)> + 'a {
        self.orders.iter().filter_map(move |g| {
            if g.stage != RequestStage::Research || v.own_city(g.city).is_none() {
                return None;
            }
            let (t, c) = g.unlock(v);
            (t.is_some() || c.is_some()).then_some((t, c, g.value))
        })
    }

    pub(super) fn plan_order(
        &mut self,
        v: &PlayerView<'_>,
        city: &City,
        eval: &Evaluation<'_>,
        buildings: &BuildingBids,
    ) {
        use ProductionItem::*;
        use RequestStage::*;
        if let Some(index) = self.orders.iter().position(|g| g.city == city.id) {
            let g = &mut self.orders[index];
            let (tech, civic) = g.unlock(v);
            let underway =
                g.stage == Working && city.active_order().is_some_and(|o| g.matches(o.item));
            let (stage, progress) = if tech.is_some() || civic.is_some() {
                (
                    Research,
                    tech.is_some() && tech == v.player().current_tech
                        || civic.is_some() && civic == v.player().current_civic,
                )
            } else if underway {
                (Working, true)
            } else {
                (Accepted, false)
            };
            if !g.active(v, eval.forecast) || !g.advance(stage, progress) {
                self.orders.remove(index);
            }
            return;
        }
        let mut best = None;
        for b in v.rules().available_buildings() {
            if let Some(score) = buildings.score(b.kind)
                && eval.building_requestable(b)
                && let Some(item) = eval.forecast.prospective_building(b.kind)
            {
                select(&mut best, score, 2, b.collection_index, item);
            }
        }
        for &k in &v.rules().trainable_units {
            let d = v.rules().unit(k);
            if d.melee > 0
                && !d.build_charges
                && !matches!(
                    d.promotion_class,
                    UnitClass::Recon | UnitClass::NavalCarrier
                )
                && let Some(score) = eval.potential_unit(k)
            {
                select(&mut best, score, 1, u16::from(d.collection_index), Unit(k));
            }
        }
        if let Some((score, _, _, item)) = best {
            // Decode Trigger passes whole points to Add Goal Tech and
            // Build Unit. UnitRequestContract::Update can raise this bid.
            let mut goal = OrderGoal {
                city: city.id,
                item,
                value: score / 256 * 256,
                stage: Accepted,
                waited: 0,
            };
            if goal.unlock(v) != (None, None) {
                goal.stage = Research;
            }
            self.orders.push(goal);
        }
    }

    // The economic controller purchases for the accepted request, not
    // whichever unrelated item happens to fit the current balance.
    pub(super) fn purchase(
        &mut self,
        v: &PlayerView<'_>,
        city: CityId,
        budget: &mut Savings,
        buildings: &BuildingBids,
        threatened: bool,
    ) -> Option<CityOrder> {
        let index = self.orders.iter().position(|g| g.city == city)?;
        let goal = self.orders[index];
        if goal.stage != RequestStage::Accepted || goal.unlock(v) != (None, None) {
            return None;
        }
        let emergency = match goal.item {
            ProductionItem::Building(k) => {
                let price = v.purchase_cost(city, goal.item, c6_sim::economy::Currency::Gold)?;
                // Economic::YieldBonus uses last tax income and Q8(-0.2).
                let income = v.player().treasury_income.net / c6_sim::state::income::TICK;
                let bonus = ((-income.min(0) * 51) >> 8).min(9 * 256);
                if i64::from(buildings.score(k)?) < price * (256 + bonus) / 800 {
                    return None;
                }
                false
            }
            ProductionItem::Unit(_) => threatened,
            _ => return None,
        };
        let order = buy(v, budget, city, goal.item, emergency)?;
        self.orders.remove(index);
        Some(order)
    }

    pub(super) fn order_request(
        &mut self,
        v: &PlayerView<'_>,
        city: CityId,
        eval: &Evaluation<'_>,
        buildings: &BuildingBids,
    ) -> Option<(i32, ProductionItem)> {
        use ProductionItem::*;
        let g = self.orders.iter_mut().find(|g| g.city == city)?;
        if g.stage != RequestStage::Accepted || g.unlock(v) != (None, None) {
            return None;
        }
        v.production_cost(city, g.item)?;
        let current = match g.item {
            Building(k) | RepairBuilding(k) => {
                let def = v.rules().building(k);
                if eval.military.defensive && def.defense == 0 && def.outer_defense_hp == 0 {
                    return None;
                }
                buildings.score(k)
            }
            Unit(k) => {
                if eval.military.defensive && v.rules().unit(k).bombard > 0 {
                    return None;
                }
                eval.unit(k)
            }
            _ => return None,
        };
        if let Some(n) = current {
            g.value = g.value.max(n);
        }
        Some((g.value, g.item))
    }

    pub(super) fn started(&mut self, city: CityId, item: ProductionItem) {
        if let Some(g) = self
            .orders
            .iter_mut()
            .find(|g| g.city == city && g.matches(item))
        {
            g.advance(RequestStage::Working, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::values::with_city;
    use super::*;
    use c6_rules::stock_rules;

    #[test]
    fn research_and_production_have_separate_five_update_limits() {
        let mut g = OrderGoal {
            city: CityId::new(1),
            item: ProductionItem::Unit(c6_core::UnitKind::Archer),
            stage: RequestStage::Research,
            waited: 0,
            value: 256,
        };
        for phase in [RequestStage::Research, RequestStage::Accepted] {
            for n in 1..=5 {
                assert!(g.advance(phase, false));
                assert_eq!(g.waited, n);
            }
            let mut expired = g;
            assert!(!expired.advance(phase, false));
            assert!(g.advance(phase, true));
            assert_eq!(g.waited, 0);
            g.waited = 5;
            if phase == RequestStage::Research {
                assert!(g.advance(RequestStage::Accepted, false));
            }
        }
        assert!(g.advance(RequestStage::Working, true));
        assert!(!g.advance(RequestStage::Accepted, false));
    }

    #[test]
    fn retained_research_claim_blocks_a_new_order_until_expiry_and_survives_restore() {
        let r = stock_rules();
        let tech = r.unit(c6_core::UnitKind::Archer).prereq_tech.unwrap();
        with_city(
            |w, _, id| w.clear_city_queue(id),
            |eval| {
                let v = eval.v;
                let c = eval.forecast.city();
                let buildings = BuildingBids::new(eval);
                let mut contracts = Contracts::default();
                contracts.plan_order(v, c, eval, &buildings);
                let alternative = contracts.orders[0];
                assert_ne!(
                    alternative.item,
                    ProductionItem::Unit(c6_core::UnitKind::Archer)
                );
                let claim = OrderGoal {
                    city: c.id,
                    item: ProductionItem::Unit(c6_core::UnitKind::Archer),
                    value: 373 * 256,
                    stage: RequestStage::Research,
                    waited: 4,
                };
                contracts.orders[0] = claim;
                let mut restored: Contracts =
                    bincode::deserialize(&bincode::serialize(&contracts).unwrap()).unwrap();
                for plan in [&mut contracts, &mut restored] {
                    plan.plan_order(v, c, eval, &buildings);
                    assert_eq!(
                        plan.order_goals(v).collect::<Vec<_>>(),
                        [(Some(tech), None, claim.value)]
                    );
                    assert_eq!(plan.order_request(v, c.id, eval, &buildings), None);
                    plan.plan_order(v, c, eval, &buildings);
                    assert!(plan.orders.is_empty());
                    plan.plan_order(v, c, eval, &buildings);
                    assert_eq!(plan.orders, [alternative]);
                }
                assert_eq!(contracts, restored);
            },
        );
    }

    #[test]
    fn locked_goal_becomes_a_single_priority_order_when_research_finishes() {
        let r = stock_rules();
        let tech = r.unit(c6_core::UnitKind::Archer).prereq_tech.unwrap();
        with_city(
            |w, p, id| {
                w.grant_tech(p, tech);
                w.clear_city_queue(id);
            },
            |eval| {
                let v = eval.v;
                let city = eval.forecast.city();
                let buildings = BuildingBids::new(eval);
                let mut plan = Contracts::default();
                let item = ProductionItem::Unit(c6_core::UnitKind::Archer);
                plan.orders.push(OrderGoal {
                    city: city.id,
                    item,
                    value: 500000 * 256,
                    stage: RequestStage::Research,
                    waited: 5,
                });
                plan.plan_order(v, city, eval, &buildings);
                assert_eq!(plan.orders[0].stage, RequestStage::Accepted);
                assert_eq!(
                    plan.order_request(v, city.id, eval, &buildings),
                    Some((500000 * 256, item))
                );
                plan.started(city.id, item);
                assert_eq!(plan.order_request(v, city.id, eval, &buildings), None);
                plan.plan_order(v, city, eval, &buildings);
                assert!(plan.orders.is_empty());
            },
        );
    }
}
