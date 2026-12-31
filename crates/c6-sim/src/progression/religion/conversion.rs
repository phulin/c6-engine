//! Heathen Conversion acts on every primary-layer barbarian around the apostle.
use crate::WorldMut;
use crate::state::PlayerKind;
use c6_core::{EntityId, PlayerId, PlotId, UnitId};
use c6_rules::RuleFlag;

pub fn targets(state: &crate::state::GameState, actor: PlayerId, unit: UnitId) -> Vec<UnitId> {
    let r = state.rules();

    let Some(u) = state.units().get(unit) else {
        return Vec::new();
    };
    if u.owner != actor
        || u.charges == 0
        || u.movement.is_zero()
        || !crate::modifiers::has_ability(state, u, RuleFlag::ConvertBarbarians)
    {
        return Vec::new();
    }
    state
        .board()
        .geometry()
        .neighbors_raw(u.plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .chain(std::iter::once(u.plot))
        .flat_map(|plot| state.units_at(plot))
        .filter(|&id| {
            state.units().get(id).is_some_and(|v| {
                r.unit(v.kind).on_primary_layer()
                    && state
                        .players()
                        .get(v.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
            })
        })
        .collect()
}

pub(crate) fn apply(w: &mut WorldMut<'_>, actor: PlayerId, unit: UnitId, targets: Vec<UnitId>) {
    for id in targets {
        crate::movement::ownership::change(
            w,
            id,
            actor,
            crate::movement::ownership::Source::HeathenConversion,
        );
    }
    super::spend_charges(w, unit, 1);
}
