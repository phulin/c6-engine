//! Gathering Storm Loyalty pressure (9-tile population radius, amenities,
//! Monument, garrison, Governors) and Governor assignments.

use crate::{
    economy,
    modifiers::{EvalContext, YieldBatch, has_flag, sum_i32},
    runtime::SimRuntime,
};
use c6_core::{CityId, PlayerId};
use c6_rules::{Alliance, Channel, CompiledRules, GovernorKind, RuleFlag, TargetKind};
use c6_state::{City, GameState, PlayerKind, WorldMut};

pub const LOYALTY_RADIUS: u32 = 9;

pub fn can_assign_governor(
    state: &GameState,
    actor: PlayerId,
    governor: GovernorKind,
    city: CityId,
) -> Result<(), &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    let c = state.cities().get(city).ok_or("unknown city")?;
    if !p.discovered.contains(c.plot.index()) {
        return Err("city not revealed");
    }
    if c.owner != actor
        && !(governor == GovernorKind::Amani
            && super::check_influence(state, actor, c.owner).is_ok()
            && !state.is_at_war(actor, c.owner))
    {
        return Err("governor cannot serve in this city");
    }
    if p.governors.neutralized[governor as usize] != 0 {
        return Err("governor neutralized");
    }
    let already_hired = p.has_governor(governor);
    if !already_hired && p.governor_titles == 0 {
        return Err("no governor titles available");
    }
    if p.governor_assignments[governor as usize] == city {
        return Err("governor already assigned to this city");
    }
    Ok(())
}

pub fn apply_assign_governor(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    governor: GovernorKind,
    city: CityId,
) {
    assign_governor(c6_rules::stock_rules().0, world, actor, governor, city);
}

pub(crate) fn assign_governor(
    r: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    governor: GovernorKind,
    city: CityId,
) {
    use super::influence::Influence;
    let previous = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .governor_assignments[governor as usize];
    // Unassign the visitor before applying any retained time on site.
    // Imports from the former host end before a new posting takes effect.
    if governor == GovernorKind::Amani
        && let Some(before) = Influence::ambassador(world.state(), actor)
    {
        world.unassign_governor(actor, previous);
        before.resolve(r, world, actor);
    }
    let posting = Influence::posting(world.state(), city, actor);
    economy::power::posting_change(r, world, actor, |w| {
        w.assign_governor(actor, governor, city)
    });
    if let Some(before) = posting {
        before.arrive(r, world, actor);
    }
    if previous.is_some() && previous != city {
        refresh_trend(r, world, previous);
    }
    refresh_trend(r, world, city);
}

/// True if `city_id` has any assigned Governor.
#[inline]
pub fn city_has_governor(state: &GameState, city_id: CityId) -> bool {
    let Some(c) = state.cities().get(city_id) else {
        return false;
    };
    state
        .players()
        .get(c.owner)
        .is_some_and(|p| p.governor_assignments.contains(&city_id))
}

const ONE: i32 = 256;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rebellion {
    Free,
    Join(PlayerId),
}

#[derive(Default)]
struct Pressure {
    domestic: i64,
    foreign: i64,
    direct: i32,
    friendly: i32,
}

impl Pressure {
    // XP2 quantizes both the ratio and the linear interpolation to Q8.
    fn delta(&self) -> i32 {
        let (a, b) = (self.domestic, self.foreign);
        let sign = (a - b).signum() as i32;
        let smaller = a.min(b);
        let ratio = if smaller == 0 {
            3 * ONE
        } else {
            (a.max(b) * 256 / smaller).min(3 * 256) as i32
        };
        sign * ((ratio - ONE) / 2) * 20 + self.direct
    }
}

// Free Cities append new claimants in source order. City sources use
// IterateNeighbors, then governors and Great Works each use player order.
enum Origin {
    Citizen(c6_core::PlotId),
    Governor,
    Work,
}

fn pressure(rules: &CompiledRules, state: &GameState, city: &City) -> Pressure {
    pressure_for_owner(rules, state, city, city.owner, |_, _, _| {})
}

/// The captured source still supplies its original age, population and
/// capital modifiers, but counts on the captor's side of the ratio.
pub fn captured_identity_pressure_q8(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    captor: PlayerId,
) -> i32 {
    pressure_for_owner(rules, state, city, captor, |_, _, _| {}).delta()
}

fn pressure_for_owner(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    owner: PlayerId,
    mut credit: impl FnMut(PlayerId, i64, Origin),
) -> Pressure {
    let liberator = city.identity.liberator.filter(|_| owner == city.owner);
    let mut result = Pressure::default();
    // Governor pressure is independent of population, first contact and the
    // host city's owner. Credit foreign sources for Free City accessions too.
    for (id, p) in state.players().iter() {
        if !p.alive
            || p.governors.sites.is_empty()
            || liberator == Some(id)
            || city.identity.rejected.contains(id.index())
            || (id != owner
                && (state.same_team(owner, id)
                    || state.diplomacy().get(owner, id).alliance_kind == Some(Alliance::Cultural)))
        {
            continue;
        }
        for &(governor, site, turns) in &p.governors.sites {
            if turns < governor.turns_to_establish()
                || p.governor_assignments[governor as usize] != site
                || p.governors.earned[governor as usize] & !1 == 0
            {
                continue;
            }
            let Some(source) = state.cities().get(site) else {
                continue;
            };
            if state.board().geometry().distance(city.plot, source.plot) > LOYALTY_RADIUS + 1 {
                continue;
            }
            let mut ctx = EvalContext::for_city(id, site);
            ctx.plot = Some(city.plot);
            let raw = ONE
                * sum_i32(
                    rules,
                    state,
                    TargetKind::Plot,
                    Channel::LoyaltyPerTurn,
                    &ctx,
                );
            if id == owner {
                result.direct += raw;
                result.friendly += raw;
            } else {
                result.direct -= raw;
                credit(id, i64::from(raw), Origin::Governor);
            }
        }
    }

    let geom = state.board().geometry();
    for (id, source) in state.cities().iter() {
        let dist = geom.distance(city.plot, source.plot);
        if dist > LOYALTY_RADIUS + 1 {
            continue;
        }
        let other = source.owner;
        let Some(p) = state.players().get(other) else {
            continue;
        };
        let captured = id == city.id && other != owner;
        let foreign = other != owner && !captured;
        if foreign
            && (p.kind != PlayerKind::Major
                || !p.alive
                || state.same_team(owner, other)
                || !state.diplomacy().has_met(other, owner)
                || liberator == Some(other)
                || state.diplomacy().get(owner, other).alliance_kind == Some(Alliance::Cultural))
        {
            continue;
        }
        let mut ctx = EvalContext::for_player(other);
        let rejected = city
            .identity
            .rejected
            .contains(if captured { owner } else { other }.index());
        // Great Works contribute directly and include the outer ring where
        // the citizen distance multiplier has already reached zero.
        if foreign && !source.works.is_empty() && !source.identity.rejected.contains(other.index())
        {
            let works = source.works.len() as i32
                * ONE
                * sum_i32(
                    rules,
                    state,
                    TargetKind::Player,
                    Channel::ForeignWorkPressure,
                    &ctx,
                );
            result.direct -= works;
            if !rejected {
                credit(other, i64::from(works), Origin::Work);
            }
        }
        if dist > LOYALTY_RADIUS || rejected {
            continue;
        }
        // GetIdentityPerTurnPerCitizen replaces the capital's extra
        // pressure with this city's only when the owner has a capital.
        // A surviving empire can lose its palace to direct destruction.
        let age = if p.capital.is_none() {
            0
        } else {
            sum_i32(
                rules,
                state,
                TargetKind::Player,
                Channel::CitizenPressurePercent,
                &ctx,
            )
        };
        let project = match source.active_order().map(|order| order.item) {
            Some(c6_state::ProductionItem::Project(kind)) => {
                i32::from(rules.project(kind).citizen_pressure_q8)
            }
            _ => 0,
        };
        let strength = ONE
            + ONE * state.congress().nuclear_pressure(other)
            + age * ONE / 100
            + i32::from(p.capital == id) * ONE
            + project;
        let mut raw = i64::from(strength) * i64::from(source.population);
        // The preview reassigns the target only for grouping sources.
        // Dominance still checks the actual owner of the destination plot.
        if other != city.owner {
            ctx.plot = Some(city.plot);
            let bonus = sum_i32(
                rules,
                state,
                TargetKind::Player,
                Channel::ForeignPressurePercent,
                &ctx,
            );
            raw = raw * i64::from(100 + bonus) / 100;
        }
        // A failed nuclear emergency can outweigh a Dark Age city's
        // pressure. XP2 discards nonpositive sources before distance.
        if raw <= 0 {
            continue;
        }
        let factor = (10 - dist) * 256 / 10;
        raw = raw * i64::from(factor) / 256;
        if foreign {
            result.foreign += raw;
            credit(other, raw, Origin::Citizen(source.plot));
        } else {
            result.domestic += raw;
        }
    }
    result
}

fn local(
    rules: &CompiledRules,
    state: &GameState,
    runtime: Option<&SimRuntime>,
    city: &City,
    opening: economy::OpeningYields,
) -> i32 {
    let owner = city.owner;
    let Some(p) = state.players().get(owner) else {
        return 0;
    };
    let mut ctx = EvalContext::for_city(owner, city.id);
    ctx.plot = Some(city.plot);
    let preslav = if state.has_city_state_bonus(owner, c6_rules::CityState::Preslav) {
        2 * economy::military_tiers(rules, city)
    } else {
        0
    };
    let mut points = i32::from(city.military_loyalty)
        + state.congress().emergency_loyalty(city.plot)
        + preslav
        + sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::LoyaltyPerTurn,
            &ctx,
        );
    points += match state
        .congress()
        .outcome(c6_state::congress::Target::Migration(owner))
    {
        Some(true) => -5,
        Some(false) => 5,
        None => 0,
    };
    if let Some(g) = p.governor_at(city.id) {
        points += 8 + i32::from(p.governor_title_count(g))
            * sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::LoyaltyPerTitle,
                &ctx,
            );
    }
    // Martial law queries the actual district defenders. The separate
    // garrison requirement can instead select the arriving unit alone.
    let arrival = economy::center_arrival(state, city);
    let defender = if arrival.is_none() || city.occupied {
        economy::garrisons(rules, state, city, runtime).max_by_key(|u| u.formation as u8)
    } else {
        None
    };
    if city.occupied && defender.is_some() {
        points += 8 + sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::MartialLawLoyalty,
            &ctx,
        );
    }
    if let Some(garrison) = arrival.or(defender) {
        let mut ctx = ctx;
        ctx.unit = Some(garrison.id);
        points += sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::GarrisonLoyalty,
            &ctx,
        );
    }
    if p.kind == PlayerKind::FreeCities {
        points += 10;
    } else {
        points += match opening.amenities {
            5.. => 6,
            3..=4 => 3,
            ..=-3 => -6,
            -2..=-1 => -3,
            _ => 0,
        };
        if city.population >= 2 && opening.surplus_q8(city.population) < 0 {
            points -= 4;
        }
    }
    if p.kind == PlayerKind::CityState {
        points += 20 + 2 * state.most_envoys(owner);
    }
    if let Some((founded, majority)) = p.religion.zip(city.majority_religion()) {
        points += if founded == majority { 3 } else { -3 };
    }
    let founder = city.original_owner;
    let mut raw = points * ONE;
    if founder != owner && state.players().get(founder).is_some_and(|p| p.alive) {
        let against = state.diplomacy().get(owner, founder).grievances;
        let offset = state.diplomacy().get(founder, owner).grievances;
        // 0.025 is six Q8 ticks per net grievance.
        raw -= (against - offset).saturating_mul(6).clamp(0, 10 * ONE);
    }
    raw
}

fn opening(rules: &CompiledRules, state: &GameState, city_id: CityId) -> economy::OpeningYields {
    economy::opening_yields(&mut YieldBatch::new(rules, state), city_id)
}

/// Identity pressure at an existing city, before local loyalty effects
/// such as amenities, garrison, governors and envoy bonuses.
pub fn identity_pressure_q8(rules: &CompiledRules, state: &GameState, city: &City) -> i32 {
    pressure(rules, state, city).delta()
}

pub fn loyalty_per_turn_q8(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    city_id: CityId,
) -> i32 {
    let Some(c) = state.cities().get(city_id) else {
        return 0;
    };
    // The cache displays zero under a full loyalty guarantee. The turn
    // update can still restore a shortfall left by an immediate effect.
    if loyalty_floor(rules, state, c) == 100 {
        return 0;
    }
    identity_pressure_q8(rules, state, c)
        + local(
            rules,
            state,
            Some(runtime),
            c,
            opening(rules, state, city_id),
        )
}

pub use c6_state::entities::LoyaltyTrend;

/// Whole points for display. Settlement retains the fractional balance.
pub fn loyalty_per_turn(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    city_id: CityId,
) -> i16 {
    let raw = loyalty_per_turn_q8(rules, state, runtime, city_id);
    ((raw + raw.signum() * 128) / ONE) as i16
}

fn winner(city: &City) -> Option<PlayerId> {
    let mut best = 0;
    let mut result = None;
    for &(id, n) in &city.identity.accumulated {
        if n > best {
            best = n;
            result = Some(id);
        } else if n == best {
            result = None;
        }
    }
    result
}

pub(crate) fn accumulate(c: &mut City, id: PlayerId, n: i64) {
    if n == 0 || c.identity.rejected.contains(id.index()) {
        return;
    }
    if let Some((_, value)) = c.identity.accumulated.iter_mut().find(|(p, _)| *p == id) {
        *value = (*value + n).max(0);
    } else if n > 0 {
        c.identity.accumulated.push((id, n));
    }
}

fn loyalty_floor(rules: &CompiledRules, state: &GameState, city: &City) -> i32 {
    sum_i32(
        rules,
        state,
        TargetKind::City,
        Channel::LoyaltyFloor,
        &EvalContext::for_city(city.owner, city.id),
    )
    .clamp(0, 100)
}

/// The owner sees current aggregate identity pressure, not the separate
/// foreign inputs. Recalculating a ratio after a domestic population or
/// project change could disclose the strength of an unseen rival city.
pub(crate) fn can_project(
    r: &CompiledRules,
    before: &GameState,
    after: &GameState,
    city: CityId,
    runtime: &SimRuntime,
    output: economy::OpeningYields,
) -> bool {
    let c = before.cities().get(city).unwrap();
    let actor = c.owner;
    if !before.players().iter().any(|(id, p)| {
        id != actor
            && p.kind == PlayerKind::Major
            && before.diplomacy().has_met(actor, id)
            && !before.same_team(actor, id)
            && before.diplomacy().get(actor, id).alliance_kind != Some(Alliance::Cultural)
    }) {
        return true;
    }
    let old = pressure(r, before, c);
    let c = after.cities().get(city).unwrap();
    // IsAlwaysFullyLoyal overrides even an unknown pressure ratio. Use
    // the live status after this city's production (including a new Statue).
    if loyalty_floor(r, after, c) == 100 {
        return true;
    }
    let new = pressure(r, after, c);
    if old.domestic == new.domestic {
        return true;
    }
    // +20 net of our governors is possible only with a saturated
    // ratio and no direct foreign penalties. Foreign pressure is then
    // at most one third of our old pressure. Both extremes must clamp
    // to the same score before we can publish the new balance.
    if old.delta() - old.friendly != 20 * ONE {
        return false;
    }
    let minimum = Pressure {
        domestic: new.domestic,
        foreign: old.domestic / 3,
        direct: new.friendly,
        ..Default::default()
    }
    .delta();
    minimum == 20 * ONE + new.friendly
        || c.loyalty_q8() + minimum + local(r, after, Some(runtime), c, output) >= 100 * ONE
}

/// AdjustCityAlwaysLoyal recalculates affected cities on both attachment
/// and removal. Compare the actual rule results so unrelated cities keep
/// their cached timer through a change of wonder ownership.
#[derive(Default)]
pub(crate) struct Guarantees(Vec<(CityId, i32)>);

impl Guarantees {
    pub(crate) fn before(r: &CompiledRules, s: &GameState, wonder: &c6_rules::WonderDef) -> Self {
        if !wonder
            .modifiers
            .iter()
            .any(|m| m.channel == Channel::LoyaltyFloor)
        {
            return Self::default();
        }
        Self(
            s.cities()
                .iter()
                .map(|(id, c)| (id, loyalty_floor(r, s, c)))
                .collect(),
        )
    }

    pub(crate) fn at_city(r: &CompiledRules, s: &GameState, city: CityId) -> Self {
        r.wonders
            .iter()
            .find(|d| {
                s.operating_wonder_city(d.kind) == Some(city)
                    && d.modifiers
                        .iter()
                        .any(|m| m.channel == Channel::LoyaltyFloor)
            })
            .map(|d| Self::before(r, s, d))
            .unwrap_or_default()
    }

    pub(crate) fn resolve(self, r: &CompiledRules, w: &mut WorldMut<'_>) {
        for (id, prior) in self.0 {
            if let Some(c) = w.state().cities().get(id)
                && loyalty_floor(r, w.state(), c) != prior
            {
                refresh_trend(r, w, id);
            }
        }
    }
}

/// XP2 caches the direction and timer on city events. Pressure changes
/// elsewhere can alter the live rate without updating this forecast.
pub(crate) fn refresh_trend(r: &CompiledRules, w: &mut WorldMut<'_>, id: CityId) {
    let s = w.state();
    let Some(c) = s.cities().get(id) else { return };
    let trend = if loyalty_floor(r, s, c) == 100 {
        LoyaltyTrend::Stable
    } else {
        LoyaltyTrend::at_rate(
            c.loyalty_q8(),
            identity_pressure_q8(r, s, c) + local(r, s, None, c, opening(r, s, id)),
        )
    };
    if c.identity.trend != trend {
        w.edit_city(id, |c| c.identity.trend = trend);
    }
}

pub(crate) fn settle(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    id: CityId,
    opening: economy::OpeningYields,
) -> Option<Rebellion> {
    let state = world.state();
    let city = state.cities().get(id)?;
    let free = state.players().get(city.owner)?.kind == PlayerKind::FreeCities;
    let mut totals = [0; 64];
    let floor = loyalty_floor(rules, state, city);
    // Independent cities accumulate foreign contributions even while
    // protected. A guarantee restores only the missing balance.
    let mut newcomers = Vec::new();
    let pressure = pressure_for_owner(rules, state, city, city.owner, |player, amount, origin| {
        totals[player.index()] += amount;
        if free && amount > 0 && !city.identity.accumulated.iter().any(|&(p, _)| p == player) {
            let rank = match origin {
                Origin::Citizen(plot) => state
                    .board()
                    .geometry()
                    .neighborhood(city.plot, LOYALTY_RADIUS as u16)
                    .position(|q| q == plot)
                    .unwrap(),
                Origin::Governor => usize::MAX - 1,
                Origin::Work => usize::MAX,
            };
            newcomers.push((rank, player));
        }
    });
    newcomers.sort_unstable();
    let delta = if floor == 100 {
        100 * ONE - city.loyalty_q8()
    } else {
        pressure.delta() + local(rules, state, Some(runtime), city, opening)
    };
    let next = (city.loyalty_q8() + delta).clamp(floor * ONE, 100 * ONE);
    let trend = if floor == 100 {
        LoyaltyTrend::Stable
    } else {
        LoyaltyTrend::at_rate(next, delta)
    };
    let warn = (trend.losing() && !city.identity.trend.losing())
        || (city.loyalty_q8() > 25 * ONE && next <= 25 * ONE);
    if trend != city.identity.trend
        || warn != city.identity.loyalty_warning
        || next != city.loyalty_q8()
        || free
        || (delta != 0 && delta != city.identity.last_change_q8)
    {
        world.edit_city(id, |c| {
            c.identity.trend = trend;
            c.identity.loyalty_warning = warn;
            c.change_loyalty_q8(delta);
            if c.loyalty_q8() < floor * ONE {
                c.set_loyalty_q8(floor * ONE);
            }
            if free {
                for (player, value) in &mut c.identity.accumulated {
                    *value = (*value + totals[player.index()]).max(0);
                }
                for (_, player) in newcomers {
                    accumulate(c, player, std::mem::take(&mut totals[player.index()]));
                }
            }
        });
    }
    if warn {
        world.report_loyalty_warning(id);
    }
    // ChangeLoyalty(0) leaves an existing transfer intact. A major city
    // reduced to zero by Foment Unrest still revolts on a flat turn. Free
    // Cities with tied identities can remain at zero without a claimant.
    if next != 0 || (free && delta == 0) {
        return None;
    }
    let state = world.state();
    if free {
        return winner(state.cities().get(id)?).map(Rebellion::Join);
    }
    // Direct accessions use this turn's strongest source, in player order.
    let mut most = 0;
    let mut target = Rebellion::Free;
    for (i, &v) in totals.iter().enumerate() {
        if v > most {
            most = v;
            let pid = PlayerId::new(i as u32);
            target = if has_flag(
                rules,
                state,
                RuleFlag::SkipFreeCity,
                &EvalContext::for_player(pid),
            ) {
                Rebellion::Join(pid)
            } else {
                Rebellion::Free
            };
        }
    }
    Some(target)
}

pub fn settle_city_loyalty(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    id: CityId,
) -> bool {
    let yields = opening(rules, world.state(), id);
    settle(rules, world, runtime, id, yields).is_some()
}
