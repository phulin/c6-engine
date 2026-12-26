//! Heathen Conversion acts on every primary-layer barbarian around the apostle.
use crate::SimRuntime;
use c6_core::{EntityId, MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, RuleFlag};
use c6_state::{GameState, PlayerKind, WorldMut};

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
    if w.state().units().get(unit).unwrap().charges == 1 {
        w.remove_unit(unit);
    } else {
        w.edit_unit(unit, |u| {
            u.movement = MovementPoints::ZERO;
            u.acted_this_turn = true;
            u.charges -= 1;
        });
    }
}
