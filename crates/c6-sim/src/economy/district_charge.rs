//! A build charge applies to the active district before the unit finishes moving.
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
        cost: order.cost / 100,
        percent,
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
        super::consume_builder_charge(w, self.unit);
        completed
    }
}
