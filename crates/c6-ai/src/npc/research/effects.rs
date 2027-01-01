//! Policy and government previews are marginal valuations. Each collection
//! subject contributes whole points before the next subject is visited.
use crate::npc::{Contracts, Sighting, value};
use c6_core::Q8;
use c6_core::{GovernmentKind, UnitKind};
mod civic;
mod military;
mod routes;
use c6_core::Yields;
use c6_rules::{
    Channel, DistrictRole, GovernmentDef, ModifierDef, ModifierOp, Predicate, UnitClass,
};
use c6_sim::state::City;
use c6_view::PlayerView;

const ONE: i32 = 256;

fn whole(n: i32) -> i32 {
    Q8::floor_whole(n)
}
fn q8(hundredths: i32) -> i32 {
    Q8::ticks_i32(hundredths)
}

struct Output<'a> {
    city: &'a City,
    forecast: c6_view::ProductionForecast<'a>,
    specialty: u8,
}

pub(super) struct Effects<'a> {
    view: &'a PlayerView<'a>,
    cities: Vec<Output<'a>>,
    pub(super) prices: &'a [crate::npc::production::CityBids],
    pub(super) combat: i32,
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
            prices: &[],
            combat: ONE,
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
        let mut output = 0;
        if g.kind == GovernmentKind::Autocracy || g.kind == GovernmentKind::Oligarchy {
            let fraction = if g.kind == GovernmentKind::Autocracy {
                25
            } else {
                51
            };
            let mut extra = self.stream(
                (fraction * self.combat >> 8) * (v.player().units.len() as i32) / 10,
                horizon,
            );
            if g.kind == GovernmentKind::Autocracy {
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
        // The per-district analyst uses the specialty count. City yields,
        // housing, favor and ability grants use the ordinary rows below.
        if g.kind == GovernmentKind::DigitalDemocracy {
            for c in self.cities.iter().take(51) {
                output += whole(self.stream(i32::from(c.specialty) * 2 * ONE, horizon))
            }
        }
        for m in &g.modifiers {
            match (&m.channel, &m.op) {
                // EFFECT_ADJUST_CITY_ALL_YIELDS_CHANGE has no analyzer.
                (Channel::YieldFlat | Channel::ExperiencePercent, _) => continue,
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
                    output += whole(self.stream(
                        ((production * n / 100) * self.combat.min(512) >> 8).min(75 * ONE),
                        horizon,
                    ))
                }
                (Channel::PurchaseDiscountPercent, ModifierOp::AddPercent(n)) => {
                    let factor = n * ONE / 100;
                    let balance = v.player().gold / 100 * ONE as i64 / 2
                        + v.player().gold % 100 * ONE as i64 / 200;
                    let gross = v.income_and_production().0.gold as i32;
                    let stock = value::gold(v, (balance * i64::from(factor) >> 8) as i32);
                    output += whole(
                        stock + self.stream(value::gold(v, ((gross / 2) * factor) >> 8), horizon),
                    )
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
                .flat_map(|o| v.route_resources(o.city.id, *class))
                .map(|n| self.route_stream(*y, n, horizon))
                .sum(),
            (TradeTourismPercent, AddPercent(n)) => self.connected_tourism(*n),
            (TourismPercent, AddPercent(n)) => self.tourism(*n, horizon),
            (ArtTourismPercent | ArtifactTourismPercent | MusicTourismPercent, AddPercent(n)) => {
                self.work_tourism(m.channel, *n, horizon)
            }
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
            (DiplomaticFavor, Add(n)) if m.target == c6_rules::TargetKind::Player => {
                whole(self.stream(*n * 179, horizon))
            }
            (CityPower, Add(n)) => self.city_grant(&m.predicate, |c| {
                let deficit = v.free_city_power(c.city.id).unwrap_or(0)
                    < i32::from(c.city.required_power(v.rules()));
                let rate = if deficit {
                    q8(c.forecast.yields().production) / 2
                } else {
                    0
                };
                whole(self.stream(rate.max(n * 128), horizon))
            }),
            (Amenities | GarrisonAmenities | Housing | DiplomaticFavor, Add(_))
            | (GreatPersonFlat, GreatPersonPoints(..))
            | (LocalYieldPercent | YieldFlat, AddYields(_)) => self
                .cities
                .iter()
                .take(51)
                .filter(|c| self.applies(c, &m.predicate))
                .map(|c| {
                    match (&m.channel, &m.op) {
                        (DiplomaticFavor, Add(n)) => whole(self.stream(*n * 179, horizon)),
                        (Amenities | GarrisonAmenities, Add(n)) => {
                            whole(value::amenity(c.forecast, *n, self.discount, horizon))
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
            _ => self.civic_effect(m, horizon),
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
                whole(self.stream(
                    if i == 2 {
                        value::gold(self.view, raw)
                    } else {
                        raw
                    },
                    horizon,
                ))
            })
            .sum()
    }

    // An attached effect replaces the previous subject's analysis,
    // including a zero. Direct government effects accumulate instead.
    fn city_grant(&self, predicate: &Predicate, value: impl Fn(&Output<'_>) -> i32) -> i32 {
        let mut cities = self
            .cities
            .iter()
            .take(51)
            .filter(|c| self.applies(c, predicate));
        if matches!(predicate, Predicate::HasDistrict(_)) {
            cities.next_back().map_or(0, value)
        } else {
            cities.map(value).sum()
        }
    }

    fn applies(&self, c: &Output<'_>, p: &Predicate) -> bool {
        match p {
            Predicate::Always => true,
            Predicate::IsCapital => c.city.id == self.view.player().capital,
            Predicate::SpecialtyDistricts(min) => c.specialty >= *min,
            Predicate::HasBuilding(k) => c.city.has_building(*k),
            Predicate::EstablishedTitles(2) => true,
            Predicate::HasGarrison => c.city.population > 8,
            Predicate::PopulationAtLeast(n) => i32::from(c.city.population) >= i32::from(*n),
            Predicate::ForeignContinentCity => self.view.foreign_continent(c.city.id),
            Predicate::HasDistrict(k) => c.city.districts.iter().any(|&d| {
                self.view
                    .own_district(d)
                    .is_some_and(|d| d.completed && d.kind == *k)
            }),
            Predicate::HasGovernor | Predicate::EstablishedTitles(1) => {
                self.view.player().governor_assignments.contains(&c.city.id)
            }
            Predicate::Any(ps) => ps.iter().any(|p| self.applies(c, p)),
            Predicate::All(ps) => ps.iter().all(|p| self.applies(c, p)),
            _ => false,
        }
    }

    fn adjacency(&self, role: DistrictRole, pct: i32, horizon: i32) -> i32 {
        let v = self.view;
        let mut districts = v
            .owned_cities()
            .flat_map(|(_, c)| c.districts.iter().copied())
            .collect::<Vec<_>>();
        districts.sort_unstable();
        districts
            .into_iter()
            .take(51)
            .filter_map(|id| v.own_district(id))
            .filter(|d| !d.pillaged && v.rules().district(d.kind).role == role)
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
                    && v.trainable_unit_type(d.kind)
                    && d.prereq_tech.is_none_or(|t| p.has_tech(t))
                    && d.prereq_civic.is_none_or(|c| p.has_civic(c))
            })
            .max_by_key(|d| (d.melee.max(d.ranged), d.collection_index));
        let Some(d) = best.filter(|d| v.unit_training_era(d.kind) >= p.era) else {
            return 0;
        };
        let multiplier = i32::from(d.melee) * ONE / i32::from(p.highest_melee_strength.max(1));
        self.cities
            .iter()
            .map(|c| {
                let per_turn = q8(c.forecast.yields().production) / d.cost.max(1);
                let rate = (((multiplier * per_turn) >> 8) * pct / 100) * self.combat >> 8;
                whole(self.stream(rate, horizon))
            })
            .sum()
    }

    fn training(&self, p: &Predicate, pct: i32, horizon: i32) -> i32 {
        let v = self.view;
        let era = v.player().era;
        match p {
            // The preview analyzes only the row for the player's era,
            // then looks up the strongest available unit of its class.
            Predicate::TrainingClass { class, first, last } if (*first..=*last).contains(&era) => {
                self.class_training(*class, pct, horizon)
            }
            Predicate::Builder => self.type_training(UnitKind::Builder, pct, horizon),
            Predicate::Settler => self.type_training(UnitKind::Settler, pct, horizon),
            Predicate::UnitType(k) => self.type_training(*k, pct, horizon),
            _ => 0,
        }
    }

    fn type_training(&self, unit: c6_core::UnitKind, pct: i32, horizon: i32) -> i32 {
        let Ok(bonus) = u8::try_from(pct) else {
            return 0;
        };
        let item = c6_sim::state::ProductionItem::Unit(unit);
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
                    let priority = if unit == UnitKind::Builder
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

/// A ballot uses one snapshot of the contracts, sightings and city outputs.
/// Policy previews have their own delayed update and never enter this key.
#[derive(Default)]
pub(in crate::npc) struct Analyses {
    version: Option<c6_sim::state::EconomyRevision>,
    memory: Vec<Sighting>,
    contracts: Contracts,
    government: Vec<Option<(i32, i32)>>,
    policy: Vec<Option<(i32, i32)>>,
}
impl Analyses {
    pub(super) fn refresh(
        &mut self,
        effects: &Effects<'_>,
        previews: &mut super::Previews,
        civic: impl Fn(c6_core::CivicKind) -> i32,
    ) {
        let v = effects.view;
        let version = v.economy_revision();
        if self.version.as_ref() != Some(&version)
            || self.memory != effects.memory
            || &self.contracts != effects.contracts
        {
            self.version = Some(version);
            self.memory = effects.memory.to_vec();
            self.contracts.clone_from(effects.contracts);
            self.government = vec![None; v.rules().governments.len()];
            self.policy = vec![None; v.rules().policies.len()];
        }
        fn score(
            slot: &mut Option<(i32, i32)>,
            horizon: i32,
            compute: impl FnOnce() -> i32,
        ) -> i32 {
            if let Some((h, value)) = *slot
                && h == horizon
            {
                return value;
            }
            let value = compute();
            *slot = Some((horizon, value));
            value
        }
        previews.refresh(
            v,
            civic,
            |g, h| {
                score(&mut self.government[g.kind.index()], h, || {
                    effects.government(g, h)
                })
            },
            |p, h| {
                score(&mut self.policy[p.kind.index()], h, || {
                    effects.policy(&p.modifiers, h)
                })
            },
        );
    }
}
