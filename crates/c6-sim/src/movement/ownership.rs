//! Forced ownership changes create new units. The old unit's formation,
//! waypoints, pairing, modifiers and temporary command all end on removal.
use super::{
    placement,
    profile::{Member, TileNav},
};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::CompiledRules;
use c6_state::{GameState, Unit, WorldMut};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    GreatPerson,
    HeathenConversion,
    Levy,
    Recall,
}

fn destination(
    r: &CompiledRules,
    s: &GameState,
    u: &Unit,
    original: PlayerId,
    source: Source,
) -> Option<PlotId> {
    // ChangeOwner sets the original owner before validating either location.
    let member = Member::resolve_from(r, s, u, Some(original)).ok()?;
    let b = s.board();
    // XP2 checks the location before the new unit has a map layer. Its
    // defender query therefore sees no occupants at the original location.
    // Alternative sites, in contrast, explicitly use the default layer.
    let excluded = |p| b.terrain(p) == c6_rules::Terrain::Ocean && !member.ocean;
    if !excluded(u.plot)
        && (b.is_passable_land(u.plot) || b.is_navigable_water(u.plot))
        && placement::permitted(r, s, u, &member, u.plot)
    {
        return Some(u.plot);
    }
    // A Great Person's AdjustUnitOwner validates only the original tile.
    if source == Source::GreatPerson {
        return None;
    }
    placement::alternate_for(r, s, u, &member, excluded)
}

pub(crate) fn change(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: UnitId,
    recipient: PlayerId,
    source: Source,
) -> Option<UnitId> {
    let s = w.state();
    let old = s.units().get(id)?;
    let original = s.captured_from(id).unwrap_or(old.owner);
    let pos = crate::combat::air::position(r, s, old);
    // Killing a carrier also removes paired aircraft. The caller may
    // encounter their IDs later in the frozen list of eligible units.
    let old = w.remove_unit(id)?;
    let mut replacement = crate::world::fresh_unit(r, w.state(), recipient, old.kind, pos, None);
    let location = destination(r, w.state(), &replacement, original, source);
    if let Some(plot) = location {
        replacement.plot = plot;
        replacement.embarked = r.unit(old.kind).domain == c6_rules::Domain::Land
            && !TileNav::live(r, w.state(), plot).land();
    }
    let new = w.spawn_unit(replacement);
    if original != recipient {
        w.record_capture(new, original);
    }
    // Unit creation precedes placement. The initialization event follows
    // only a successful placement, after the saved state has been restored.
    crate::progression::creation_effects(r, w, new, source == Source::Levy);
    if location.is_none() {
        w.remove_unit(new);
        return None;
    }
    w.edit_unit(new, |u| {
        if old.charges > 0 && r.unit(old.kind).build_charges {
            u.charges = old.charges;
        }
        u.hp = old.hp;
        u.formation = old.formation;
        u.promotions = old.promotions;
        u.level = old.level;
        u.xp = old.xp;
        u.movement = MovementPoints::ZERO;
        u.acted_this_turn = true;
    });
    Some(new)
}
