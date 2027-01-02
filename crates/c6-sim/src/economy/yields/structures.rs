//! Local output before city-wide rates. A building's intrinsic yields belong
//! to that building. Its adjacency policy and mirror belong to the district
//! whose raw and modified yields determine the two bonuses.
use super::{CityMaintenance, buildings, districts};
use crate::modifiers::Evaluation;
use crate::state::{City, District, GameState};
use c6_core::{BuildingKind, DistrictId, DistrictKind, Yields};
use c6_rules::{DistrictCopy, DistrictRole};

#[derive(Default, Clone, Debug, PartialEq)]
pub(crate) struct Structures {
    buildings: Vec<(BuildingKind, Building)>,
    districts: Vec<(DistrictId, DistrictIncome)>,
    pub(super) yields: Yields,
    pub(super) power: Yields,
    pub(super) housing: i32,
    pub(super) amenities: i32,
    pub(super) entertainment: i32,
    pub(super) powered_amenities: i32,
    pub(super) specialties: i32,
    pub(super) appeal_sites: i32,
    pub(super) maintenance: CityMaintenance,
    pub(super) plant_copy: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Building {
    damaged: bool,
    yields: Yields,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct DistrictIncome {
    kind: DistrictKind,
    completed: bool,
    intact: bool,
    yields: Yields,
    power: Yields,
    plant: Option<i32>,
    geothermal: bool,
}

impl DistrictIncome {
    fn new(s: &GameState, c: &City, d: &District) -> Self {
        let mut income = Self {
            kind: d.kind,
            completed: d.completed,
            intact: !d.pillaged,
            yields: Yields::ZERO,
            power: Yields::ZERO,
            plant: None,
            geothermal: false,
        };
        if !d.completed {
            return income;
        }
        let mut ctx = Evaluation::for_city(s, c.id);
        ctx.plot = Some(d.plot);
        // Pillage removes adjacency but leaves the population tier in force.
        let (raw, adj) = if d.pillaged {
            (Yields::ZERO, Yields::ZERO)
        } else {
            districts::output(d, ctx)
        };
        let rules = s.rules();
        let role = rules.district(d.kind).role;
        income.yields = adj;
        let boost = if matches!(
            role,
            DistrictRole::Campus
                | DistrictRole::HolySite
                | DistrictRole::CommercialHub
                | DistrictRole::TheaterSquare
        ) {
            buildings::policy_percent(ctx, role, raw)
        } else {
            0
        };
        if boost != 0
            || !d.pillaged
                && matches!(
                    role,
                    DistrictRole::Campus | DistrictRole::IndustrialZone | DistrictRole::Harbor
                )
        {
            for i in c.buildings.iter_ones() {
                let b = &rules.buildings[i];
                if rules.district(b.district).role != role || c.pillaged_buildings.contains(i) {
                    continue;
                }
                if boost != 0 {
                    income.yields += buildings::policy_bonus(s, &ctx, b, boost, &mut income.power);
                }
                if !d.pillaged
                    && let Some(copy) = &b.district_copy
                {
                    match copy {
                        DistrictCopy::ScienceToFaith => income.yields.faith += adj.science,
                        DistrictCopy::GoldToProduction => income.yields.production += adj.gold,
                        DistrictCopy::ProductionToProduction => income.plant = Some(adj.production),
                    }
                }
            }
        }
        income.geothermal = !d.pillaged
            && role == DistrictRole::Aqueduct
            && s.board()
                .geometry()
                .neighbors_raw(d.plot)
                .into_iter()
                .any(|p| {
                    p.is_some() && s.board().feature(p) == c6_rules::Feature::GeothermalFissure
                });
        income
    }
}

impl Structures {
    fn building_amount(&mut self, def: &c6_rules::BuildingDef, value: Building, sign: i32) {
        if value.damaged {
            if !def.blocks_coastal_flooding {
                self.maintenance.damaged += sign * def.maintenance;
            }
            return;
        }
        if def.blocks_coastal_flooding {
            self.maintenance.barriers += sign;
        } else {
            self.maintenance.buildings += sign * def.maintenance;
        }
        self.housing += sign * def.housing.max(0);
        if def.regional.is_none() {
            self.amenities += sign * def.amenities;
            self.powered_amenities += sign * def.powered_amenities;
            if sign > 0 {
                self.yields += value.yields;
            } else {
                self.yields -= value.yields;
            }
        }
    }

    fn building(&mut self, s: &GameState, c: &City, kind: BuildingKind) {
        let b = s.rules().building(kind);
        let next = c.buildings.contains(kind.index()).then(|| {
            let damaged = c.pillaged_buildings.contains(kind.index());
            let yields = if damaged || b.regional.is_some() {
                Yields::ZERO
            } else {
                buildings::intrinsic(s, c, b)
            };
            Building { damaged, yields }
        });
        let index = self
            .buildings
            .binary_search_by_key(&kind.index(), |(k, _)| k.index());
        if let Ok(i) = index {
            let old = self.buildings[i].1;
            if Some(old) == next {
                return;
            }
            self.building_amount(b, old, -1);
            if next.is_none() {
                self.buildings.remove(i);
            }
        }
        if let Some(new) = next {
            match index {
                Ok(i) => self.buildings[i].1 = new,
                Err(i) => self.buildings.insert(i, (kind, new)),
            }
            self.building_amount(b, new, 1);
        }
    }

    fn district_amount(&mut self, s: &GameState, d: DistrictIncome, sign: i32) {
        if sign > 0 {
            self.yields += d.yields;
            self.power += d.power;
        } else {
            self.yields -= d.yields;
            self.power -= d.power;
        }
        if d.completed && d.intact {
            let def = s.rules().district(d.kind);
            self.housing += sign * def.housing;
            self.specialties += sign * i32::from(def.specialty);
            self.appeal_sites += sign * i32::from(!def.appeal_housing.is_empty());
            self.maintenance.reported_districts += sign * def.maintenance;
            self.amenities += sign * i32::from(d.geothermal);
        }
    }

    // Growth counts entertainment once per district type, even for dams.
    pub(crate) fn add_entertainment(&mut self, kind: DistrictKind, amount: i32) -> bool {
        if self
            .districts
            .iter()
            .any(|(_, d)| d.kind == kind && d.completed && d.intact)
        {
            return false;
        }
        self.entertainment += amount;
        true
    }

    // Maintenance checks completion and damage independently across all
    // instances of a kind. The plant copies the last qualifying district.
    fn district_totals(&mut self, s: &GameState) {
        let mut completed = c6_core::BitMask64::EMPTY;
        let mut intact = c6_core::BitMask64::EMPTY;
        self.plant_copy = 0;
        for (_, d) in &self.districts {
            if d.completed {
                completed.insert(d.kind.index());
            }
            if d.intact {
                intact.insert(d.kind.index());
            }
            if let Some(copy) = d.plant {
                self.plant_copy = copy;
            }
        }
        completed.0 &= intact.0;
        self.maintenance.districts = 0;
        self.entertainment = 0;
        for i in completed.iter_ones() {
            let def = &s.rules().districts[i];
            self.maintenance.districts += def.maintenance;
            self.entertainment += def.entertainment;
        }
    }

    pub(crate) fn district(&mut self, s: &GameState, c: &City, d: &District) {
        let next = DistrictIncome::new(s, c, d);
        if let Some(i) = self.districts.iter().position(|&(id, _)| id == d.id) {
            let old = self.districts[i].1;
            if next == old {
                return;
            }
            self.district_amount(s, old, -1);
            self.districts[i].1 = next;
            if (old.kind, old.completed, old.intact, old.plant)
                != (next.kind, next.completed, next.intact, next.plant)
            {
                self.district_totals(s);
            }
        } else {
            self.districts.push((d.id, next));
            self.district_totals(s);
        }
        self.district_amount(s, next, 1);
    }

    pub(crate) fn remove_district(&mut self, s: &GameState, id: DistrictId) {
        if let Some(i) = self.districts.iter().position(|&(k, _)| k == id) {
            let old = self.districts.remove(i).1;
            self.district_amount(s, old, -1);
            self.district_totals(s);
        }
    }

    pub(crate) fn building_changed(&mut self, s: &GameState, c: &City, kind: BuildingKind) {
        self.building(s, c, kind);
        let role = s.rules().district(s.rules().building(kind).district).role;
        for &id in &c.districts {
            if let Some(d) = s.districts().get(id)
                && s.rules().district(d.kind).role == role
            {
                self.district(s, c, d);
            }
        }
    }

    pub(crate) fn districts_changed(&mut self, s: &GameState, c: &City) {
        for &id in &c.districts {
            if let Some(d) = s.districts().get(id) {
                self.district(s, c, d);
            }
        }
    }

    pub(crate) fn reprice(&mut self, s: &GameState, c: &City) {
        for i in (0..self.buildings.len()).rev() {
            let kind = self.buildings[i].0;
            if !c.buildings.contains(kind.index()) {
                self.building(s, c, kind);
            }
        }
        for i in c.buildings.iter_ones() {
            self.building(s, c, s.rules().buildings[i].kind);
        }
        self.districts_changed(s, c);
    }
}
