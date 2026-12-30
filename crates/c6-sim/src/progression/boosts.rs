//! Gathering Storm research events. Count live possessions only when a stock
//! trigger fires. A completed boost may itself finish a prerequisite.
use super::{boost_civic, boost_tech};
use crate::WorldMut;
use crate::state::{GameState, Player, PlayerKind};
use c6_core::{CityId, CivicKind, EntityId, PlayerId, PlotId, TechKind};
use c6_rules::{CompiledRules, StockIds, boosts::Reward};

mod construction;
mod military;
mod random;
pub(crate) use construction::*;
pub(crate) use military::*;
pub(crate) use random::{eurekas, inspirations};

fn fire(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, reward: Reward) {
    match reward {
        Reward::Eureka(t) => boost_tech(r, w, actor, t),
        Reward::Inspiration(c) => boost_civic(r, w, actor, c),
    };
}

/// Both research trees first truncate to a whole yield and then divide by
/// cost at eight fractional bits before adding player percentage modifiers.
pub(super) fn amount(cost: i32, percent: i32, extra: i32) -> i32 {
    let whole = i64::from(cost / 100);
    let base = whole * i64::from(percent) / 100;
    let rate = base * 256 / whole * 100 + i64::from(extra) * 256;
    (whole * rate / (256 * 100)) as i32 * 100
}

pub(super) fn researched(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, k: TechKind) {
    crate::diplomacy::quests::researched(r, w, actor, crate::state::quests::Quest::Eureka(k));
    let Some(b) = &r.boosts else { return };
    for &(tech, civic) in &b.technology {
        if tech == k {
            boost_civic(r, w, actor, civic);
        }
    }
}
pub(crate) fn resource_revealed(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    resource: c6_core::ResourceKind,
    plot: PlotId,
) {
    if let Some(b) = &r.boosts
        && let Some((_, reward)) = b.resource_rewards().find(|&(id, _)| id == resource)
    {
        let def = r.resource(resource);
        let s = w.state();
        let map = s.board();
        if map.owner(plot) == Some(actor)
            && map.resource(plot) == Some(resource)
            && map.improvement(plot) == Some(def.improvement_on(map.terrain(plot)))
            && !map.is_improvement_pillaged(plot)
        {
            fire(r, w, actor, reward);
        }
    }
}

pub(super) fn cultured(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, k: CivicKind) {
    crate::diplomacy::quests::researched(r, w, actor, crate::state::quests::Quest::Inspiration(k));
    let Some(b) = &r.boosts else { return };
    for &(civic, tech) in &b.civic {
        if civic == k {
            boost_tech(r, w, actor, tech);
        }
    }
}

pub(crate) fn government(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, tier: u8) {
    if let Some(b) = &r.boosts
        && let 2..=4 = tier
    {
        fire(r, w, actor, b.government[(tier - 2) as usize]);
    }
}

pub(crate) fn met(r: &CompiledRules, w: &mut WorldMut<'_>, a: PlayerId, b: PlayerId) {
    let mut events = Vec::new();
    met_with_events(r, w, a, b, &mut events);
    crate::diplomacy::war::defer(w, events);
}

pub(crate) fn met_with_events(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
    events: &mut Vec<crate::GameEvent>,
) {
    if a == b
        || w.state().diplomacy().has_met(a, b)
        || [a, b]
            .into_iter()
            .any(|id| !w.state().players().get(id).is_some_and(|p| p.alive))
    {
        return;
    }
    w.set_met(a, b);
    crate::diplomacy::opinion::governments(r, w, a, b);
    crate::diplomacy::opinion::accepted_conversion(w, a, b);
    crate::diplomacy::opinion::accepted_conversion(w, b, a);
    // Player::Manager::Meet returns before OnPlayersMet for barbarians.
    if [a, b].into_iter().any(|id| {
        w.state()
            .players()
            .get(id)
            .is_some_and(|p| p.kind == PlayerKind::Barbarian)
    }) {
        return;
    }
    w.sample_friendly_meetings(a);
    w.sample_friendly_meetings(b);
    super::ages::exploration::contact(r, w, a, b);
    crate::diplomacy::quests::met(r, w, a, b, events);
    for (owner, other) in [(a, b), (b, a)] {
        let s = w.state();
        let Some(p) = s.players().get(owner) else {
            continue;
        };
        if p.kind == PlayerKind::Major
            && s.players()
                .get(other)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            let bonus = crate::modifiers::sum_i32(
                r,
                s,
                c6_rules::TargetKind::Player,
                c6_rules::Channel::TradeCapacityOnMeeting,
                &crate::modifiers::EvalContext::for_player(owner),
            );
            if bonus > 0
                && let Some(mut p) = w.player_mut(owner)
            {
                p.set_trade_capacity(p.trade_capacity.saturating_add(bonus as u8));
            }
            if let Some(def) = &r.boosts {
                boost_tech(r, w, owner, def.writing);
            }
        }
        // GetNumMinorsMet counts other ever-alive minors for both parties,
        // including a city-state meeting a peer through a suzerain war.
        let Some(def) = &r.boosts else { continue };
        let s = w.state();
        if s.players()
            .iter()
            .filter(|(id, p)| {
                *id != owner && p.kind == PlayerKind::CityState && s.diplomacy().has_met(owner, *id)
            })
            .nth(2)
            .is_some()
        {
            boost_civic(r, w, owner, def.city_states);
        }
    }
}

pub fn on_major_met(r: &CompiledRules, ids: StockIds, w: &mut WorldMut<'_>, actor: PlayerId) {
    boost_tech(r, w, actor, ids.writing);
}

pub fn on_city_founded(
    r: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: PlotId,
) {
    if w.state().board().is_coastal_land(plot) {
        boost_tech(r, w, actor, ids.sailing);
    }
}

pub(crate) fn population(r: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let Some(b) = &r.boosts else { return };
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let (owner, pop) = (c.owner, c.population);
    empire_population(r, w, owner, b.empire);
    for &(need, civic) in &b.population {
        if pop >= need {
            boost_civic(r, w, owner, civic);
        }
    }
}

pub(crate) fn empire_population(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    inspiration: CivicKind,
) {
    let s = w.state();
    let Some(p) = s.players().get(actor) else {
        return;
    };
    if !p.has_civic(inspiration)
        && !p.civic_boosts.contains(inspiration.index())
        && cities(s, p).map(|c| u32::from(c.population)).sum::<u32>() >= 6
    {
        boost_civic(r, w, actor, inspiration);
    }
}

fn cities<'a>(s: &'a GameState, p: &'a Player) -> impl Iterator<Item = &'a crate::state::City> {
    p.cities.iter().filter_map(|&id| s.cities().get(id))
}
fn territory(s: &GameState, actor: PlayerId) -> impl Iterator<Item = PlotId> + '_ {
    s.players()
        .get(actor)
        .into_iter()
        .flat_map(move |p| cities(s, p))
        .flat_map(|c| c.territory.iter().copied())
        .filter(move |&plot| s.board().owner(plot) == Some(actor))
}

pub(crate) fn on_route_started(
    r: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    let count = crate::economy::trade::active_route_count(w.state(), actor);
    if count >= 4 {
        boost_civic(r, w, actor, ids.c_medieval_faires);
    }
    if count >= 1 {
        boost_tech(r, w, actor, ids.currency);
    }
}

#[test]
fn stock_boosts_truncate_before_dividing_and_after_modifiers() {
    assert_eq!(amount(5000, 40, 0), 1900);
    assert_eq!(amount(5000, 40, 10), 2400);
    // 73 yields -> 29 -> 101/256 -> 28.
    assert_eq!(amount(7300, 40, 0), 2800);
    assert_eq!(amount(7300, 40, 10), 3600);
    assert_eq!(amount(372000, 90, 0), 334200);
}
