//! Tourism is applied during DoCulture. Each destination keeps its own
//! visitor count, which can change even when this turn's output is zero.
use crate::modifiers::{self, EvalContext};
use c6_core::{BitMask64, PlayerId, ReligionId};
use c6_rules::{Channel, CompiledRules, RuleFlag, TargetKind};
use c6_state::{GameState, Player, PlayerKind, Victory, VictoryKind, WorldMut};

#[derive(Default)]
struct Output {
    cities: Vec<CityTourism>,
    religious: bool,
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
    city: &c6_state::City,
) -> i32 {
    modifiers::sum_i32(
        r,
        s,
        TargetKind::City,
        Channel::ReligiousTourismPercent,
        &EvalContext::for_city(city.owner, city.id),
    )
}

fn output(r: &CompiledRules, s: &GameState, player: &Player) -> Output {
    let mut total = Output::default();
    let actor = player.id;
    let percent = (100 + bonus(r, s, actor, Channel::TourismPercent)).max(0);
    let holy_city = player
        .religion
        .and_then(|id| s.religions().get(id))
        .map(|rel| rel.holy_city);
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
        if s.cities().get(park.city).is_some_and(|c| c.owner == actor) {
            let mut value = park
                .plots
                .iter()
                .map(|&p| super::parks::appeal(r, s, p))
                .sum::<i32>();
            if value > 0 {
                value *= (100 + bonus(r, s, park.founder, Channel::ParkTourismPercent)) / 100;
            }
            add(&mut by_city, park.city, value);
        }
    }
    for &id in &player.cities {
        if let Some(value) = by_city.get_mut(id.index()).filter(|v| **v != 0) {
            *value = *value * (100 + local(id, Channel::ParkTourismPercent).max(0)) / 100;
        }
    }
    for w in &r.wonders {
        if let Some(id) = s.wonder_city(w.kind)
            && s.cities().get(id).is_some_and(|c| c.owner == actor)
        {
            let base = 2 + (player.era as i32 - w.era as i32).max(0);
            let extra = modifiers::sum_i32(
                r,
                s,
                TargetKind::City,
                Channel::WonderTourismPercent,
                &EvalContext::for_city(actor, id),
            );
            add(&mut by_city, id, base * (100 + extra) / 100);
        }
    }
    for &id in &player.cities {
        let Some(city) = s.cities().get(id) else {
            continue;
        };
        let (_, mut regular, mut religious) = super::works::split_output(r, s, city);
        regular += tile_tourism(r, s, player, city);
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
        if holy_city == Some(id) {
            religious += 8 * (100 + religious_tourism_bonus(r, s, city)) / 100;
        }
        if let Some(extra) = by_city.get(id.index()) {
            regular += extra;
        }
        regular += modifiers::sum_i32(
            r,
            s,
            TargetKind::City,
            Channel::TourismFlat,
            &EvalContext::for_city(actor, id),
        );
        let mut enhanced = None;
        for i in city.buildings.iter_ones() {
            if !city.pillaged_buildings.contains(i) {
                regular += r.buildings[i].tourism;
                enhanced = enhanced.or(r.buildings[i].enhanced_tourism);
            }
        }
        let rewards = player.competition_rewards;
        if rewards.campus_tourism + rewards.stadium_tourism > 0 {
            for d in city
                .districts
                .iter()
                .filter_map(|&id| s.districts().get(id))
                .filter(|d| d.completed && !d.pillaged)
            {
                regular += r.district(d.kind).games_tourism(
                    rewards.campus_tourism,
                    rewards.stadium_tourism,
                    |group| {
                        city.buildings.iter_ones().any(|i| {
                            !city.pillaged_buildings.contains(i)
                                && r.buildings[i]
                                    .regional
                                    .as_ref()
                                    .is_some_and(|b| b.group == group)
                        })
                    },
                );
            }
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
    total
}

fn tile_tourism(r: &CompiledRules, s: &GameState, player: &Player, city: &c6_state::City) -> i32 {
    let b = s.board();
    let ctx = EvalContext::for_city(player.id, city.id);
    let local = |channel| modifiers::sum_i32(r, s, TargetKind::City, channel, &ctx);
    let per_feature = local(Channel::TourismPerFeature).max(0);
    let mut amount = 0;
    let mut multiplier = None;
    for &plot in &city.territory {
        let kind = b.improvement(plot);
        if (kind.is_none() && per_feature == 0) || b.geometry().distance(city.plot, plot) > 3 {
            continue;
        }
        // Flight counts all features. Passability is only a yield requirement.
        if per_feature > 0 && b.has_feature(plot) {
            amount += per_feature;
        }
        let Some(kind) = kind else { continue };
        let def = r.improvement(kind);
        let value = if def.appeal_tourism {
            // The resort reads signed Appeal, including the pillage penalty.
            let extra = if def.seaside_resort {
                local(Channel::ResortTourismPercent)
            } else {
                0
            };
            super::parks::appeal(r, s, plot) * (100 + extra) / 100
        } else {
            let food = def.food_tourism_tech.is_some_and(|t| player.has_tech(t));
            let culture = def.unconditional_culture_tourism
                || def.culture_tourism_tech.is_some_and(|t| player.has_tech(t));
            let faith = def.faith_tourism_tech.is_some_and(|t| player.has_tech(t));
            if !(food || culture || faith) {
                continue;
            }
            let y = crate::economy::yields::developed_yields(r, s, plot, player.id);
            (if food {
                y.food
            } else if faith {
                y.faith
            } else {
                y.culture
            }) / 100
        };
        let factor = *multiplier
            .get_or_insert_with(|| 100 + local(Channel::ImprovementTourismPercent).max(0));
        amount += value * factor / 100;
    }
    amount
}

/// Local tourism before destination-specific adjustments.
pub fn city_tourism_per_turn(r: &CompiledRules, s: &GameState, id: c6_core::CityId) -> Option<i32> {
    let player = s.players().get(s.cities().get(id)?.owner)?;
    Some(
        output(r, s, player)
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
    let out = output(r, s, p);
    out.cities.iter().map(|c| c.secular + c.religious).sum()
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
    let mut pct = 100 - bonus(r, s, id, Channel::TourismReduction);
    if s.diplomacy().has_open_borders(id, p.id) {
        pct += 25;
    }
    if crate::economy::trade::connected(s, p.id, id) {
        pct += 25 + bonus(r, s, p.id, Channel::TradeTourismPercent);
    }
    if p.government != rival.government && p.government.is_some() && rival.government.is_some() {
        pct += r.government(p.government).other_government_intolerance
            + r.government(rival.government).other_government_intolerance;
    }
    i64::from(base) * i64::from(pct.max(0)) * 256 / 100
}

fn rivals(s: &GameState, actor: PlayerId) -> impl Iterator<Item = &Player> {
    s.players().iter().filter_map(move |(id, p)| {
        (id != actor && p.alive && p.kind == PlayerKind::Major && s.diplomacy().has_met(actor, id))
            .then_some(p)
    })
}

/// ComputeTourismOn for each connected major, prior to alliance sharing.
pub fn trade_tourism_q8(r: &CompiledRules, s: &GameState, actor: PlayerId) -> Vec<i64> {
    let Some(p) = s.players().get(actor) else {
        return Vec::new();
    };
    if s.trade_routes().is_empty() {
        return Vec::new();
    }
    let out = output(r, s, p);
    let protected = out.religious
        && modifiers::has_flag(
            r,
            s,
            RuleFlag::ProtectReligiousTourism,
            &EvalContext::for_player(actor),
        );
    rivals(s, actor)
        .filter(|other| crate::economy::trade::connected(s, actor, other.id))
        .map(|other| gain_q8(r, s, p, other, &out, protected))
        .collect()
}

// XP2 uses the same thresholds on every speed. Domestic citizens use
// lifetime culture in hundredths. Visitors use whole tourism per starting
// major, even after one of the other civilizations has been eliminated.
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
    p.lifetime_culture / 10_000
}

/// ComputeTouristsFrom prorates oversubscribed demand, flooring each share.
fn allocated(s: &GameState, source: &Player, actor: PlayerId, desired: i64) -> i32 {
    let supply = citizens(source);
    if desired == 0 || supply == 0 {
        return 0;
    }
    // Include the new demand in the denominator before committing the flow.
    let total = desired
        + rivals(s, source.id)
            .filter(|p| p.id != actor)
            .map(|p| demand(s, p, source.id))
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

pub fn settle_tourism(r: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let s = world.state();
    let Some(p) = s
        .players()
        .get(actor)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
    else {
        return;
    };
    let out = output(r, s, p);
    // The cultural alliance adds its share after all destination modifiers.
    // GetTourismFromAlliances uses city output, excluding reciprocal sharing.
    let shared_q8 = s
        .ally_at_level(actor, c6_rules::Alliance::Cultural, 3)
        .map_or(0, |ally| {
            i64::from(player_tourism_per_turn(r, s, ally)) * (20 * 256 / 100)
        });
    if out.cities.is_empty()
        && shared_q8 == 0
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
    for i in targets.iter_ones() {
        let s = world.state();
        let id = PlayerId::new(i as u32);
        let (Some(p), Some(other)) = (s.players().get(actor), s.players().get(id)) else {
            continue;
        };
        let gain = gain_q8(r, s, p, other, &out, protected) + shared_q8;
        credit(world, actor, id, gain);
    }
    let s = world.state();
    let visitors = visiting_tourists(s, actor);
    let previous = s
        .players()
        .get(actor)
        .map_or(BitMask64::EMPTY, |p| p.tourism.dominant_over);
    let mut mask = BitMask64::EMPTY;
    for other in rivals(s, actor) {
        if s.same_team(actor, other.id) {
            continue;
        }
        let domestic = domestic_tourists(s, other.id);
        let i = other.id.index();
        if visitors > domestic || visitors == domestic && previous.contains(i) {
            mask.insert(i);
        }
    }
    if previous != mask
        && let Some(mut p) = world.player_mut(actor)
    {
        p.tourism_mut().dominant_over = mask;
    }
}

pub(super) fn credit(world: &mut WorldMut<'_>, actor: PlayerId, id: PlayerId, gain: i64) {
    let s = world.state();
    let i = id.index();
    let (Some(p), Some(other)) = (s.players().get(actor), s.players().get(id)) else {
        return;
    };
    let prev = p.tourism.from.get(i).copied().unwrap_or_default();
    let raw = gain + i64::from(prev.fraction_q8);
    let whole = p.cumulative_tourism[i] + raw / 256;
    if gain == 0 && whole == 0 && prev.visitors == 0 {
        return;
    }
    let desired = visitors_for_tourism(s, whole);
    let visitors = allocated(s, other, actor, desired);
    if (gain != 0 || visitors != prev.visitors)
        && let Some(mut p) = world.player_mut(actor)
    {
        p.cumulative_tourism_mut()[i] = whole;
        let n = p.cumulative_tourism.len();
        p.tourism_mut().from.resize(n, Default::default());
        p.tourism_mut().from[i] = c6_state::entities::TourismFlow {
            fraction_q8: raw as u8,
            visitors,
        };
    }
    if visitors != prev.visitors
        && let Some(mut source) = world.player_mut(id)
    {
        source.tourism_mut().departed += visitors - prev.visitors;
    }
}

pub fn domestic_tourists(state: &GameState, player: PlayerId) -> i64 {
    state
        .players()
        .get(player)
        .map_or(0, |p| citizens(p) - i64::from(p.tourism.departed))
}

pub fn visiting_tourists(state: &GameState, player: PlayerId) -> i64 {
    let Some(p) = state.players().get(player) else {
        return 0;
    };
    if p.tourism.from.is_empty() {
        return 0;
    }
    rivals(state, player)
        .filter_map(|r| p.tourism.from.get(r.id.index()))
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
