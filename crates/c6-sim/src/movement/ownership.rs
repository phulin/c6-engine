//! Forced ownership changes create new units. The old unit's formation,
//! waypoints, pairing, modifiers and temporary command all end on removal.
use super::{
    placement,
    profile::{Member, TileNav},
};
use crate::WorldMut;
use crate::state::Unit;
use c6_core::{PlayerId, PlotId, UnitId};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    GreatPerson,
    HeathenConversion,
    Clan,
    Levy,
    Recall,
}

fn destination(w: &WorldMut<'_>, u: &Unit, original: PlayerId, source: Source) -> Option<PlotId> {
    let s = w.state();
    // ChangeOwner sets the original owner before validating either location.
    let member = Member::resolve_from(s, u, Some(original)).ok()?;
    // XP2 checks the location before the new unit has a map layer. Its
    // defender query therefore sees no occupants at the original location.
    // Alternative sites, in contrast, explicitly use the default layer.
    if placement::initial(s, u, &member) {
        return Some(u.plot);
    }
    // A Great Person's AdjustUnitOwner validates only the original tile.
    if source == Source::GreatPerson {
        return None;
    }
    placement::alternate_for(s, u, &member, 10)
}

pub(crate) fn change(
    w: &mut WorldMut<'_>,
    id: UnitId,
    recipient: PlayerId,
    source: Source,
) -> Option<UnitId> {
    let r = w.rules();
    let s = w.state();
    let old = s.units().get(id)?;
    let original = s.captured_from(id).unwrap_or(old.owner);
    let pos = old.plot;
    // CityHasGarrisonUnit subscribes to the owner's combat moves. Returning
    // a levy removes the defender and places its replacement for another
    // player, leaving Retainers active until the next move (Windows 54).
    if let Some(d) = s.board().district(pos).and_then(|d| s.districts().get(d))
        && let Some(city) = s.cities().get(d.city)
        && city.owner == old.owner
        && s.players()
            .get(old.owner)?
            .has_policy_effects(c6_core::PolicyKind::Retainers)
        && crate::economy::garrisons(s, city).any(|u| u.id == id)
    {
        w.retain_garrison(old.owner, city.id);
    }
    // Killing a carrier also removes paired aircraft. The caller may
    // encounter their IDs later in the frozen list of eligible units.
    super::change_escort(w, id, None);
    let old = crate::lifecycle::destroy_unit(w, id)?;
    let mut replacement = crate::world::fresh_unit(w.state(), recipient, old.kind, pos, None);
    let location = destination(w, &replacement, original, source);
    if let Some(plot) = location {
        replacement.plot = plot;
        replacement.embarked = r.unit(old.kind).domain == c6_rules::Domain::Land
            && !TileNav::live(w.state(), plot).land();
    }
    let new = if location.is_some() {
        w.spawn_unit(replacement)
    } else {
        w.spawn_unplaced(replacement)
    };
    if original != recipient && source != Source::Clan {
        w.record_capture(new, original);
    }
    // Unit creation precedes placement. The initialization event follows
    // only a successful placement, after the saved state has been restored.
    crate::progression::creation_effects(w, new, source == Source::Levy);
    if location.is_none() {
        crate::lifecycle::destroy_unit(w, new);
        return None;
    }
    placement::finish_placement(w, new);
    if old.build_charges(r) > 0 && !r.unit(w.unit(new).kind).great_person {
        w.set_unit_charges(new, old.build_charges(r));
    }
    w.set_unit_hp(new, old.hp);
    crate::combat::formations::set_rank(w, new, old.formation);
    // ChangeOwner restores promotions before the saved level and XP.
    // SetPromotion emits the earned signal on the fresh unit.
    for i in old.promotions.iter_ones() {
        crate::progression::choices::set(w, new, c6_core::PromotionKind::new(i as u16));
    }
    w.set_unit_level(new, old.level);
    w.set_unit_xp(new, old.xp);
    super::finish_unit_moves(w, new);
    Some(new)
}
