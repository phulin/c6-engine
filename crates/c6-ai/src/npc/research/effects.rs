//! Policy and government previews are marginal valuations. Each collection
//! subject contributes whole points before the next subject is visited.
use crate::npc::{Contracts, Sighting, value};
mod military;
mod routes;
use c6_core::Yields;
use c6_rules::{
    Channel, DistrictRole, Domain, Era, GovernmentDef, ModifierDef, ModifierOp, Predicate,
    UnitClass,
};
use c6_state::City;
use c6_view::PlayerView;

const ONE: i32 = 256;

fn whole(n: i32) -> i32 {
    n & !255
}
fn q8(hundredths: i32) -> i32 {
    hundredths * ONE / 100
}

struct Output<'a> {
    city: &'a City,
    forecast: c6_view::ProductionForecast<'a>,
    specialty: u8,
}

pub(super) struct Effects<'a> {
    view: &'a PlayerView<'a>,
    cities: Vec<Output<'a>>,
    discount: i32,
    memory: &'a [Sighting],
    contracts: &'a Contracts,
}
impl<'a> Effects<'a> {
    pub(super) fn new(
        view: &'a PlayerView<'a>,
        memory: &'a [Sighting],
        contracts: &'a Contracts,
        forecasts: &[c6_view::ProductionForecast<'a>],
    ) -> Self {
        let cities = forecasts
            .iter()
            .copied()
            .take(51)
            .map(|forecast| {
                let city = forecast.city();
                let specialty = city
                    .districts
                    .iter()
                    .filter_map(|&id| view.own_district(id))
                    .filter(|d| d.completed && view.rules().district(d.kind).specialty)
                    .count() as u8;
                Output {
                    city,
                    forecast,
                    specialty,
                }
            })
            .collect();
        Self {
            view,
            memory,
            contracts,
            cities,
            discount: view.game_speed().inverse_q8(2 * ONE),
        }
    }

    fn stream(&self, rate: i32, horizon: i32) -> i32 {
        value::income(rate, self.discount, horizon) - rate
    }

    // The combat-experience and wonder-construction cases share the
    // experience term. Minors have no Great Person point accrual.
    pub(super) fn government(&self, g: &GovernmentDef, horizon: i32) -> i32 {
        let v = self.view;
        let ids = v.stock_ids();
        let mut output = 0;
        if g.kind == ids.autocracy || g.kind == ids.oligarchy {
            let fraction = if g.kind == ids.autocracy { 25 } else { 51 };
            let mut extra = self.stream(fraction * (v.player().units.len() as i32) / 10, horizon);
            if g.kind == ids.autocracy {
                let best = self
                    .cities
                    .iter()
                    .map(|c| q8(c.forecast.yields().production))
                    .max()
                    .unwrap_or(0);
                extra += self.stream((best * fraction * 2) >> 8, horizon);
            }
            output += whole(extra)
        }
        for c in &self.cities {
            if g.kind == ids.merchant_republic && self.applies(c, &Predicate::HasGovernor) {
                output += self.city_yields(
                    Yields {
                        gold: 10,
                        ..Yields::ZERO
                    },
                    Some(c.forecast.yields()),
                    horizon,
                );
            } else if g.kind == ids.communism {
                output += self.city_yields(
                    Yields {
                        science: 10,
                        ..Yields::ZERO
                    },
                    Some(c.forecast.yields()),
                    horizon,
                );
            } else if g.kind == ids.corporate_libertarianism {
                output += self.city_yields(
                    Yields {
                        science: -10,
                        ..Yields::ZERO
                    },
                    Some(c.forecast.yields()),
                    horizon,
                );
                for district in [ids.commercial_hub, ids.encampment] {
                    if self.applies(c, &Predicate::HasDistrict(district)) {
                        output += self.city_yields(
                            Yields {
                                production: 10,
                                ..Yields::ZERO
                            },
                            Some(c.forecast.yields()),
                            horizon,
                        );
                    }
                }
            } else if g.kind == ids.digital_democracy {
                output += whole(self.stream(i32::from(c.specialty) * 2 * ONE, horizon))
            } else if g.kind == ids.monarchy {
                for building in [ids.ancient_walls, ids.medieval_walls, ids.renaissance_walls] {
                    if c.city.has_operating_building(building) {
                        output += whole(value::Housing::forecast(v, c.forecast).value(
                            1,
                            self.discount,
                            horizon,
                        ));
                        if building == ids.renaissance_walls {
                            output += whole(self.stream(2 * 179, horizon))
                        }
                    }
                }
            }
        }
        // The negative strength ability belongs to the government,
        // not to a selectable legacy policy.
        if g.kind == ids.digital_democracy {
            output += self.granted_strength(-3)
        }
        for m in &g.modifiers {
            match (&m.channel, &m.op) {
                // EFFECT_ADJUST_CITY_ALL_YIELDS_CHANGE has no analyzer.
                (Channel::YieldFlat, _) => continue,
                (Channel::UnitProductionPercent, ModifierOp::AddPercent(n))
                    if m.predicate == Predicate::Always =>
                {
                    let production: i32 = self
                        .cities
                        .iter()
                        .filter(|c| {
                            c.city
                                .active_order()
                                .is_some_and(|o| o.item.unit().is_some())
                        })
                        .map(|c| q8(c.forecast.yields().production))
                        .sum();
                    output += whole(self.stream((production * n / 100).min(75 * ONE), horizon))
                }
                (Channel::PurchaseDiscountPercent, ModifierOp::AddPercent(n)) => {
                    let factor = n * ONE / 100;
                    let balance = v.player().gold / 100 * ONE as i64 / 2
                        + v.player().gold % 100 * ONE as i64 / 200;
                    let gross: i32 = self.cities.iter().map(|c| c.forecast.yields().gold).sum();
                    let stock = (balance * i64::from(factor) >> 9) as i32;
                    output += whole(stock + self.stream(((q8(gross) / 2) * factor) >> 9, horizon))
                }
                _ => output += self.adjustment(m, horizon),
            }
        }
        output
    }

    pub(super) fn policy(&self, mods: &[ModifierDef], horizon: i32) -> i32 {
        mods.iter().map(|m| self.adjustment(m, horizon)).sum()
    }

    fn adjustment(&self, m: &ModifierDef, horizon: i32) -> i32 {
        use Channel::*;
        use ModifierOp::*;
        let v = self.view;
        match (&m.channel, &m.op) {
            (CombatStrength, Add(n)) if m.predicate == Predicate::CombatVsBarbarian => {
                self.discipline(*n, horizon)
            }
            (CombatStrength, Add(n)) if matches!(&m.predicate,Predicate::All(ps) if ps.contains(&Predicate::DifferentReligion)) => {
                self.combat_strength(*n, true)
            }
            (CombatStrength | TheologicalStrength, Add(n))
                if military::analyzed_grant(&m.predicate) =>
            {
                self.granted_strength(*n)
            }
            (WoundPenaltyDiscount, AddPercent(n)) => self.wounds(*n),
            (TradeSent, AddYields(y))
                if matches!(
                    m.predicate,
                    Predicate::Always
                        | Predicate::FriendlyTerritory
                        | Predicate::InternationalRoute
                ) =>
            {
                self.route_stream(*y, v.trade_capacity() as i32, horizon)
            }
            (TradeSent, PerDestinationResource(class, y)) => self
                .cities
                .iter()
                .flat_map(|o| v.visible_route_resources(o.city.id, *class))
                .map(|n| self.route_stream(*y, n, horizon))
                .sum(),
            (TradeTourismPercent, AddPercent(n)) => self.connected_tourism(*n),
            (TourismPercent, AddPercent(n)) => self.tourism(*n, horizon),
            (WorkTourismPercent, AddPercent(n)) => self.work_tourism(&m.predicate, *n, horizon),
            (MaintenanceDiscount, Add(delta)) => {
                let saving: i32 = v
                    .owned_units()
                    .map(|(_, u)| v.rules().unit(u.kind).maintenance.min(*delta))
                    .sum();
                whole(self.stream(saving * 128, horizon))
            }
            (InfluencePerTurn, Add(n)) => whole(self.stream(*n * 128, horizon)),
            (GreatPersonFlat, Add(n)) => whole(value::income(*n * 128, self.discount, horizon)),
            (UnitProductionPercent, AddPercent(n)) => self.training(&m.predicate, *n, horizon),
            (DistrictAdjacencyPercent, AddPercent(n)) => {
                let Predicate::DistrictRole(role) = m.predicate else {
                    return 0;
                };
                self.adjacency(role, *n, horizon)
            }
            (Amenities | Housing | CityPower | DiplomaticFavor, Add(_))
            | (GreatPersonFlat, GreatPersonPoints(..))
            | (LocalYieldPercent | YieldFlat, AddYields(_)) => self
                .cities
                .iter()
                .filter(|c| self.applies(c, &m.predicate))
                .map(|c| {
                    match (&m.channel, &m.op) {
                        (CityPower, Add(n)) => {
                            let deficit = v.free_city_power(c.city.id).unwrap_or(0)
                                < i32::from(c.city.required_power(v.rules()));
                            let current = if deficit {
                                self.stream(q8(c.forecast.yields().production) / 2, horizon)
                            } else {
                                0
                            };
                            whole(current.max(self.stream(*n * 128, horizon)))
                        }
                        (DiplomaticFavor, Add(n)) => whole(self.stream(*n * 179, horizon)),
                        (Amenities, Add(n)) => {
                            whole(value::amenity(v, c.city.id, *n, self.discount, horizon))
                        }
                        // Policy housing uses the result of Amount > 0.
                        (Housing, Add(n)) => whole(value::Housing::forecast(v, c.forecast).value(
                            i32::from(*n > 0),
                            self.discount,
                            horizon,
                        )),
                        (GreatPersonFlat, GreatPersonPoints(_, n)) => {
                            whole(value::income(*n * 128, self.discount, horizon))
                        }
                        (LocalYieldPercent, AddYields(y)) => {
                            self.city_yields(*y, Some(c.forecast.yields()), horizon)
                        }
                        (YieldFlat, AddYields(y)) => self.city_yields(*y, None, horizon),
                        _ => unreachable!(),
                    }
                })
                .sum(),
            _ => 0,
        }
    }

    fn city_yields(&self, y: Yields, base: Option<Yields>, horizon: i32) -> i32 {
        let values = |y: Yields| [y.food, y.production, y.gold, y.science, y.culture, y.faith];
        let rates = base.map(values);
        values(y)
            .iter()
            .enumerate()
            .filter(|(_, amount)| **amount != 0)
            .map(|(i, &amount)| {
                let raw = match rates {
                    Some(rates) => q8((rates[i] / 100).min(100) * amount),
                    None => q8(amount),
                };
                whole(self.stream(if i == 2 { raw / 2 } else { raw }, horizon))
            })
            .sum()
    }

    fn applies(&self, c: &Output<'_>, p: &Predicate) -> bool {
        match p {
            Predicate::Always => true,
            Predicate::IsCapital => c.city.id == self.view.player().capital,
            Predicate::SpecialtyDistricts(min) => c.specialty >= *min,
            Predicate::HasBuilding(k) => c.city.has_operating_building(*k),
            Predicate::HasDistrict(k) => c.city.districts.iter().any(|&d| {
                self.view
                    .own_district(d)
                    .is_some_and(|d| d.completed && d.kind == *k)
            }),
            Predicate::HasGovernor => self.view.player().governor_assignments.contains(&c.city.id),
            Predicate::Any(ps) => ps.iter().any(|p| self.applies(c, p)),
            Predicate::All(ps) => ps.iter().all(|p| self.applies(c, p)),
            _ => false,
        }
    }

    fn adjacency(&self, role: DistrictRole, pct: i32, horizon: i32) -> i32 {
        let v = self.view;
        self.cities
            .iter()
            .flat_map(|c| &c.city.districts)
            .filter_map(|&d| v.own_district(d))
            .filter(|d| d.completed && !d.pillaged && v.rules().district(d.kind).role == role)
            .take(51)
            .filter_map(|d| v.own_district_yields(d.id))
            .map(|y| {
                let amount = match role {
                    DistrictRole::Campus => y.science,
                    DistrictRole::HolySite => y.faith,
                    DistrictRole::Harbor | DistrictRole::CommercialHub => y.gold,
                    DistrictRole::TheaterSquare => y.culture,
                    DistrictRole::IndustrialZone => y.production,
                    _ => 0,
                };
                let rate = q8((amount / 100) * pct);
                whole(self.stream(
                    if matches!(role, DistrictRole::Harbor | DistrictRole::CommercialHub) {
                        rate / 2
                    } else {
                        rate
                    },
                    horizon,
                ))
            })
            .sum()
    }
    /// The era-tag analysis selects a single trainable type per class,
    /// using ranged strength for selection and melee for the actual bid.
    fn class_training(&self, class: UnitClass, pct: i32, horizon: i32) -> i32 {
        let v = self.view;
        let p = v.player();
        let best = v
            .rules()
            .units
            .iter()
            .filter(|d| {
                d.promotion_class == class
                    && d.trainable()
                    && !d.flags.major_civ_only
                    && (!d.flags.unique || p.unique_units.contains(d.kind.index()))
                    && d.prereq_tech.is_none_or(|t| p.has_tech(t))
                    && d.prereq_civic.is_none_or(|c| p.has_civic(c))
            })
            .max_by_key(|d| (d.melee.max(d.ranged), d.collection_index));
        let Some(d) = best.filter(|d| d.era >= p.era) else {
            return 0;
        };
        let multiplier = i32::from(d.melee) * ONE / i32::from(p.highest_melee_strength.max(1));
        self.cities
            .iter()
            .map(|c| {
                let per_turn = q8(c.forecast.yields().production) / d.cost.max(1);
                let rate = ((multiplier * per_turn) >> 8) * pct / 100;
                whole(self.stream(rate, horizon))
            })
            .sum()
    }

    fn training(&self, p: &Predicate, pct: i32, horizon: i32) -> i32 {
        use UnitClass::*;
        let v = self.view;
        let era = v.player().era;
        match p {
            Predicate::All(predicates) if era <= Era::Information => {
                for cond in predicates {
                    match cond {
                        Predicate::UnitEraAtMost(bound) if era > *bound => return 0,
                        Predicate::Not(inner) if matches!(**inner,Predicate::UnitEraAtMost(bound) if era<=bound) =>
                        {
                            return 0;
                        }
                        _ => {}
                    }
                }
                predicates
                    .iter()
                    .map(|cond| match cond {
                        Predicate::Any(classes) => classes
                            .iter()
                            .map(|class| {
                                if let Predicate::UnitClass(k) = class {
                                    self.class_training(*k, pct, horizon)
                                } else {
                                    0
                                }
                            })
                            .sum(),
                        Predicate::UnitClass(k) => self.class_training(*k, pct, horizon),
                        Predicate::UnitDomain(Domain::Sea) => {
                            [NavalMelee, NavalRaider, NavalRanged]
                                .into_iter()
                                .map(|k| self.class_training(k, pct, horizon))
                                .sum()
                        }
                        _ => 0,
                    })
                    .sum()
            }
            Predicate::UnitDomain(Domain::Air) if matches!(era, Era::Atomic | Era::Information) => {
                [AirFighter, AirBomber, NavalCarrier]
                    .into_iter()
                    .map(|k| self.class_training(k, pct, horizon))
                    .sum()
            }
            Predicate::Builder => self.type_training(v.stock_ids().builder, pct, horizon),
            Predicate::Settler => self.type_training(v.stock_ids().settler, pct, horizon),
            Predicate::UnitClass(Spy) => self.type_training(v.stock_ids().spy, pct, horizon),
            Predicate::UnitType(k) => self.type_training(*k, pct, horizon),
            _ => 0,
        }
    }

    fn type_training(&self, unit: c6_core::UnitKind, pct: i32, horizon: i32) -> i32 {
        let Ok(bonus) = u8::try_from(pct) else {
            return 0;
        };
        let item = c6_state::ProductionItem::Unit(unit);
        self.cities
            .iter()
            .filter_map(|o| {
                let c = o.city;
                let progress = c
                    .queue
                    .iter()
                    .chain(&c.suspended)
                    .any(|q| q.item.shares_progress(item) && q.has_progress());
                let odds = if progress {
                    ONE
                } else {
                    self.view.production_cost(c.id, item)?;
                    // The Build City Improvement tree inherits CityBuild's
                    // priority 2. Its Build Unit node has no priority override.
                    let priority = if unit == self.view.stock_ids().builder
                        && self.contracts.builder_request(self.view, c.id).is_some()
                    {
                        2
                    } else {
                        0
                    };
                    ONE / 2 + priority * ONE / 5
                };
                let turns = o.forecast.unit_turns_with_bonus(unit, bonus)?;
                let rate =
                    ((q8(o.forecast.yields().production) * odds >> 8) * (pct * ONE / 100)) >> 8;
                Some(whole(self.stream(rate, horizon.min(turns))))
            })
            .sum()
    }
}

#[cfg(test)]
mod tests;
