//! Tourism is applied during DoCulture. Each destination keeps its own
//! visitor count, which can change even when this turn's output is zero.
mod lens;
mod locations;
use crate::WorldMut;
use crate::modifiers::{self, EvalContext};
use crate::state::{GameState, Player, PlayerKind, Victory, VictoryKind};
use c6_core::Q8;
use c6_core::{BitMask64, PlayerId, ReligionId};
use c6_rules::{Channel, CompiledRules, RuleFlag, TargetKind};
pub use lens::tourism_at;

#[derive(Default)]
struct Output {
    cities: Vec<CityTourism>,
    records: locations::Records,
    religious: bool,
    monopoly_percent: i32,
}

// City subtotals round independently and can be negative. Only a positive
// combined subtotal reaches a destination after religious reductions.
struct CityTourism {
    id: c6_core::CityId,
    secular: i32,
    religious: i32,
    enhanced: Option<(c6_rules::Era, i32)>,
}

fn bonus(r: &CompiledRules, s: &GameState, id: PlayerId, channel: Channel) -> i32 {
    modifiers::sum_i32(
        r,
        s,
        TargetKind::Player,
        channel,
        &EvalContext::for_player(id),
    )
}

pub(super) fn religious_tourism_bonus(
    r: &CompiledRules,
    s: &GameState,
    city: &crate::state::City,
) -> i32 {
    modifiers::sum_i32(
        r,
        s,
        TargetKind::City,
        Channel::ReligiousTourismPercent,
        &EvalContext::for_city(city.owner, city.id),
    )
}

fn wonder_tourism(
    r: &CompiledRules,
    s: &GameState,
    player: &Player,
    id: c6_core::CityId,
    kind: c6_core::WonderKind,
) -> i32 {
    let base = 2 + (player.era as i32 - r.wonder(kind).era as i32).max(0);
    let extra = modifiers::sum_i32(
        r,
        s,
        TargetKind::City,
        Channel::WonderTourismPercent,
        &EvalContext::for_city(player.id, id),
    );
    base * (100 + extra) / 100
}

fn output(r: &CompiledRules, s: &GameState, player: &Player, record: bool) -> Output {
    let mut total = Output {
        monopoly_percent: crate::economy::luxuries::monopolies::bonus(r, s, player).tourism_percent,
        ..Default::default()
    };
    let actor = player.id;
    let percent = (100 + bonus(r, s, actor, Channel::TourismPercent)).max(0);
    total.records.percent = record.then_some(percent);
    let mut parks = Vec::new();
    let mut wonders = Vec::new();
    // GetHolyCity resolves the founder's coordinates under the current
    // owner. GetReligiousTourism and RecordTourismFromDistricts compare
    // just the resulting local ID, even across different owners.
    let holy_city = player
        .religion
        .and_then(|id| s.religions().get(id))
        .and_then(|rel| s.cities().get(rel.holy_city))
        .and_then(|city| player.city_with_same_local_id(s.players().get(city.owner)?, city.id));
    // Accumulate empire-wide lists once, keyed by host city.
    let mut by_city = Vec::new();
    let add = |by_city: &mut Vec<i32>, city: c6_core::CityId, amount: i32| {
        if by_city.is_empty() {
            by_city.resize(s.cities().slot_count(), 0);
        }
        by_city[city.index()] += amount;
    };
    let local = |id, channel| {
        modifiers::sum_i32(
            r,
            s,
            TargetKind::City,
            channel,
            &EvalContext::for_city(actor, id),
        )
    };
    for park in s.parks() {
        // Parks are stored north-first here, XP2 identifies them by the southern tile.
        let plot = park.plots[3];
        let host = park.city;
        if s.cities().get(host).is_some_and(|c| c.owner == actor) {
            let value = super::parks::tourism(r, s, park, super::parks::appeal);
            add(&mut by_city, host, value);
            if record {
                parks.push((plot, value));
            }
        }
    }
    for &id in &player.cities {
        if let Some(value) = by_city.get_mut(id.index()).filter(|v| **v != 0) {
            *value = *value * (100 + local(id, Channel::ParkTourismPercent).max(0)) / 100;
        }
    }
    for w in &r.wonders {
        if let Some(id) = s.operating_wonder_city(w.kind)
            && s.cities().get(id).is_some_and(|c| c.owner == actor)
        {
            let value = wonder_tourism(r, s, player, id, w.kind);
            add(&mut by_city, id, value);
            if record {
                wonders.push((id, w.kind, value));
            }
        }
    }
    // RecordTourismFromWonders visits the building collection. Catalog
    // IDs have a different order, which changes who wins visitor ties.
    wonders.sort_unstable_by_key(|&(_, kind, _)| r.wonder(kind).collection_index);
    for id in player.cities_in_slot_order() {
        let Some(city) = s.cities().get(id) else {
            continue;
        };
        let holy = if holy_city == Some(id) {
            8 * (100 + religious_tourism_bonus(r, s, city)) / 100
        } else {
            0
        };
        let (mut regular, enhanced) = locations::districts(r, s, city, holy, &mut total.records);
        regular += tile_tourism(r, s, player, city, &mut total.records);
        let mut works = Vec::new();
        let (_, secular_works, relics) = super::works::split_output(r, s, city, |venue, value| {
            if record && value > 0 {
                works.push((venue, value));
            }
        });
        regular += secular_works;
        let religious = holy + relics;
        if !works.is_empty() {
            for venue in super::works::venues(r, s, city) {
                let value = works
                    .iter()
                    .filter(|(v, _)| *v == venue)
                    .map(|(_, n)| n)
                    .sum::<i32>();
                if value > 0 {
                    total.records.collection(s, city, venue, value);
                }
            }
        }
        for &(_, kind, value) in wonders.iter().filter(|(host, _, _)| *host == id) {
            total
                .records
                .collection(s, city, crate::state::works::Venue::Wonder(kind), value);
        }
        let green = modifiers::sum_i32(
            r,
            s,
            TargetKind::City,
            Channel::GreenEnergyTourismPercent,
            &EvalContext::for_city(actor, id),
        );
        if green > 0 {
            regular += green * crate::economy::power::free_power(r, s, city).max(0) / 100;
        }
        if let Some(extra) = by_city.get(id.index()) {
            regular += extra;
        }
        let secular = regular * percent / 100;
        let religious = religious * percent / 100;
        if secular != 0 || religious != 0 {
            total.religious |= religious > 0;
            total.cities.push(CityTourism {
                id,
                secular,
                religious,
                enhanced,
            });
        }
    }
    for (plot, value) in parks {
        total.records.add(plot, value);
    }
    total
}

/// GetTourismFromImprovementOnPlot reads the current plot, even when a
/// worker is valuing a different improvement. The caller controls unlocks,
/// the improvement-specific scaling and the city's additional percentage.
pub fn improvement_tourism_source(
    r: &CompiledRules,
    s: &GameState,
    plot: c6_core::PlotId,
    kind: c6_core::ImprovementKind,
) -> i32 {
    let def = r.improvement(kind);
    if def.appeal_tourism {
        return super::parks::appeal(r, s, plot);
    }
    let Some(actor) = s.board().owner(plot) else {
        return 0;
    };
    let y = crate::economy::yields::developed_yields(r, s, plot, actor);
    if def.food_tourism_tech.is_some() {
        y.food / 100
    } else if def.faith_tourism_tech.is_some() {
        y.faith / 100
    } else if def.culture_tourism_tech.is_some() || def.unconditional_culture_tourism {
        y.culture / 100
    } else {
        0
    }
}

fn improvement_value(
    r: &CompiledRules,
    s: &GameState,
    player: &Player,
    ctx: EvalContext,
    plot: c6_core::PlotId,
    kind: c6_core::ImprovementKind,
    multiplier: &mut Option<i32>,
) -> Option<i32> {
    let def = r.improvement(kind);
    if !def.appeal_tourism
        && !def.unconditional_culture_tourism
        && !def
            .food_tourism_tech
            .or(def.culture_tourism_tech)
            .or(def.faith_tourism_tech)
            .is_some_and(|tech| player.has_tech(tech))
    {
        return None;
    }
    let local = |channel| modifiers::sum_i32(r, s, TargetKind::City, channel, &ctx);
    let mut value = improvement_tourism_source(r, s, plot, kind);
    if def.seaside_resort {
        value = value * (100 + local(Channel::ResortTourismPercent)) / 100;
    }
    let factor =
        *multiplier.get_or_insert_with(|| 100 + local(Channel::ImprovementTourismPercent).max(0));
    let value = value * factor / 100;
    Some(value)
}

fn tile_tourism(
    r: &CompiledRules,
    s: &GameState,
    player: &Player,
    city: &crate::state::City,
    records: &mut locations::Records,
) -> i32 {
    let b = s.board();
    let ctx = EvalContext::for_city(player.id, city.id);
    let local = |channel| modifiers::sum_i32(r, s, TargetKind::City, channel, &ctx);
    let per_feature = local(Channel::TourismPerFeature).max(0);
    let mut amount = 0;
    let mut multiplier = None;
    let plots = || {
        b.geometry()
            .city_plots(city.plot)
            .filter(|&p| b.city_owner(p) == Some(city.id))
    };
    for plot in plots() {
        let Some(kind) = b.improvement(plot) else {
            continue;
        };
        let Some(value) = improvement_value(r, s, player, ctx, plot, kind, &mut multiplier) else {
            continue;
        };
        records.add(plot, value);
        amount += value;
    }
    if per_feature > 0 {
        for plot in plots().filter(|&p| b.has_feature(p)) {
            records.add(plot, per_feature);
            amount += per_feature;
        }
    }
    amount
}

/// Local tourism before destination-specific adjustments.
pub fn city_tourism_per_turn(r: &CompiledRules, s: &GameState, id: c6_core::CityId) -> Option<i32> {
    let player = s.players().get(s.cities().get(id)?.owner)?;
    Some(
        output(r, s, player, false)
            .cities
            .into_iter()
            .find(|city| city.id == id)
            .map_or(0, |city| city.secular + city.religious),
    )
}

pub fn player_tourism_per_turn(r: &CompiledRules, s: &GameState, actor: PlayerId) -> i32 {
    let Some(p) = s.players().get(actor) else {
        return 0;
    };
    let out = output(r, s, p, false);
    out.cities.iter().map(|c| c.secular + c.religious).sum()
}

fn alliance_tourism_q8(r: &CompiledRules, s: &GameState, actor: PlayerId) -> i64 {
    s.ally_at_level(actor, c6_rules::Alliance::Cultural, 3)
        .map_or(0, |ally| {
            i64::from(player_tourism_per_turn(r, s, ally)) * (20 * 256 / 100)
        })
}

/// Stats::CalculateTourism re-expresses the alliance share as a Q8
/// percentage of domestic output. Without local tourism it adds no share.
pub(crate) fn tourism_favor(r: &CompiledRules, s: &GameState, actor: PlayerId) -> i32 {
    let divisor = bonus(r, s, actor, Channel::TourismPerFavor);
    if divisor <= 0 {
        return 0;
    }
    let local = i64::from(player_tourism_per_turn(r, s, actor));
    if local == 0 {
        return 0;
    }
    let percent_q8 = 100 * alliance_tourism_q8(r, s, actor) / local;
    let total_q8 = local * 256 + local * percent_q8 / 100;
    (total_q8 / i64::from(divisor) >> 8) as i32
}

pub(crate) fn majority_religion(s: &GameState, p: &Player) -> Option<ReligionId> {
    s.religions().iter().find_map(|(id, _)| {
        let cities = p
            .cities
            .iter()
            .filter(|&&c| s.cities().get(c).and_then(|city| city.majority_religion()) == Some(id))
            .count();
        (cities > p.cities.len() / 2).then_some(id)
    })
}

fn gain_q8(
    r: &CompiledRules,
    s: &GameState,
    p: &Player,
    rival: &Player,
    out: &Output,
    protected: bool,
    trading: bool,
) -> i64 {
    let id = rival.id;
    let reduction = if out.religious && !protected {
        bonus(r, s, id, Channel::ReligiousTourismPenalty).max(0)
    } else {
        0
    };
    let different = out.religious
        && p.religion
            .zip(majority_religion(s, rival))
            .is_some_and(|(a, b)| a != b);
    let mut base = 0;
    for city in &out.cities {
        let mut religious = city.religious;
        if religious > 0 {
            religious = religious * (100 - reduction) / 100;
            if different {
                religious /= 2;
            }
        }
        let mut amount = city.secular + religious;
        if amount <= 0 {
            continue;
        }
        if let Some((era, bonus)) = city.enhanced
            && rival.era >= era
        {
            amount = amount * (100 + bonus) / 100;
        }
        base += amount;
    }
    if base <= 0 {
        return 0;
    }
    let mut pct = 100 + out.monopoly_percent - bonus(r, s, id, Channel::TourismReduction);
    if s.diplomacy().has_open_borders(id, p.id) {
        pct += 25;
    }
    if trading {
        pct += 25 + extra_trade_route_tourism_modifier(r, s, p.id);
    }
    if p.government != rival.government && p.government.is_some() && rival.government.is_some() {
        pct += r.government(p.government).other_government_intolerance
            + r.government(rival.government).other_government_intolerance;
    }
    Q8::from_hundredths(i64::from(base) * i64::from(pct.max(0))).0
}

fn rivals(s: &GameState, actor: PlayerId) -> impl Iterator<Item = &Player> {
    s.players().iter().filter_map(move |(id, p)| {
        (id != actor && p.alive && p.kind == PlayerKind::Major && s.diplomacy().has_met(actor, id))
            .then_some(p)
    })
}

/// The player modifier excludes the stock connection bonus. It applies
/// once per partner regardless of the number or direction of routes.
pub fn extra_trade_route_tourism_modifier(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
) -> i32 {
    bonus(r, s, actor, Channel::TradeTourismPercent)
}

/// Live source balances. Concerts immediately change the cumulative
/// amount and visitors, while ordinary rates exclude one-time credits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InternationalTourism {
    pub source: PlayerId,
    pub cumulative_q8: i64,
    pub visitors: i32,
    pub rate_q8: i64,
    pub trading: bool,
}

pub fn international_tourism(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
) -> Vec<InternationalTourism> {
    current_rates(r, s, actor, false, |row| row)
}

pub fn trade_tourism_q8(r: &CompiledRules, s: &GameState, actor: PlayerId) -> Vec<i64> {
    if s.trade_routes().is_empty() {
        return Vec::new();
    }
    current_rates(r, s, actor, true, |row| row.rate_q8)
}

fn current_rates<T>(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    trade_only: bool,
    map: impl Fn(InternationalTourism) -> T,
) -> Vec<T> {
    let Some(p) = s.players().get(actor) else {
        return Vec::new();
    };
    let out = output(r, s, p, false);
    let protected = out.religious
        && modifiers::has_flag(
            r,
            s,
            RuleFlag::ProtectReligiousTourism,
            &EvalContext::for_player(actor),
        );
    rivals(s, actor)
        .filter_map(|other| {
            let source = other.id;
            let trading = crate::economy::trade::connected(s, actor, source);
            if trade_only && !trading {
                return None;
            }
            let flow = p
                .tourism
                .from
                .get(source.index())
                .copied()
                .unwrap_or_default();
            Some(map(InternationalTourism {
                source,
                cumulative_q8: p.cumulative_tourism[source.index()] * 256
                    + i64::from(flow.fraction_q8),
                visitors: flow.visitors,
                // ComputeTourismOn uses the last sampled alliance bonus between turns.
                rate_q8: gain_q8(r, s, p, other, &out, protected, trading) + p.tourism.alliance_q8,
                trading,
            }))
        })
        .collect()
}

// XP2 uses the same thresholds on every speed. Visitors use whole tourism
// per starting major, even after another civilization has been eliminated.
fn visitors_for_tourism(s: &GameState, tourism: i64) -> i64 {
    tourism / 200 / i64::from(s.starting_majors().max(1))
}

fn demand(s: &GameState, destination: &Player, source: PlayerId) -> i64 {
    let tourism = destination
        .cumulative_tourism
        .get(source.index())
        .copied()
        .unwrap_or_default();
    visitors_for_tourism(s, tourism)
}

fn citizens(p: &Player) -> i64 {
    // The threshold is an exact multiple of one hundredth. The carry
    // reaches this count only when it advances the displayed balance.
    p.lifetime_culture / 10_000
}

/// ComputeTouristsFrom prorates oversubscribed demand, flooring each share.
fn allocated(s: &GameState, source: &Player, actor: PlayerId, desired: i64) -> i32 {
    let supply = citizens(source);
    if desired == 0 {
        return 0;
    }
    // A concert can reach an unmet major. GetTheoreticalTouristsFrom
    // counts only destinations known to the source, even on this credit.
    let total = rivals(s, source.id)
        .map(|p| {
            if p.id == actor {
                desired
            } else {
                demand(s, p, source.id)
            }
        })
        .sum::<i64>();
    if supply < total {
        (desired * supply / total) as i32
    } else {
        desired as i32
    }
}

/// When civic progress increases, the source recomputes its staycationers
/// from current demand, independently of the destinations' last turns.
pub(super) fn refresh_departures(world: &mut WorldMut<'_>, actor: PlayerId) {
    let s = world.state();
    let Some(p) = s.players().get(actor) else {
        return;
    };
    if p.kind != PlayerKind::Major || citizens(p) == 0 {
        return;
    }
    let supply = citizens(p);
    let desired = || rivals(s, actor).map(|dest| demand(s, dest, actor));
    let total: i64 = desired().sum();
    let left = if total > supply {
        desired().map(|n| n * supply / total).sum()
    } else {
        total
    };
    if i64::from(p.tourism.departed) != left
        && let Some(mut p) = world.player_mut(actor)
    {
        p.tourism_mut().departed = left as i32;
    }
}

/// Sample even for a major with no tourism output. Rivals see this
/// baseline until this player's next activation.
pub(crate) fn sample_domestic(world: &mut WorldMut<'_>, actor: PlayerId) {
    let s = world.state();
    let Some(p) = s
        .players()
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let domestic = domestic_tourists(s, actor) as i32;
    if p.tourism.last_domestic != domestic {
        world.player_mut(actor).unwrap().tourism_mut().last_domestic = domestic;
    }
}

/// Owner's international ledger against a living major already contacted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TourismProjection {
    pub source: PlayerId,
    /// This activation's international Tourism, in 1/256 units.
    pub gain_q8: i64,
    /// Total visitors from this source after allocation.
    pub visitors: i32,
    pub dominant: bool,
}

#[derive(Default)]
pub(crate) struct Forecast {
    pub locations: Vec<(c6_core::PlotId, i32)>,
    pub international: Vec<TourismProjection>,
}

/// Only the new dominance flags affect subsequent owner yields. Preserve
/// historical locations, visitor counts and every foreign player's clocks.
pub(crate) fn forecast(r: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) -> Forecast {
    let mut prediction = Forecast::default();
    apply_tourism(r, world, actor, Some(&mut prediction));
    prediction
}

pub fn settle_tourism(r: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    apply_tourism(r, world, actor, None)
}

/// GetTurnsUntilVictory uses the slowest living opponent. An unknown
/// estimate for even one rival prevents a victory warning.
pub fn turns_until_culture_victory(s: &GameState, actor: PlayerId) -> Option<u32> {
    let flows = &s.players().get(actor)?.tourism.from;
    let mut turns = None;
    for (id, p) in s.players().iter() {
        if p.alive && p.kind == PlayerKind::Major && !s.same_team(actor, id) {
            if !s.diplomacy().has_met(actor, id) {
                return None;
            }
            turns = turns.max(Some(flows.get(id.index())?.turns_until_dominant?));
        }
    }
    turns
}

/// CheckForDominance runs after distribution. Only a transition sends
/// the pair of dominance notices. Victory warnings follow all such pairs.
pub(crate) fn settle_with_notices(
    r: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    events: &mut Vec<crate::GameEvent>,
) {
    use crate::GameEvent;
    let Some(player) = world
        .state()
        .players()
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
    else {
        return;
    };
    let before = player.tourism.dominant_over;
    settle_tourism(r, world, actor);
    let s = world.state();
    let progress = &s.players().get(actor).unwrap().tourism;
    for i in progress
        .dominant_over
        .iter_ones()
        .filter(|&i| !before.contains(i))
    {
        let rival = PlayerId::new(i as u32);
        for recipient in [actor, rival] {
            events.push(GameEvent::CulturalDominanceNotice {
                recipient,
                dominant: actor,
                rival,
            });
        }
    }
    if progress.from.is_empty() || !s.victory_options().culture || s.winning_team().is_some() {
        return;
    }
    if let Some(turns @ 0..=10) = turns_until_culture_victory(s, actor) {
        // Teammates do not constrain the estimate, but receive the warning.
        for recipient in std::iter::once(actor).chain(rivals(s, actor).map(|p| p.id)) {
            events.push(GameEvent::CultureVictorySoon {
                recipient,
                contender: actor,
                turns,
            });
        }
    }
}

fn apply_tourism(
    r: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    forecast: Option<&mut Forecast>,
) {
    let s = world.state();
    let Some(p) = s
        .players()
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
    else {
        return;
    };
    let out = output(r, s, p, true);
    apply_output(r, world, actor, out, forecast);
}

fn apply_output(
    r: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    out: Output,
    mut forecast: Option<&mut Forecast>,
) {
    let s = world.state();
    let p = s.players().get(actor).unwrap();
    // The cultural alliance adds its share after all destination modifiers.
    // GetTourismFromAlliances uses city output, excluding reciprocal sharing.
    let shared_q8 = alliance_tourism_q8(r, s, actor);
    if forecast.is_none()
        && out.cities.is_empty()
        && out.records.entries.is_empty()
        && p.tourism.locations.is_empty()
        && p.tourism.alliance_q8 == 0
        && shared_q8 == 0
        && p.tourism.last_visitors == 0
        && p.tourism.from.is_empty()
        && p.tourism.dominant_over.is_empty()
        && p.cumulative_tourism.iter().all(|&n| n == 0)
    {
        return;
    }
    let protected = out.religious
        && modifiers::has_flag(
            r,
            s,
            RuleFlag::ProtectReligiousTourism,
            &EvalContext::for_player(actor),
        );
    let mut targets = BitMask64::EMPTY;
    for other in rivals(s, actor) {
        targets.insert(other.id.index());
    }
    if forecast.is_none()
        && (!out.records.entries.is_empty()
            || (!targets.is_empty() && p.tourism.alliance_q8 != shared_q8))
    {
        let mut p = world.player_mut(actor).unwrap();
        let progress = p.tourism_mut();
        out.records.apply(&mut progress.locations);
        if !targets.is_empty() {
            progress.alliance_q8 = shared_q8;
        }
    }
    let mut departures = [0; 64];
    for i in targets.iter_ones() {
        let s = world.state();
        let id = PlayerId::new(i as u32);
        let (Some(p), Some(other)) = (s.players().get(actor), s.players().get(id)) else {
            continue;
        };
        let trading = crate::economy::trade::connected(s, actor, id);
        let gain = gain_q8(r, s, p, other, &out, protected, trading) + shared_q8;
        if let Some(prediction) = forecast.as_deref_mut() {
            let (_, flow, delta) = projected_flow(s, p, other, gain);
            departures[i] = delta;
            prediction.international.push(TourismProjection {
                source: id,
                gain_q8: gain,
                visitors: flow.visitors,
                dominant: false,
            });
        } else {
            credit(world, actor, id, gain);
        }
    }
    let s = world.state();
    let visitors = forecast.as_ref().map_or_else(
        || visiting_tourists(s, actor),
        |prediction| {
            prediction
                .international
                .iter()
                .map(|row| i64::from(row.visitors))
                .sum()
        },
    );
    let previous = &s.players().get(actor).unwrap().tourism;
    let last = i64::from(previous.last_visitors);
    let mut mask = previous.dominant_over;
    let mut timers = [None; 64];
    let mut changed = BitMask64::EMPTY;
    for (id, other) in s.players().iter() {
        if !other.alive || other.kind != PlayerKind::Major {
            continue;
        }
        let i = id.index();
        let old = previous.from.get(i).and_then(|f| f.turns_until_dominant);
        let domestic = domestic_tourists(s, id) - i64::from(departures[i]);
        let known = !s.same_team(actor, id) && s.diplomacy().has_met(actor, id);
        if known && visitors > domestic {
            mask.insert(i);
            timers[i] = Some(0);
        } else if known && visitors == domestic {
            // XP2 leaves both the flag and the estimate untouched on a tie.
            continue;
        } else {
            mask.remove(i);
            let rate = visitors - last + i64::from(other.tourism.last_domestic) - domestic;
            if known && last > 0 && rate > 0 {
                timers[i] = Some(((domestic + 1 - visitors) / rate + 1) as u32);
            }
        }
        if timers[i] != old {
            changed.insert(i);
        }
    }
    if let Some(prediction) = forecast {
        prediction.locations = out.records.entries;
        for row in &mut prediction.international {
            row.dominant = mask.contains(row.source.index());
        }
        if previous.dominant_over != mask {
            world.player_mut(actor).unwrap().tourism_mut().dominant_over = mask;
        }
        return;
    }
    if !changed.is_empty()
        || last != visitors
        || previous.dominant_over != mask
        || !previous.locations.is_empty()
    {
        // DistributeTourists includes all living majors. GetTouristsTo
        // separately filters by contact for dominance and victory.
        let at_locations = visitor_count(s, actor, false) as i32;
        let mut p = world.player_mut(actor).unwrap();
        let n = p.cumulative_tourism.len();
        let progress = p.tourism_mut();
        locations::distribute(&mut progress.locations, at_locations);
        progress.dominant_over = mask;
        progress.last_visitors = visitors as i32;
        if !changed.is_empty() {
            progress.from.resize(n, Default::default());
            for i in changed.iter_ones() {
                progress.from[i].turns_until_dominant = timers[i];
            }
        }
    }
}

fn projected_flow(
    s: &GameState,
    p: &Player,
    other: &Player,
    gain: i64,
) -> (i64, crate::state::entities::TourismFlow, i32) {
    let i = other.id.index();
    let prev = p.tourism.from.get(i).copied().unwrap_or_default();
    let raw = gain + i64::from(prev.fraction_q8);
    let whole = p.cumulative_tourism[i] + raw.div_euclid(256);
    if gain == 0 && whole == 0 && prev.visitors == 0 {
        return (whole, prev, 0);
    }
    let desired = visitors_for_tourism(s, whole);
    let visitors = allocated(s, other, p.id, desired);
    (
        whole,
        crate::state::entities::TourismFlow {
            fraction_q8: raw as u8,
            visitors,
            ..prev
        },
        visitors - prev.visitors,
    )
}

pub(super) fn credit(world: &mut WorldMut<'_>, actor: PlayerId, id: PlayerId, gain: i64) {
    let s = world.state();
    let i = id.index();
    let (Some(p), Some(other)) = (s.players().get(actor), s.players().get(id)) else {
        return;
    };
    let (whole, flow, delta) = projected_flow(s, p, other, gain);
    if (gain != 0 || delta != 0)
        && let Some(mut p) = world.player_mut(actor)
    {
        p.cumulative_tourism_mut()[i] = whole;
        let n = p.cumulative_tourism.len();
        p.tourism_mut().from.resize(n, Default::default());
        p.tourism_mut().from[i] = flow;
    }
    if delta != 0
        && let Some(mut source) = world.player_mut(id)
    {
        source.tourism_mut().departed += delta;
    }
}

pub fn domestic_tourists(state: &GameState, player: PlayerId) -> i64 {
    state
        .players()
        .get(player)
        .map_or(0, |p| citizens(p) - i64::from(p.tourism.departed))
}

pub fn visiting_tourists(state: &GameState, player: PlayerId) -> i64 {
    visitor_count(state, player, true)
}

fn visitor_count(state: &GameState, player: PlayerId, known_only: bool) -> i64 {
    let Some(p) = state.players().get(player) else {
        return 0;
    };
    if p.tourism.from.is_empty() {
        return 0;
    }
    state
        .players()
        .iter()
        .filter(|(id, other)| {
            *id != player
                && other.alive
                && other.kind == PlayerKind::Major
                && (!known_only || state.diplomacy().has_met(player, *id))
        })
        .filter_map(|(id, _)| p.tourism.from.get(id.index()))
        .map(|t| i64::from(t.visitors))
        .sum()
}

/// Culture Victory: a living major player's Visiting Tourists strictly exceed every
/// opposing living major player's Domestic Tourists (requires at least 1 visiting tourist).
pub fn evaluate_culture_victory(state: &GameState) -> Option<Victory> {
    if !state.victory_options().culture {
        return None;
    }
    let majors = || {
        state
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    };
    majors()
        .filter(|(pid, _)| state.has_multiteam_requirements(*pid))
        .filter_map(|(pid, _)| {
            let visiting = visiting_tourists(state, pid);
            if visiting <= 0 {
                return None;
            }
            let max_rival_domestic = majors()
                .filter(|(other, _)| !state.same_team(*other, pid))
                .map(|(other, _)| domestic_tourists(state, other))
                .max()?;
            (visiting > max_rival_domestic).then_some(Victory {
                winner: state.team_representative(pid)?,
                kind: VictoryKind::Culture,
                turn: state.turn(),
            })
        })
        .min_by_key(|v| state.victory_priority(v.winner))
}

#[cfg(test)]
pub(crate) mod gotm_218;
