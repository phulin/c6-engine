//! Tourism is applied during DoCulture. Each destination keeps its own
//! visitor count, which can change even when this turn's output is zero.
use crate::modifiers::{self, EvalContext};
use c6_core::{BitMask64, PlayerId, ReligionId};
use c6_rules::{Channel, CompiledRules, RuleFlag, TargetKind};
use c6_state::{GameState, Player, PlayerKind, Victory, VictoryKind, WorldMut};

#[derive(Default)]
struct Output {
    secular: i32,
    // Religious reductions round down separately in each city.
    religious: Vec<i32>,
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
    // Visit empire-wide lists once. Only keep a per-city subtotal when a
    // percentage modifier makes the individual city rounding observable.
    let mut by_city = Vec::new();
    let mut add = |city: c6_core::CityId, amount: i32| {
        if percent == 100 {
            total.secular += amount;
        } else {
            if by_city.is_empty() {
                by_city.resize(s.cities().slot_count(), 0);
            }
            by_city[city.index()] += amount;
        }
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
            add(
                park.city,
                park.plots
                    .iter()
                    .map(|&p| super::parks::appeal(r, s, p).max(0))
                    .sum::<i32>()
                    * (100 + bonus(r, s, actor, Channel::ParkTourismPercent))
                    / 100
                    * (100 + local(park.city, Channel::ParkTourismPercent))
                    / 100,
            );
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
            add(id, base * (100 + extra) / 100);
        }
    }
    for &id in &player.cities {
        let Some(city) = s.cities().get(id) else {
            continue;
        };
        let (_, mut regular, mut religious) = super::works::split_output(r, s, city);
        let mut improvement_tourism = 0;
        for &plot in &city.territory {
            if let Some(kind) = s.board().improvement(plot)
                && !s.board().is_improvement_pillaged(plot)
                && s.board().geometry().distance(city.plot, plot) <= 3
            {
                let def = r.improvement(kind);
                if def.seaside_resort {
                    improvement_tourism += super::parks::appeal(r, s, plot).max(0)
                        * (100 + local(id, Channel::ResortTourismPercent))
                        / 100;
                }
                let food = def.food_tourism_tech.is_some_and(|t| player.has_tech(t));
                let culture = def.culture_tourism_tech.is_some_and(|t| player.has_tech(t));
                if food || culture {
                    let y = crate::economy::yields::improvement_yields(s, plot, Some(actor), def);
                    improvement_tourism += if food { y.food } else { y.culture } / 100;
                }
            }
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
        if improvement_tourism != 0 {
            regular +=
                improvement_tourism * (100 + local(id, Channel::ImprovementTourismPercent)) / 100;
        }
        if holy_city == Some(id) {
            religious += 8 * (100 + religious_tourism_bonus(r, s, city)) / 100;
        }
        if religious > 0 {
            total.religious.push(religious * percent / 100);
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
        for i in city.buildings.iter_ones() {
            if !city.pillaged_buildings.contains(i) {
                regular += r.buildings[i].tourism;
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
        total.secular += regular * percent / 100;
    }
    total
}

pub fn player_tourism_per_turn(r: &CompiledRules, s: &GameState, actor: PlayerId) -> i32 {
    let Some(p) = s.players().get(actor) else {
        return 0;
    };
    let out = output(r, s, p);
    out.secular + out.religious.iter().sum::<i32>()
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
    let mut base = out.secular;
    let id = rival.id;
    if !out.religious.is_empty() {
        let reduction = if protected {
            0
        } else {
            bonus(r, s, id, Channel::ReligiousTourismPenalty).max(0)
        };
        let different = p
            .religion
            .zip(majority_religion(s, rival))
            .is_some_and(|(a, b)| a != b);
        for &city in &out.religious {
            let reduced = city * (100 - reduction) / 100;
            base += if different { reduced / 2 } else { reduced };
        }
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

fn demand(s: &GameState, destination: &Player, source: PlayerId) -> i64 {
    let tourism = destination
        .cumulative_tourism
        .get(source.index())
        .copied()
        .unwrap_or_default();
    tourism / 200 / i64::from(s.starting_majors().max(1))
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
        .diplomacy()
        .ally_at_level(actor, c6_rules::Alliance::Cultural, 3)
        .map_or(0, |ally| {
            i64::from(player_tourism_per_turn(r, s, ally)) * (20 * 256 / 100)
        });
    if out.secular == 0
        && shared_q8 == 0
        && out.religious.is_empty()
        && p.tourism.from.is_empty()
        && p.tourism.dominant_over.is_empty()
        && p.cumulative_tourism.iter().all(|&n| n == 0)
    {
        return;
    }
    let protected = !out.religious.is_empty()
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
    let desired = whole / 200 / i64::from(s.starting_majors().max(1));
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
    let majors = || {
        state
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
    };
    for (pid, _) in majors() {
        let visiting = visiting_tourists(state, pid);
        if visiting <= 0 {
            continue;
        }
        let max_rival_domestic = majors()
            .filter(|(other, _)| !state.same_team(*other, pid))
            .map(|(other, _)| domestic_tourists(state, other))
            .max()?;
        if visiting > max_rival_domestic {
            return Some(Victory {
                winner: state.team_representative(pid)?,
                kind: VictoryKind::Culture,
                turn: state.turn(),
            });
        }
    }
    None
}
