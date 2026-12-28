//! Resolve primary-layer occupants in reverse arrival order. Ordinary movement
//! places the group before capture. Combat and coastal raids attempt it first.
use crate::runtime::SimRuntime;
use c6_core::{CityId, PlotId, UnitId};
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
    // CanAddUnit compares against the first member even after a partial
    // expulsion has separated the combat member from the captain.
    let first = s.escort_group(captor).first();
    if s.units().get(first).unwrap().plot != b.plot || b.hp <= 0 {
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
) -> Option<UnitId> {
    replace_as(r, w, captor, captive, None)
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
    replace_as(r, w, captor, captive, Some(kind))
}

fn replace_as(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    captor: UnitId,
    captive: UnitId,
    convert: Option<c6_core::UnitKind>,
) -> Option<UnitId> {
    let previous = w.state().units().get(captive)?;
    if previous.escort.is_some() {
        super::change_escort(r, w, captive, None);
    }
    let previous = crate::lifecycle::destroy_unit(r, w, captive)?;
    let actor = w.state().units().get(captor).expect("validated captor");
    let (owner, tribe) = (actor.owner, actor.tribe);
    let replacement = crate::world::fresh_unit(
        r,
        w.state(),
        owner,
        convert.unwrap_or(previous.kind),
        previous.plot,
        tribe,
    );
    // InitUnit starts off-map. An invalid replacement consumes an ID
    // but never arrives, reveals terrain or triggers neighboring camps.
    let s = w.state();
    let valid = super::profile::Member::resolve_from(r, s, &replacement, Some(previous.owner))
        .is_ok_and(|member| super::placement::initial(r, s, &replacement, &member));
    let id = if valid {
        w.spawn_placed(r, replacement)
    } else {
        w.spawn_unplaced(replacement)
    };
    // Player::Units::Create dispatches OnUnitCreated even if placement
    // later fails. TryCaptureUnit deliberately overwrites original ownership
    // with the immediate predecessor, including recovery from barbarians.
    crate::progression::unit_created(r, w, id);
    w.record_capture(id, previous.owner);
    if !valid {
        crate::lifecycle::destroy_unit(r, w, id);
        return None;
    }
    if r.unit(previous.kind).formation == c6_rules::FormationClass::Civilian
        && convert.is_none()
        && w.state()
            .players()
            .get(owner)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::Barbarian)
    {
        w.record_barbarian_capture(id, captor);
    }
    // Placement activates the site while the replacement is still at
    // full health, before TryCaptureUnit restores damage and charges.
    super::placement::finish_placement(r, w, id);
    w.edit_unit(id, |u| {
        // Capture restores positive build charges alone. A Mountie's park
        // charges must not become the Eagle Warrior's builder charges.
        if previous.build_charges(r) > 0 && !r.unit(u.kind).great_person {
            u.charges = previous.build_charges(r);
        }
        u.hp = match convert {
            Some(kind) if r.unit(kind).melee > 0 => c6_state::Unit::MAX_HP / 4,
            Some(_) => c6_state::Unit::MAX_HP,
            None => previous.hp,
        };
        u.embarked = previous.embarked;
        u.religion = previous.religion;
    });
    super::finish_unit_moves(w, id);
    Some(id)
}

/// A failed placement still reports a capture to AttackInto. Only a
/// failed capture attempt gives the attacker a kill.
pub(crate) enum Resolution {
    Captured(Option<UnitId>),
    Retreated,
    Failed,
}

pub(crate) fn try_capture(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    captor: UnitId,
    captive: UnitId,
    offlimits: Option<CityId>,
) -> Resolution {
    let u = w.state().units().get(captive).expect("live target");
    let def = r.unit(u.kind);
    if def.retreats_when_captured()
        && let Some(plan) = super::transfer::retreat(r, w.state(), u, offlimits)
    {
        plan.apply_retreat(w);
        Resolution::Retreated
    } else if def.flags.capturable_civilian && compatible(r, w.state(), captor, captive) {
        Resolution::Captured(replace(r, w, captor, captive))
    } else {
        Resolution::Failed
    }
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
        // Elimination can have removed later occupants of the frozen list.
        if w.state().units().get(id).is_none() {
            continue;
        }
        match try_capture(r, w, captor, id, None) {
            Resolution::Captured(Some(new)) => created.push(new),
            Resolution::Failed => {
                crate::lifecycle::destroy_unit(r, w, id);
            }
            Resolution::Retreated | Resolution::Captured(None) => {}
        }
    }
    created
}
