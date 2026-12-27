//! XP2 alliance points use quarter units and belong to the pair, independently
//! of the agreement type. Only active alliances change the balance.
use super::deals::treaty_duration;
use crate::{
    modifiers::{self, EvalContext},
    progression,
};
use c6_core::PlayerId;
use c6_rules::{Alliance, Channel, CompiledRules, StockIds, TargetKind};
use c6_state::{GameState, PlayerKind, WorldMut};

pub(super) fn has_route(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
    s.trade_routes().iter().any(|(_, route)| {
        route.owner == a
            && s.cities()
                .get(route.destination)
                .is_some_and(|c| c.owner == b)
    })
}

pub fn points_per_turn(rules: &CompiledRules, s: &GameState, a: PlayerId, b: PlayerId) -> i32 {
    let bonus = |channel| {
        [a, b]
            .into_iter()
            .map(|id| {
                modifiers::sum_i32(
                    rules,
                    s,
                    TargetKind::Player,
                    channel,
                    &EvalContext::for_player(id),
                )
            })
            .sum::<i32>()
    };
    let routes = i32::from(has_route(s, a, b)) + i32::from(has_route(s, b, a));
    let mut points = 4 + bonus(Channel::AlliancePoints);
    if routes > 0 {
        points += routes * (1 + bonus(Channel::AllianceTradePoints));
    }
    let common = s.diplomacy().war_mask(a).0 & s.diplomacy().war_mask(b).0;
    if common != 0
        && s.players().iter().any(|(id, p)| {
            p.alive && p.kind == PlayerKind::Major && common & (1 << id.index()) != 0
        })
    {
        points += bonus(Channel::AllianceWarPoints);
    }
    points
}

pub(super) fn check_chemistry(
    rules: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    a: PlayerId,
    b: PlayerId,
) {
    for id in [a, b] {
        if w.state().living_allies(id).any(|(other, _)| {
            w.state()
                .diplomacy()
                .get(id, other)
                .alliance_level(w.state().game_speed())
                >= 2
        }) {
            progression::boost_tech(rules, w, id, ids.chemistry);
        }
    }
}

pub(super) fn advance(rules: &CompiledRules, ids: StockIds, w: &mut WorldMut<'_>) {
    // Points are awarded before expiry. Research sharing follows expiry,
    // counts from the latest declaration and starts only after the first research period.
    for i in 0..w.state().diplomacy().deals().len() {
        let s = w.state();
        let deal = &s.diplomacy().deals()[i];
        let expires = deal.expires;
        let Some(kind) = deal.terms.alliance.filter(|_| deal.active) else {
            continue;
        };
        let (a, b) = (deal.from.min(deal.to), deal.from.max(deal.to));
        if ![a, b].into_iter().all(|id| {
            s.players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        }) {
            continue;
        }
        let old = s.diplomacy().get(a, b);
        let points = old.alliance_points + points_per_turn(rules, s, a, b);
        let shared = crate::visibility::allied_sight(rules, s, a, b);
        w.set_alliance_points(a, b, points);
        let level = w
            .state()
            .diplomacy()
            .get(a, b)
            .alliance_level(w.state().game_speed());
        if level != old.alliance_level(w.state().game_speed()) {
            crate::visibility::grant_pair(rules, w, a, b, shared);
            check_chemistry(rules, ids, w, a, b);
        }
        if kind == Alliance::Research
            && level >= 2
            && w.state().turn() > treaty_duration(w.state())
            && w.state().turn() == expires
        {
            for (id, other) in [(a, b), (b, a)] {
                if let Some(tech) = crate::espionage::best_boost(rules, w.state(), id, other) {
                    progression::boost_tech(rules, w, id, tech);
                }
            }
        }
    }
}

pub(crate) fn add_yields(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    total: &mut crate::economy::IncomeQ8,
    pct: c6_core::Yields,
) {
    let mut share = 0;
    if total.culture != 0
        && let Some(ally) = s
            .ally_at_level(actor, Alliance::Cultural, 3)
            .and_then(|id| s.players().get(id))
    {
        // XP2 forms the share as a Q8 fraction before multiplying each city's output.
        let fraction = 10 * 256 / 100;
        let mut batch = crate::modifiers::YieldBatch::new(rules, s);
        share = ally
            .cities
            .iter()
            .map(|&id| {
                let culture = crate::economy::opening_yields(&mut batch, id)
                    .income
                    .culture;
                culture * fraction / 256
            })
            .sum::<i64>();
    }
    if let Some(religion) = s
        .ally_at_level(actor, Alliance::Religious, 3)
        .and_then(|id| s.players().get(id)?.religion)
        && let Some(p) = s.players().get(actor)
    {
        total.faith += p
            .cities
            .iter()
            .filter_map(|&id| s.cities().get(id))
            .map(|c| i64::from(c.followers(religion)) * 256)
            .sum::<i64>();
    }
    // XP2 converts the share to a percentage of the already modified
    // attribute, then adds that percentage to the original modifier.
    let base = total.culture;
    total.modify(pct, 0);
    if share > 0 && total.culture > 0 {
        let extra = share * 100 * 256 / total.culture;
        total.culture = base + ((base * (i64::from(pct.culture) * 256 + extra)) >> 8) / 100;
    }
}
