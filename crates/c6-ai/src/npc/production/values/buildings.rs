//! CityPlotEvaluation calculates a center bid even for a building whose
//! prerequisites have yet to be met. CityBuild then distributes positive
//! bids to prerequisite districts and buildings in collection order.
use super::*;
use c6_core::{CivicKind, TechKind};
use c6_rules::BuildingDef;

const SWITCH_DELAY: i32 = 10;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::npc::production) struct BuildingBids {
    buildings: Vec<Option<i32>>,
    pub(in crate::npc::production) raw: Vec<Option<i32>>,
    pub(in crate::npc::production) districts: Vec<i32>,
}

fn prerequisites(def: &BuildingDef) -> impl Iterator<Item = BuildingKind> + '_ {
    def.prereq_building
        .into_iter()
        .chain(def.alternative_prereqs.iter().copied())
}

// Shared only while pricing the candidates of one city at one point in time.
struct Delays {
    tech: [Option<i32>; TechKind::ALL.len()],
    civic: [Option<i32>; CivicKind::ALL.len()],
    district: [Option<Option<i32>>; DistrictKind::ALL.len()],
}

impl Delays {
    fn new() -> Self {
        Self {
            tech: [None; TechKind::ALL.len()],
            civic: [None; CivicKind::ALL.len()],
            district: [None; DistrictKind::ALL.len()],
        }
    }
}

impl BuildingBids {
    pub(in crate::npc::production) fn score(&self, k: BuildingKind) -> Option<i32> {
        self.buildings.get(k.index()).copied().flatten()
    }

    pub(in crate::npc::production) fn new(eval: &Evaluation<'_>) -> Self {
        match eval.bids {
            Some(row) => row.buildings.clone(),
            None => Self::compute(eval),
        }
    }
    fn compute(eval: &Evaluation<'_>) -> Self {
        let r = eval.v.rules();
        let c = eval.c;
        let mut result = Self {
            raw: Vec::new(),
            buildings: vec![None; r.buildings.len()],
            districts: vec![0; r.districts.len()],
        };
        let mut considered = Vec::new();
        let mut delays = Delays::new();
        for b in r.available_buildings() {
            if let Some(item) = eval.forecast.prospective_building(b.kind)
                && let Some(turn) = eval.building_delay(b, item, &mut delays)
            {
                result.buildings[b.kind.index()] = Some(eval.building_at(
                    b.kind,
                    turn,
                    matches!(item, ProductionItem::RepairBuilding(_)),
                ));
                considered.push(b);
            }
        }
        result.raw = result.buildings.clone();
        // Free Cities skip CalculateDistrictValues during activation.
        // Only the off-turn center values reach their default build pass.
        if eval.v.player().kind == PlayerKind::FreeCities {
            return result;
        }
        considered.sort_unstable_by_key(|b| b.collection_index);
        for b in &considered {
            let value = result.score(b.kind).unwrap();
            if value > 0
                && !b.excludes.iter().any(|&k| {
                    c.has_building(k) || r.building(k).collection_index < b.collection_index
                })
                && !eval.operating_host(b.district)
            {
                result.districts[b.district.index()] += value;
            }
            // A prerequisite takes the value currently on each dependent.
            // Only earlier collection entries have already received bonuses.
            for other in &considered {
                if prerequisites(other).any(|k| k == b.kind)
                    && let Some(extra) = result.score(other.kind).filter(|&n| n > 0)
                {
                    *result.buildings[b.kind.index()].as_mut().unwrap() += extra;
                }
            }
        }
        result
    }
}

impl Evaluation<'_> {
    fn host(&self, district: DistrictKind) -> impl Iterator<Item = c6_sim::state::District> {
        self.c
            .districts
            .iter()
            .filter_map(|&id| self.v.own_district(id))
            .filter(move |d| {
                d.kind == district || self.v.rules().district(d.kind).replaces == Some(district)
            })
    }

    // ValueManager reads just NeededDistrict, NeededTech and NeededCivic.
    // A pillaged but complete host, or a missing prerequisite building,
    // can block an order without taking away the era bonus.
    pub(super) fn building_era_bonus_applies(&self, b: &BuildingDef) -> bool {
        let player = self.v.player();
        b.prereq_tech.is_none_or(|t| player.has_tech(t))
            && b.prereq_civic.is_none_or(|c| player.has_civic(c))
            && self.host(b.district).any(|d| d.completed)
    }

    fn operating_host(&self, district: DistrictKind) -> bool {
        self.host(district).any(|d| d.completed && !d.pillaged)
    }

    /// NeededDistrict and NeededBuilding exclude a speculative purchase
    /// request even when only their research may be missing for the host.
    pub(in crate::npc::production) fn building_requestable(&self, b: &BuildingDef) -> bool {
        self.forecast.prospective_building(b.kind).is_some() && self.host(b.district).any(|d|d.completed)
            && (b.prereq_building.is_none() || prerequisites(b).any(|k|self.c.has_operating_building(k)))
            && !self.c.queue.iter().any(|q|matches!(q.item,ProductionItem::Building(k)|ProductionItem::RepairBuilding(k) if k==b.kind))
    }

    fn district_delay(&self, kind: DistrictKind) -> Option<i32> {
        if self.host(kind).any(|d| d.completed) {
            return Some(0);
        }
        let turns = if let Some(site) = self.host(kind).next() {
            self.forecast.turns(ProductionItem::District {
                kind: site.kind,
                plot: site.plot,
            })?
        } else {
            self.forecast.unplaced_district_turns(kind)?
        };
        let active = self.c.active_order().map(|q| q.item);
        Some(
            if matches!(active, Some(ProductionItem::District { kind: k, .. }) if k == kind) {
                turns
            } else {
                turns.saturating_add(SWITCH_DELAY)
            },
        )
    }

    fn building_delay(
        &self,
        b: &BuildingDef,
        item: ProductionItem,
        delays: &mut Delays,
    ) -> Option<i32> {
        let mut research_delay = |b: &BuildingDef| {
            let tech = b.prereq_tech.map_or(0, |t| {
                *delays.tech[t.index()].get_or_insert_with(|| self.research.tech(self.v, t))
            });
            let civic = b.prereq_civic.map_or(0, |c| {
                *delays.civic[c.index()].get_or_insert_with(|| self.research.civic(self.v, c))
            });
            tech.max(civic)
        };
        let mut delay = research_delay(b);
        if delay >= self.horizon {
            return None;
        }
        let host = *delays.district[b.district.index()]
            .get_or_insert_with(|| self.district_delay(b.district));
        delay = delay.saturating_add(host?);
        let active = self.c.active_order().map(|q| q.item);
        if active.is_some_and(|order| !order.shares_progress(item)) {
            delay = delay.saturating_add(SWITCH_DELAY);
        }
        if delay >= self.horizon {
            return None;
        }
        delay = delay.saturating_add(self.forecast.turns(item)?);
        // The price forecast adds every missing dependency, even when
        // training rules allow a choice between alternative prerequisites.
        for k in prerequisites(b).filter(|&k| !self.c.has_building(k)) {
            delay = delay.saturating_add(research_delay(self.v.rules().building(k)));
            if delay >= self.horizon {
                return None;
            }
            delay = delay.saturating_add(self.forecast.turns(ProductionItem::Building(k))?);
        }
        (delay < self.horizon).then_some(delay)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_rules::{CityState, Terrain, stock_rules};

    #[test]
    fn center_values_flow_to_the_host_and_then_dependents_strengthen_their_prerequisite() {
        let r = stock_rules();
        with_city(
            |w, p, city| {
                w.set_city_state_identity(p, Some(CityState::Geneva));
                w.grant_tech(p, c6_core::TechKind::Writing);
                w.grant_tech(
                    p,
                    r.building(c6_core::BuildingKind::University)
                        .prereq_tech
                        .unwrap(),
                );

                let center = w.state().cities().get(city).unwrap().plot;
                let plots = w.state().board().geometry().neighbors_raw(center);
                for plot in plots {
                    w.set_terrain(plot, Terrain::Plains, true);
                    w.set_resource(plot, c6_core::ResourceKind::NONE);
                    w.set_feature(plot, c6_rules::Feature::None);
                    w.set_improvement(plot, c6_core::ImprovementKind::NONE);
                }
                w.set_city_population(city, 6);
                w.clear_city_queue(city);
                w.set_city_worked_plots(city, plots.to_vec());
            },
            |eval| {
                let base = eval
                    .forecast
                    .unplaced_district_turns(c6_core::DistrictKind::Campus)
                    .unwrap();
                let library = ProductionItem::Building(c6_core::BuildingKind::Library);
                let university = ProductionItem::Building(c6_core::BuildingKind::University);
                assert!(eval.v.production_cost(eval.c.id, library).is_none());
                assert_eq!(
                    eval.forecast
                        .prospective_building(c6_core::BuildingKind::Library),
                    Some(library)
                );
                let mut delays = Delays::new();
                let start = base + 10 + eval.forecast.turns(library).unwrap();
                assert_eq!(
                    eval.building_delay(
                        r.building(c6_core::BuildingKind::Library),
                        library,
                        &mut delays
                    ),
                    Some(start)
                );
                let next = start + eval.forecast.turns(university).unwrap();
                assert_eq!(
                    eval.building_delay(
                        r.building(c6_core::BuildingKind::University),
                        university,
                        &mut delays
                    ),
                    Some(next)
                );
                let bids = BuildingBids::new(eval);
                let direct = eval.building_at(c6_core::BuildingKind::Library, start, false);
                let dependent = eval.building_at(c6_core::BuildingKind::University, next, false);
                assert!(direct > 0 && dependent > 0);
                assert_eq!(
                    bids.score(c6_core::BuildingKind::Library),
                    Some(direct + dependent)
                );
                assert_eq!(
                    bids.districts[c6_core::DistrictKind::Campus.index()],
                    direct + dependent
                );
                assert!(!eval.building_requestable(r.building(c6_core::BuildingKind::Library)));
                assert_eq!(
                    eval.forecast
                        .prospective_building(c6_core::BuildingKind::MedievalWalls),
                    None
                );
            },
        );
    }

    #[test]
    fn open_capacity_gives_an_era_weighted_bonus_before_the_category_factor() {
        with_city(
            |w, p, city| {
                w.grant_tech(p, c6_core::TechKind::Writing);
                w.set_city_state_identity(p, Some(CityState::Geneva));

                let center = w.state().cities().get(city).unwrap().plot;
                let plot = w.state().board().geometry().neighbors_raw(center)[0];
                w.set_resource(plot, c6_core::ResourceKind::NONE);
            },
            |eval| {
                // Zero discount isolates the per-turn difference from fixed-point rounding.
                let eval = &Evaluation {
                    discount: 0,
                    military: eval.military.clone(),
                    ..*eval
                };
                let c = eval.c;
                let plot = eval
                    .v
                    .city_radius(c.id)
                    .find(|&p| {
                        eval.v
                            .production_cost(
                                c.id,
                                ProductionItem::District {
                                    kind: c6_core::DistrictKind::Campus,
                                    plot: p,
                                },
                            )
                            .is_some()
                    })
                    .unwrap();
                let item = ProductionItem::District {
                    kind: c6_core::DistrictKind::Campus,
                    plot,
                };
                let bids = BuildingBids::new(eval);
                let mut scoring = DistrictScoring::new(eval.forecast, eval.v, &bids);
                let score = |s| {
                    eval.district(c6_core::DistrictKind::Campus, plot, item, s)
                        .unwrap()
                };
                assert!(scoring.open_slot);
                let preferred = score(scoring);
                scoring.favored = None;
                let open = score(scoring);
                let bonus = bids.districts[c6_core::DistrictKind::Campus.index()];
                assert_eq!(preferred, (open - bonus) * 3 / 2 + bonus);
                scoring.open_slot = false;
                let full = score(scoring);
                assert!(open > full);
                assert_eq!(open - full, eval.stream(3 * 256, eval.delay(item).unwrap()));
            },
        );
    }
}
