//! Immediate production contributions by units with build charges.
use crate::{
    SimRuntime,
    modifiers::{self, EvalContext},
};
use c6_core::{CityId, PlayerId, UnitId};
use c6_rules::{Channel, CompiledRules, DistrictRole, TargetKind};
use c6_state::{GameState, ProductionItem, WorldMut};

#[derive(Clone, Copy, Debug)]
pub struct Contribution {
    pub(crate) city: CityId,
    unit: UnitId,
    cost: i32,
    percent: i32,
    project: bool,
}

fn worker<'a>(
    r: &CompiledRules,
    s: &'a GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<&'a c6_state::Unit> {
    let u = super::actions::available_builder(r, s, actor, unit)?;
    if r.unit(u.kind).great_person || s.board().owner(u.plot).is_some_and(|p| p != actor) {
        return None;
    }
    Some(u)
}

pub fn prepare(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Contribution> {
    let u = worker(r, s, actor, unit)?;
    let district = s.districts().get(s.board().district(u.plot)?)?;
    let d = r.district(district.kind);
    if district.completed || d.role == DistrictRole::Center {
        return None;
    }
    let city = s.cities().get(district.city)?;
    let order = city.active_order()?;
    // XP2 compares types, even when the city has several sites of the same kind.
    if city.owner != actor
        || s.board().city_owner(u.plot) != Some(city.id)
        || super::zoning::kind(s, order.item) != Some(d.kind)
    {
        return None;
    }
    let mut percent = modifiers::sum_i32(
        r,
        s,
        TargetKind::Player,
        Channel::DistrictChargePercent,
        &EvalContext::for_player(actor),
    );
    if percent <= 0 && r.unit(u.kind).flags.engineer {
        percent = i32::from(d.engineer_charge_percent);
    }
    (percent > 0).then_some(Contribution {
        city: district.city,
        unit,
        project: false,
        cost: super::district_cost::price(r, s, actor, d.kind, u.plot),
        percent,
    })
}

pub fn prepare_building(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Contribution> {
    let u = worker(r, s, actor, unit)?;
    let district = s.districts().get(s.board().district(u.plot)?)?;
    if !district.completed || !r.unit(u.kind).flags.engineer {
        return None;
    }
    let city = s.cities().get(district.city)?;
    let item = city.active_order()?.item;
    let (ProductionItem::Building(kind) | ProductionItem::RepairBuilding(kind)) = item else {
        return None;
    };
    let percent = i32::from(r.building(kind).engineer_charge_percent);
    (percent > 0
        && city.owner == actor
        && s.board().city_owner(u.plot) == Some(city.id)
        && city.building_plot(kind) == Some(u.plot))
    .then(|| Contribution {
        city: city.id,
        unit,
        project: false,
        cost: super::city_production_cost_hundredths(r, s, city, ProductionItem::Building(kind))
            / 100,
        percent,
    })
}

pub fn prepare_wonder(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Contribution> {
    let u = worker(r, s, actor, unit)?;
    let site = s.board().wonder_site(u.plot)?;
    let city = s.cities().get(site.city)?;
    let item = city.active_order()?.item;
    if item
        != (ProductionItem::Wonder {
            kind: site.kind,
            plot: u.plot,
        })
    {
        return None;
    }
    // UnitCommands.MaxEra is a one-based chronology index of the prerequisite,
    // independent of the current game or player era.
    let d = r.wonder(site.kind);
    if d.prereq_tech
        .is_some_and(|t| r.tech(t).era > c6_rules::Era::Classical)
        || d.prereq_civic
            .is_some_and(|c| r.civic(c).era > c6_rules::Era::Classical)
    {
        return None;
    }
    let percent = modifiers::sum_i32(
        r,
        s,
        TargetKind::Player,
        Channel::WonderChargePercent,
        &EvalContext::for_player(actor),
    );
    (percent > 0).then(|| Contribution {
        city: city.id,
        unit,
        project: false,
        cost: super::city_production_cost_hundredths(r, s, city, item) / 100,
        percent,
    })
}

/// Royal Society uses every remaining build charge. The price is queried at
/// contribution time, even if research has advanced since the order was set.
pub fn prepare_project(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Contribution> {
    let u = worker(r, s, actor, unit)?;
    let district = s.districts().get(s.board().district(u.plot)?)?;
    let city = s.cities().get(district.city)?;
    if city.owner != actor || city.used_project_charge {
        return None;
    }
    let item = city.active_order()?.item;
    let ProductionItem::Project(project) = item else {
        return None;
    };
    let required = r.project(project).district;
    // City Center represents the stock projects with no district prerequisite.
    let site = r.district(district.kind);
    if r.district(required).role == DistrictRole::Center
        || site.replaces.unwrap_or(site.kind) != r.district(required).replaces.unwrap_or(required)
    {
        return None;
    }
    let per_charge = modifiers::sum_i32(
        r,
        s,
        TargetKind::Player,
        Channel::ProjectChargePercent,
        &EvalContext::for_player(actor),
    );
    (per_charge > 0).then(|| Contribution {
        city: city.id,
        unit,
        project: true,
        cost: super::city_production_cost_hundredths(r, s, city, item) / 100,
        percent: per_charge * i32::from(u.charges),
    })
}

impl Contribution {
    pub(crate) fn apply(
        self,
        r: &CompiledRules,
        w: &mut WorldMut<'_>,
        rt: &SimRuntime,
    ) -> Option<ProductionItem> {
        let credit = super::production::Credit::Charge {
            cost: self.cost,
            percent: self.percent,
        };
        let completed = super::settlement::apply_production(r, w, rt, self.city, credit);
        if self.project {
            w.edit_city(self.city, |c| c.used_project_charge = true);
            w.delay_unit_death(self.unit);
        } else {
            super::consume_builder_charge(w, self.unit);
        }
        completed
    }
}
