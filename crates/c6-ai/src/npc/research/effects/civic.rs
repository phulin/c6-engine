//! Additional policy and government analyzers. XP2 accumulates integral
//! points for each subject, after discounting the individual income streams.
use super::*;
use crate::npc::{development::Research, production::Military, tactics::workers};
use c6_sim::state::ProductionItem;
impl Effects<'_> {
    pub(super) fn civic_effect(&self, m: &ModifierDef, h: i32) -> i32 {
        use Channel::*;
        use ModifierOp::*;
        let v = self.view;
        let r = v.rules();
        let cities = || self.cities.iter().take(51);
        let resource = |k, count| {
            whole(workers::resource_at(
                v,
                k,
                0,
                count,
                self.cities.iter().map(|o| o.forecast),
                self.discount,
                h,
                None,
            ))
        };
        match (&m.channel, &m.op) {
            (OuterDefenseStrength, Add(n)) => {
                cities().filter(|o| o.city.outer_max_hp > 0).count() as i32 * n * ONE
            }
            (RangedStrikeStrength, Add(n)) => cities()
                .filter(|o| o.city.outer_max_hp > 0)
                .filter_map(|o| v.own_ranged_strength(o.city.id))
                .map(|s| s.max(0) * n / 100 * ONE)
                .sum(),
            (InfluencePercent, AddPercent(n)) => whole(
                self.stream(
                    r.governments
                        .get(v.player().government.index())
                        .map_or(0, |g| i32::from(g.influence))
                        * 128
                        * n
                        / 100,
                    h,
                ),
            ),
            (_, SetFlag(c6_rules::RuleFlag::CityStateOpenBorders)) => {
                v.npc_open_borders_value() * ONE
            }
            (UpgradeGoldDiscount, AddPercent(n)) => v
                .units_in_slot_order()
                .filter_map(|(id, _)| v.upgrade_terms(id))
                .map(|price| whole(value::gold(v, q8(price as i32) * n / 100) * 3 / 4))
                .sum(),
            (ExperiencePercent, AddPercent(n)) => v
                .units_in_slot_order()
                .take(51)
                .filter(|(_, u)| {
                    let d = r.unit(u.kind);
                    d.is_combat()
                        && match m.predicate {
                            Predicate::Always => true,
                            Predicate::UnitClass(k) => k == d.promotion_class,
                            _ => false,
                        }
                })
                .map(|(_, u)| {
                    whole(value::income(
                        n * 128 / 100 * i32::from(u.level),
                        self.discount,
                        h,
                    ))
                })
                .sum(),
            (MovementAllowance, Add(n)) if m.predicate == Predicate::FriendlyTerritory => {
                let Some(c) = self.cities.first() else {
                    return 0;
                };
                let army = Military::assess(v, c.city, self.memory, v.player().techs);
                v.units_in_slot_order()
                    .take(51)
                    .filter_map(|(id, u)| {
                        let moves = v.movement_allowance(id)?.q8() as i32;
                        let eff = army.efficiencies(v, r.unit(u.kind)).1;
                        Some(whole(self.stream((eff * n * 256).checked_div(moves)?, h)))
                    })
                    .sum()
            }
            (PillageYieldPercent, AddPercent(n)) => v
                .npc_plunder_amounts()
                .into_iter()
                .map(|amount| {
                    whole(value::gold(
                        v,
                        (amount as f32 * 0.2 * *n as f32 * 0.01 * 256.) as i32,
                    ))
                })
                .sum(),
            (GrowthPercent, AddPercent(n)) if m.predicate == Predicate::ForeignContinentCity => {
                let bonus = |food| whole(self.stream(food * (n * ONE / 100) >> 8, h));
                cities()
                    .filter(|o| self.applies(o, &m.predicate))
                    .map(|o| {
                        bonus(q8(
                            o.forecast.yields().food - 200 * i32::from(o.city.population)
                        ))
                    })
                    .sum::<i32>()
                    + (5 - self.cities.len() as i32).max(0) * bonus(2 * ONE)
            }
            (PlotCostPercent, AddPercent(_)) => {
                let income = (v.income_and_production().0.gold / 256) as i32;
                if income <= 0 {
                    return 0;
                }
                cities()
                    .filter_map(|o| {
                        let plot = self
                            .prices
                            .iter()
                            .find(|p| {
                                p.city == o.city.id && p.generation == o.city.ownership_generation
                            })?
                            .best_purchase?;
                        let cost = v.npc_plot_price(o.city.id, plot)?;
                        let delay = cost / income;
                        let discounted = (cost as f32
                            / (1. + self.discount as f32 / 256.).powf(delay as f32))
                            as i32;
                        Some(value::gold(v, discounted * ONE))
                    })
                    .sum()
            }
            (DistrictYieldFlat, AddYields(y)) => {
                let Predicate::DistrictRole(role) = m.predicate else {
                    return 0;
                };
                self.cities
                    .iter()
                    .flat_map(|o| &o.city.districts)
                    .take(51)
                    .filter_map(|&id| v.own_district(id))
                    .filter(|d| r.district(d.kind).role == role)
                    .count() as i32
                    * self.city_yields(*y, None, h)
            }
            (BuildingYieldChange, AddYields(y)) => cities()
                .map(|o| {
                    let mut y = *y;
                    if !self.applies(o, &m.predicate) {
                        y.science /= 2;
                        y.gold /= 2;
                        y.culture /= 2;
                    }
                    self.city_yields(y, None, h)
                })
                .sum(),
            (BuildingYieldPercent, AddPercent(n)) => self.building_yields(&m.predicate, *n, h),
            (BuildingProductionPercent, AddPercent(n)) => {
                self.construction(&m.predicate, *n as u8, h)
            }
            (SpaceProductionPercent, AddPercent(n)) => cities()
                .filter(|o| self.applies(o, &m.predicate))
                .map(|o| {
                    r.available_projects()
                        .filter(|p| p.space.is_some())
                        .filter_map(|p| {
                            let space = &v.player().space;
                            let advanced = match p.space? {
                                c6_rules::SpaceProject::LagrangeLaser(_) => {
                                    space.lagrange_lasers > 0
                                }
                                c6_rules::SpaceProject::TerrestrialLaser => {
                                    v.owned_cities().any(|(_, c)| c.terrestrial_lasers > 0)
                                }
                                stage => space.space_stage > stage.required_stage(),
                            };
                            if advanced {
                                return Some(100 * ONE);
                            }
                            let item = ProductionItem::Project(p.kind);
                            let base = o.forecast.estimate(item, 0)?;
                            let boosted = o.forecast.estimate(item, *n as u8)?;
                            (boosted < h).then(|| {
                                whole(
                                    value::fixed(100 * ONE, self.discount, boosted)
                                        - value::fixed(100 * ONE, self.discount, base),
                                )
                            })
                        })
                        .sum::<i32>()
                })
                .sum(),
            (ResourceExtraction, Add(n)) if matches!(m.predicate, Predicate::Any(_)) => {
                let Predicate::Any(ps) = &m.predicate else {
                    unreachable!()
                };
                ps.iter()
                    .filter_map(|p| {
                        let Predicate::PlotResource(k) = *p else {
                            return None;
                        };
                        Some(resource(k, v.available_strategic_resource(k) * n))
                    })
                    .sum()
            }
            (ResourceExtraction, Add(_)) | (FreeResource, ResourceGrant(..)) => cities()
                .filter(|o| self.applies(o, &m.predicate))
                .map(|o| {
                    let mut counts = [0; 64];
                    for &p in &o.city.territory {
                        let Some(tile) = v.remembered_plot(p) else {
                            continue;
                        };
                        if tile.resource.is_some()
                            && tile.improvement.is_some()
                            && !tile.improvement_pillaged
                        {
                            counts[tile.resource.index()] += 1;
                        }
                    }
                    r.resources
                        .iter()
                        .filter(|d| {
                            d.class == c6_rules::ResourceClass::Strategic
                                && counts[d.kind.index()] > 0
                        })
                        .map(|d| {
                            let n = match m.op {
                                Add(n) => n,
                                ResourceGrant(k, n) if k == d.kind => n,
                                _ => return 0,
                            };
                            resource(d.kind, counts[d.kind.index()] * n)
                        })
                        .sum::<i32>()
                })
                .sum(),
            _ => 0,
        }
    }
    fn construction(&self, p: &Predicate, pct: u8, h: i32) -> i32 {
        let v = self.view;
        let r = v.rules();
        let research = Research::forecasts(v).0;
        self.cities
            .iter()
            .take(51)
            .filter_map(|o| {
                let (item, cost, tech, civic) = match *p {
                    Predicate::ProducingBuilding(k) => {
                        let b = r.building(k);
                        if o.city.has_building(k)
                            || !self.applies(o, &Predicate::HasDistrict(b.district))
                        {
                            return None;
                        }
                        (
                            o.forecast.prospective_building(k)?,
                            b.cost,
                            b.prereq_tech,
                            b.prereq_civic,
                        )
                    }
                    Predicate::ProducingBuildingIn(role) => {
                        let d = r.districts.iter().find(|d| d.role == role && !d.unique)?;
                        if self.applies(o, &Predicate::HasDistrict(d.kind)) {
                            return None;
                        }
                        let item = ProductionItem::District {
                            kind: d.kind,
                            plot: c6_core::PlotId::NONE,
                        };
                        (
                            item,
                            v.production_cost(o.city.id, item).unwrap_or(d.cost),
                            d.prereq_tech,
                            d.prereq_civic,
                        )
                    }
                    _ => return None,
                };
                let start = tech
                    .map_or(0, |k| research.tech(v, k))
                    .max(civic.map_or(0, |k| research.civic(v, k)));
                if start >= h {
                    return None;
                }
                let base = o.forecast.estimate(item, 0)?.max(1);
                let fast = o.forecast.estimate(item, pct)?.max(1);
                let rate = (i64::from(cost) * 256 * i64::from(base - fast)
                    / (i64::from(base) * i64::from(fast))) as i32;
                Some(whole(
                    value::income(rate, self.discount, h.min(start + fast))
                        - value::income(rate, self.discount, start),
                ))
            })
            .sum()
    }
    fn building_yields(&self, p: &Predicate, pct: i32, h: i32) -> i32 {
        let Predicate::All(ps) = p else { return 0 };
        let Some(Predicate::DistrictRole(role)) = ps.first() else {
            return 0;
        };
        let v = self.view;
        let r = v.rules();
        self.cities
            .iter()
            .take(51)
            .filter_map(|o| {
                let d = o
                    .city
                    .districts
                    .iter()
                    .filter_map(|&id| v.own_district(id))
                    .find(|d| d.completed && r.district(d.kind).role == *role)?;
                let amount = |y: Yields| match role {
                    DistrictRole::CommercialHub => y.gold,
                    DistrictRole::Campus => y.science,
                    DistrictRole::HolySite => y.faith,
                    _ => y.culture,
                };
                if !ps[1..].iter().all(|test| match test {
                    Predicate::AdjacencyAtLeast(n) => v
                        .own_district_yields(d.id)
                        .is_some_and(|y| amount(y) >= i32::from(*n) * 100),
                    _ => self.applies(o, test),
                }) {
                    return None;
                }
                Some(
                    r.buildings
                        .iter()
                        .filter(|b| {
                            r.district(b.district).role == *role
                                && (o.city.has_building(b.kind)
                                    || o.forecast.prospective_building(b.kind).is_some())
                        })
                        .map(|b| {
                            let mut rate = q8(amount(b.yields)) * pct / 100;
                            if *role == DistrictRole::CommercialHub {
                                rate = value::gold(v, rate);
                            }
                            whole(
                                self.stream(rate, h)
                                    / if o.city.has_building(b.kind) { 1 } else { 2 },
                            )
                        })
                        .sum::<i32>(),
                )
            })
            .sum()
    }
}
