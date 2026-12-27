//! Resolve primary-layer occupants in reverse arrival order. Ordinary movement
//! places the group before capture. Combat and coastal raids attempt it first.
use crate::runtime::SimRuntime;
use c6_core::{CityId, MovementPoints, PlotId, UnitId};
use c6_rules::CompiledRules;
use c6_state::{GameState, WorldMut};

/// A multi-unit captor tests CanAddUnit, including colocation, against
/// the victim's original formation. Success does not link the new unit.
pub(crate) fn compatible(
    r: &CompiledRules,
    s: &GameState,
    captor: UnitId,
    captive: UnitId,
) -> bool {
    let a = s.units().get(captor).unwrap();
    let b = s.units().get(captive).unwrap();
    if a.escort.is_none() {
        return true;
    }
    if a.plot != b.plot {
        return false;
    }
    let class = |id| r.unit(s.units().get(id).unwrap().kind).formation;
    !s.escort_group(captor).members().any(|x| {
        s.escort_group(captive)
            .members()
            .any(|y| x == y || class(x) == class(y))
    })
}

pub(crate) fn replace(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    captor: UnitId,
    captive: UnitId,
    placed: impl FnOnce(&mut WorldMut<'_>, UnitId),
) -> UnitId {
    replace_as(r, w, captor, captive, None, placed)
}

/// XP2 initializes a combat captive as the specified unit type before
/// validating its placement. A failed placement still consumes the fresh ID.
pub(crate) fn convert(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    captor: UnitId,
    captive: UnitId,
    kind: c6_core::UnitKind,
) -> Option<UnitId> {
    let id = replace_as(r, w, captor, captive, Some(kind), |_, _| {});
    let u = w.state().units().get(id).unwrap();
    if !super::placement::valid_at(r, w.state(), u, u.plot) {
        w.remove_unit(id);
        return None;
    }
    Some(id)
}

fn replace_as(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    captor: UnitId,
    captive: UnitId,
    convert: Option<c6_core::UnitKind>,
    placed: impl FnOnce(&mut WorldMut<'_>, UnitId),
) -> UnitId {
    let previous = w.remove_unit(captive).expect("validated captive");
    let actor = w.state().units().get(captor).expect("validated captor");
    let (owner, tribe) = (actor.owner, actor.tribe);
    let id = crate::world::spawn_unit(
        r,
        w,
        owner,
        convert.unwrap_or(previous.kind),
        previous.plot,
        tribe,
    );
    w.record_capture(id, previous.owner);
    if r.unit(previous.kind).formation == c6_rules::FormationClass::Civilian
        && convert.is_none()
        && w.state()
            .players()
            .get(owner)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::Barbarian)
    {
        w.record_barbarian_capture(id, captor);
    }
    placed(w, id);
    w.edit_unit(id, |u| {
        // Capture restores positive build charges alone. A Mountie's park
        // charges must not become the Eagle Warrior's builder charges.
        if previous.charges > 0 && r.unit(previous.kind).build_charges {
            u.charges = previous.charges;
        }
        u.hp = match convert {
            Some(kind) if r.unit(kind).melee > 0 => c6_state::Unit::MAX_HP / 4,
            Some(_) => c6_state::Unit::MAX_HP,
            None => previous.hp,
        };
        u.embarked = previous.embarked;
        u.religion = previous.religion;
        u.movement = MovementPoints::ZERO;
        u.acted_this_turn = true;
    });
    id
}

pub(crate) fn resolve(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    captor: UnitId,
    captive: UnitId,
    offlimits: Option<CityId>,
) -> Option<UnitId> {
    let u = w.state().units().get(captive)?;
    let def = r.unit(u.kind);
    if def.retreats_when_captured()
        && let Some(plan) = super::transfer::retreat_excluding(r, w.state(), rt, u, offlimits)
    {
        plan.apply(w);
    } else if def.flags.capturable_civilian && compatible(r, w.state(), captor, captive) {
        return Some(replace(r, w, captor, captive, |_, _| {}));
    } else {
        w.remove_unit(captive);
    }
    None
}

pub(crate) fn clear(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    mover: UnitId,
    plot: PlotId,
) -> Vec<UnitId> {
    let mut created = Vec::new();
    let mut captor = mover;
    let mut captures = false;
    for id in w.state().escort_group(mover).members() {
        let def = r.unit(w.state().units().get(id).unwrap().kind);
        captures |= def.can_capture_on_entry();
        captor = id;
        if def.is_combat() {
            break;
        }
    }
    if !captures {
        return created;
    }
    let actor = w.state().units().get(captor).unwrap().owner;
    let targets: Vec<_> = rt
        .units_at(plot)
        .filter(|&id| {
            let Some(u) = w.state().units().get(id) else {
                return false;
            };
            let def = r.unit(u.kind);
            u.plot == plot
                && w.state().is_at_war(actor, u.owner)
                && def.on_primary_layer()
                // Formation movement only captures noncombat units.
                // Overrun bases evacuate their aircraft at activation.
                && !def.is_combat()
        })
        .collect();
    for id in targets.into_iter().rev() {
        if let Some(new) = resolve(r, w, rt, captor, id, None) {
            created.push(new);
        }
    }
    created
}
