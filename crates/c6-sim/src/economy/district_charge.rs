//! Immediate district and district-project contributions by units with build charges.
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

pub fn prepare(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    unit: UnitId,
) -> Option<Contribution> {
    let u = s.units().get(unit)?;
    let def = r.unit(u.kind);
    if u.owner != actor
        || u.movement.is_zero()
        || u.charges == 0
        || !def.build_charges
        || def.great_person
        || s.board().owner(u.plot).is_some_and(|p| p != actor)
    {
        return None;
    }
    let district = s.districts().get(s.board().district(u.plot)?)?;
    let d = r.district(district.kind);
    if district.completed || d.role == DistrictRole::Center {
        return None;
    }
    let city = s.cities().get(district.city)?;
    let order = city.active_order()?;
    // XP2 compares types, even when the city has several sites of the same kind.
    if !matches!(order.item,ProductionItem::District{kind,..} if kind==d.kind) {
        return None;
    }
    let mut percent = modifiers::sum_i32(
        r,
        s,
        TargetKind::Player,
        Channel::DistrictChargePercent,
        &EvalContext::for_player(actor),
    );
    if percent <= 0 && def.flags.engineer {
        percent = i32::from(d.engineer_charge_percent);
    }
    (percent > 0).then_some(Contribution {
        city: district.city,
        unit,
        project: false,
        cost: order.cost / 100,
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
    let u = s.units().get(unit)?;
    let def = r.unit(u.kind);
    if u.owner != actor
        || u.movement.is_zero()
        || u.charges == 0
        || !def.build_charges
        || def.great_person
        || s.board().owner(u.plot).is_some_and(|p| p != actor)
    {
        return None;
    }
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
            w.remove_unit(self.unit);
        } else {
            super::consume_builder_charge(w, self.unit);
        }
        completed
    }
}
