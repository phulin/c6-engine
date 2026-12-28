//! Forced ownership changes create new units. The old unit's formation,
//! waypoints, pairing, modifiers and temporary command all end on removal.
use super::{
    placement,
    profile::{Member, TileNav},
};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId};
use c6_rules::CompiledRules;
use c6_state::{Unit, WorldMut};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    GreatPerson,
    HeathenConversion,
    Clan,
    Levy,
    Recall,
}

fn destination(
    r: &CompiledRules,
    w: &WorldMut<'_>,
    u: &Unit,
    original: PlayerId,
    source: Source,
) -> Option<PlotId> {
    let s = w.state();
    // ChangeOwner sets the original owner before validating either location.
    let member = Member::resolve_from(r, s, u, Some(original)).ok()?;
    // XP2 checks the location before the new unit has a map layer. Its
    // defender query therefore sees no occupants at the original location.
    // Alternative sites, in contrast, explicitly use the default layer.
    if placement::initial(r, s, u, &member) {
        return Some(u.plot);
    }
    // A Great Person's AdjustUnitOwner validates only the original tile.
    if source == Source::GreatPerson {
        return None;
    }
    placement::alternate_for(r, s, w.pending_changes(), u, &member, 10)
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
    let old = crate::lifecycle::destroy_unit(r, w, id)?;
    let mut replacement = crate::world::fresh_unit(r, w.state(), recipient, old.kind, pos, None);
    let location = destination(r, w, &replacement, original, source);
    if let Some(plot) = location {
        replacement.plot = plot;
        replacement.embarked = r.unit(old.kind).domain == c6_rules::Domain::Land
            && !TileNav::live(r, w.state(), plot).land();
    }
    let new = if location.is_some() {
        w.spawn_placed(r, replacement)
    } else {
        w.spawn_unplaced(replacement)
    };
    if original != recipient && source != Source::Clan {
        w.record_capture(new, original);
    }
    // Unit creation precedes placement. The initialization event follows
    // only a successful placement, after the saved state has been restored.
    crate::progression::creation_effects(r, w, new, source == Source::Levy);
    if location.is_none() {
        crate::lifecycle::destroy_unit(r, w, new);
        return None;
    }
    placement::finish_placement(r, w, new);
    w.edit_unit(new, |u| {
        if old.build_charges(r) > 0 && !r.unit(u.kind).great_person {
            u.charges = old.build_charges(r);
        }
        u.hp = old.hp;
    });
    crate::combat::formations::set_rank(r, w, new, old.formation);
    // ChangeOwner restores promotions before the saved level and XP.
    // SetPromotion emits the earned signal on the fresh unit.
    for i in old.promotions.iter_ones() {
        crate::progression::choices::set(r, w, new, c6_core::PromotionKind::new(i as u16));
    }
    w.edit_unit(new, |u| {
        u.level = old.level;
        u.xp = old.xp;
        u.movement = MovementPoints::ZERO;
        u.acted_this_turn = true;
    });
    Some(new)
}
