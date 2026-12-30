//! XP2 alliance points use quarter units and belong to the pair, independently
//! of the agreement type. Only active alliances change the balance.
use super::deals::treaty_duration;
use crate::WorldMut;
use crate::{
    modifiers::{self, EvalContext},
    progression,
};
use c6_core::PlayerId;
use c6_rules::{Alliance, Channel, CompiledRules, StockIds, TargetKind};
use crate::state::{GameState, PlayerKind};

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

/// Bilateral information displayed for an active alliance. All point
/// amounts use the same quarter units as Relation::alliance_points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllianceProgress {
    pub kind: Alliance,
    pub level: u8,
    pub points: i32,
    pub points_for_level: i32,
    pub points_per_turn: i32,
    /// Zero is the last playable day. The treaty ends on the next wrap.
    pub turns_remaining: u32,
}

pub fn progress(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    other: PlayerId,
) -> Option<AllianceProgress> {
    let d = s
        .diplomacy()
        .deals()
        .iter()
        .find(|d| d.active && d.between(actor, other) && d.terms.alliance.is_some())?;
    if !living_pair(s, actor, other) {
        return None;
    }
    let (level, points, points_for_level) = s
        .diplomacy()
        .get(actor, other)
        .alliance_progress(s.game_speed());
    Some(AllianceProgress {
        kind: d.terms.alliance?,
        level,
        points,
        points_for_level,
        points_per_turn: points_per_turn(rules, s, actor, other),
        turns_remaining: d.expires.saturating_sub(s.turn()),
    })
}

fn living_pair(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
    [a, b].into_iter().all(|id| {
        s.players()
            .get(id)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    })
}

/// DiplomaticRelations first awards every living pair, then checks
/// declarations in seat order. A level gained on the expiration sweep
/// can still grant Chemistry or exchange maps before access closes.
pub(super) fn advance(
    rules: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    events: &mut Vec<crate::GameEvent>,
) {
    let s = w.state();
    let mut treaties: Vec<_> = s
        .diplomacy()
        .deals()
        .iter()
        .filter(|d| {
            d.active
                && (d.terms.alliance.is_some() || d.terms.friendship)
                && living_pair(s, d.from, d.to)
        })
        .map(|d| {
            (
                d.from.min(d.to),
                d.from.max(d.to),
                d.terms.alliance,
                d.expires,
            )
        })
        .collect();
    treaties.sort_unstable_by_key(|&(a, b, _, _)| (a, b));
    for &(a, b, kind, _) in &treaties {
        if kind.is_none() {
            continue;
        }
        let s = w.state();
        let old = s.diplomacy().get(a, b);
        let points = old.alliance_points + points_per_turn(rules, s, a, b);
        let shared = crate::visibility::allied_sight(rules, s, a, b);
        let power = crate::economy::power::Cardiff::alliance(s, kind);
        w.set_alliance_points(a, b, points);
        let s = w.state();
        if s.diplomacy().get(a, b).alliance_level(s.game_speed())
            != old.alliance_level(s.game_speed())
        {
            if let Some(power) = power {
                power.resolve(rules, w);
            }
            crate::visibility::grant_pair(rules, w, a, b, shared);
            check_chemistry(rules, ids, w, a, b);
        }
    }
    let turn = w.state().turn();
    let period = treaty_duration(w.state());
    for (a, b, kind, expires) in treaties {
        let s = w.state();
        if turn > expires {
            let Some((index, deal)) = s.diplomacy().deals().iter().enumerate().find(|(_, d)| {
                d.active
                    && d.between(a, b)
                    && d.terms.alliance == kind
                    && (kind.is_some() || d.terms.friendship)
            }) else {
                continue;
            };
            let (from, to) = (deal.from, deal.to);
            let power = crate::economy::power::Cardiff::alliance(s, kind);
            w.remove_deal(index);
            if kind == Some(Alliance::Economic) {
                for id in [a, b] {
                    crate::economy::detach_lost_bonuses(w, id);
                }
            }
            if let Some(power) = power {
                power.resolve(rules, w);
            }
            if kind.is_some() {
                // SetHasAllied ends the lower seat's incoming access first.
                crate::movement::borders::closed(rules, w, b, a);
                crate::movement::borders::closed(rules, w, a, b);
            }
            events.push(crate::GameEvent::DealChanged {
                from,
                to,
                status: super::deals::Status::Expired,
            });
        } else if kind == Some(Alliance::Research)
            && turn > period
            && turn == expires
            && s.diplomacy().get(a, b).alliance_level(s.game_speed()) >= 2
        {
            // Research period and treaty duration are both half-scaled
            // 30. ResetAllianceDuration restarts both clocks together.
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
