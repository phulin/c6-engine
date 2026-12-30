//! Heathen Conversion acts on every primary-layer barbarian around the apostle.
use crate::SimRuntime;
use crate::WorldMut;
use crate::state::{GameState, PlayerKind};
use c6_core::{EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, RuleFlag};

pub fn targets(
    r: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    actor: PlayerId,
    unit: UnitId,
) -> Vec<UnitId> {
    let Some(u) = s.units().get(unit) else {
        return Vec::new();
    };
    if u.owner != actor
        || u.charges == 0
        || u.movement.is_zero()
        || !crate::modifiers::has_ability(r, s, u, RuleFlag::ConvertBarbarians)
    {
        return Vec::new();
    }
    s.board()
        .geometry()
        .neighbors_raw(u.plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .chain(std::iter::once(u.plot))
        .flat_map(|plot| rt.units_at(plot))
        .filter(|&id| {
            s.units().get(id).is_some_and(|v| {
                r.unit(v.kind).on_primary_layer()
                    && s.players()
                        .get(v.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
            })
        })
        .collect()
}

pub(crate) fn apply(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    unit: UnitId,
    targets: Vec<UnitId>,
) {
    for id in targets {
        crate::movement::ownership::change(
            r,
            w,
            id,
            actor,
            crate::movement::ownership::Source::HeathenConversion,
        );
    }
    super::spend_charges(w, unit, 1);
}
