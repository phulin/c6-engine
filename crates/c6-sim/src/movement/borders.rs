//! Directional territory access and XP2 forced relocations.
use super::placement;
mod expulsion;
use crate::WorldMut;
use crate::modifiers::{EvalContext, has_flag};
use c6_core::{CityId, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, RuleFlag, UnitDef};
use crate::state::{GameState, PlayerKind};
pub(crate) use expulsion::{annexed, center, submerging, transferred};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Territory {
    Friendly,
    Neutral,
    Enemy,
}

/// Diplomatic territory for combat recovery and start-of-turn movement.
pub(crate) fn territory(s: &GameState, actor: PlayerId, plot: PlotId) -> Territory {
    territory_of(s, actor, s.board().owner(plot))
}

pub(crate) fn territory_of(s: &GameState, actor: PlayerId, owner: Option<PlayerId>) -> Territory {
    match owner {
        None => Territory::Neutral,
        Some(owner)
            if owner == actor
                || s.suzerain(owner) == Some(actor)
                || s.diplomacy().get(actor, owner).alliance =>
        {
            Territory::Friendly
        }
        Some(_) => Territory::Enemy,
    }
}

fn enforces(r: &CompiledRules, s: &GameState, host: PlayerId) -> bool {
    r.border_civic
        .is_some_and(|civic| s.players().get(host).is_some_and(|p| p.has_civic(civic)))
}

pub(crate) fn influence_pass(
    r: &CompiledRules,
    s: &GameState,
    guest: PlayerId,
    patron: Option<PlayerId>,
) -> bool {
    patron == Some(guest)
        || has_flag(
            r,
            s,
            RuleFlag::CityStateOpenBorders,
            &EvalContext::for_player(guest),
        )
}

/// Enforcement is independent of diplomatic access. Before Early Empire a
/// visitor does not need an agreement, but gets no treaty benefits either.
#[inline]
pub(super) fn can_enter(
    r: &CompiledRules,
    s: &GameState,
    guest: PlayerId,
    host: Option<PlayerId>,
) -> bool {
    let Some(host) = host else {
        return true;
    };
    guest == host
        || s.is_at_war(guest, host)
        || s.diplomacy().has_open_borders(host, guest)
        || !enforces(r, s, host)
        || (s
            .players()
            .get(host)
            .is_some_and(|p| p.kind == PlayerKind::CityState)
            && influence_pass(r, s, guest, s.suzerain(host)))
}

pub(super) fn exempt(def: &UnitDef, s: &GameState, id: UnitId) -> bool {
    s.unit_grants(id)
        .training
        .has(c6_rules::training::Training::ArchaeologistPassage)
        || (def.great_person
            && s.great_people()
                .individual(id)
                .and_then(|person| person.definition())
                .is_some_and(|d| d.enters_foreign_lands()))
        || def.flags.ignores_closed_borders
        || def.flags.is_trader
        || def.flags.spy
}

pub(crate) fn war_change(r: &CompiledRules, w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    if ![a, b]
        .iter()
        .all(|&id| w.state().players().get(id).is_some_and(|p| p.alive))
    {
        return;
    }
    expulsion::visit(r, w, a, b, false);
    expulsion::visit(r, w, b, a, false);
}

pub(crate) fn closed(r: &CompiledRules, w: &mut WorldMut<'_>, host: PlayerId, guest: PlayerId) {
    if !w.state().is_at_war(host, guest) && !w.state().diplomacy().has_open_borders(host, guest) {
        expulsion::visit(r, w, guest, host, false);
    }
}

pub(crate) fn enforce(r: &CompiledRules, w: &mut WorldMut<'_>, host: PlayerId) {
    if !enforces(r, w.state(), host) {
        return;
    }
    for i in 0..w.state().players().slot_count() {
        let guest = PlayerId::from_index(i);
        if !can_enter(r, w.state(), guest, Some(host)) {
            expulsion::visit(r, w, guest, host, false);
        }
    }
}

pub(crate) fn liberated(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId, actor: PlayerId) {
    let c = w.state().cities().get(city).unwrap();
    if w.state().players().get(c.owner).unwrap().kind == PlayerKind::Major {
        closed(r, w, c.owner, actor);
    } else {
        expulsion::tile(r, w, c.plot, Some(actor));
    }
}

/// Maintain a single grant for a city-state even when suzerainty and
/// Gunboat Diplomacy overlap. Only loss of the last grant closes the border.
pub(crate) fn minor(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    host: PlayerId,
    patron: Option<PlayerId>,
) {
    for i in 0..w.state().players().slot_count() {
        let guest = PlayerId::from_index(i);
        let s = w.state();
        if !s
            .players()
            .get(guest)
            .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            continue;
        }
        let grant = !s.is_at_war(guest, host)
            && s.players().get(guest).unwrap().alive
            && influence_pass(r, s, guest, patron);
        if s.diplomacy().has_open_borders(host, guest) != grant {
            w.set_open_borders(host, guest, grant);
            if !grant {
                closed(r, w, host, guest);
            }
        }
    }
}

pub(crate) fn policies(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    for i in 0..w.state().players().slot_count() {
        let host = PlayerId::from_index(i);
        if w.state()
            .players()
            .get(host)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::CityState)
        {
            minor(r, w, host, w.state().suzerain(host));
        }
    }
    if has_flag(
        r,
        w.state(),
        RuleFlag::BlockRockBands,
        &EvalContext::for_player(actor),
    ) {
        for i in 0..w.state().players().slot_count() {
            let guest = PlayerId::from_index(i);
            if guest != actor {
                expulsion::visit(r, w, guest, actor, true);
            }
        }
    }
}
pub(crate) fn transfer_center(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId) {
    expulsion::tile(r, w, p, None)
}
