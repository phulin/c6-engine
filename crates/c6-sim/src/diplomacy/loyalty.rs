//! Gathering Storm Loyalty pressure (9-tile population radius, amenities,
//! Monument, garrison, Governors) and Governor assignments.

use crate::WorldMut;
use crate::state::{City, GameState, PlayerKind};
use crate::{economy, modifiers::Evaluation};
use c6_core::{CityId, EntityId, PlayerId};
use c6_rules::{Age, Alliance, Channel, GovernorKind, RuleFlag, TargetKind};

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
    if c.owner != actor {
        let foreign = if state
            .players()
            .get(c.owner)
            .is_some_and(|p| p.kind == PlayerKind::CityState)
        {
            matches!(governor, GovernorKind::Amani | GovernorKind::Ibrahim)
                && super::check_influence(state, actor, c.owner).is_ok()
        } else {
            governor == GovernorKind::Ibrahim
        };
        if !foreign || state.is_at_war(actor, c.owner) {
            return Err("governor cannot serve in this city");
        }
    }
    if p.governors.neutralized[governor as usize] != 0 {
        return Err("governor neutralized");
    }
    if !p.has_governor(governor) {
        return Err("governor not appointed");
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
        before.resolve(world, actor);
    }
    let posting = Influence::posting(world.state(), city, actor);
    world.assign_governor(actor, governor, city);
    if let Some(before) = posting {
        before.arrive(world, actor);
    }
    if previous.is_some() && previous != city {
        refresh_trend(world, previous);
    }
    refresh_trend(world, city);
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

fn pressure(state: &GameState, city: &City) -> Pressure {
    pressure_for_owner(state, city, city.owner, |_, _, _| {})
}

/// The captured source still supplies its original age, population and
/// capital modifiers, but counts on the captor's side of the ratio.
pub fn captured_identity_pressure_q8(state: &GameState, city: &City, captor: PlayerId) -> i32 {
    pressure_for_owner(state, city, captor, |_, _, _| {}).delta()
}

pub(crate) fn nearby(state: &GameState, city: &City) -> Vec<(CityId, u32)> {
    let geom = state.board().geometry();
    let mut centers = state.centers_near(city.plot, (LOYALTY_RADIUS + 1) as u16);
    centers.sort_unstable();
    centers
        .into_iter()
        .map(|id| {
            let source = state.cities().get(id).unwrap();
            (id, geom.distance(city.plot, source.plot))
        })
        .collect()
}

fn source_rank(state: &GameState, city: &City, plot: c6_core::PlotId) -> usize {
    state
        .board()
        .geometry()
        .neighborhood(city.plot, (LOYALTY_RADIUS + 1) as u16)
        .position(|p| p == plot)
        .unwrap()
}

fn pressure_for_owner(
    state: &GameState,
    city: &City,
    owner: PlayerId,
    mut credit: impl FnMut(PlayerId, i64, Origin),
) -> Pressure {
    let rules = state.rules();
    let liberator = city.identity.liberator.filter(|_| owner == city.owner);
    let mut result = Pressure::default();
    let exempt = state.players().get(owner).and_then(|us| {
        let posting = us.governor_assignments[GovernorKind::Ibrahim as usize];
        let host = state.cities().get(posting)?.owner;
        (host != owner
            && us.has_established_promotion(posting, c6_rules::GovernorPromotion::GrandVisier))
        .then_some(host)
    });
    // Governor pressure is independent of population, first contact and the
    // host city's owner. Credit foreign sources for Free City accessions too.
    let team = state.team_of(owner);
    for index in state.derived().effects.pressure_governors.iter_ones() {
        let id = PlayerId::from_index(index);
        let Some(p) = state.players().get(id) else {
            continue;
        };
        if !p.alive
            || (p.governors.sites.is_empty() && p.leader != Some(c6_rules::Leader::Lautaro))
            || exempt == Some(id)
            || liberator == Some(id)
            || city.identity.rejected.contains(id.index())
            || (id != owner
                && (team == Some(p.team)
                    || state.diplomacy().get(owner, id).alliance_kind == Some(Alliance::Cultural)))
        {
            continue;
        }
        // Toqui's pressure is attached to assigned governors, once per city per player.
        let mut apply = |raw| {
            if id == owner {
                result.direct += raw;
                result.friendly += raw;
            } else {
                result.direct -= raw;
                credit(id, i64::from(raw), Origin::Governor);
            }
        };
        if p.leader == Some(c6_rules::Leader::Lautaro)
            && p.governor_assignments.iter().enumerate().any(|(i, &site)| {
                p.governors.lost_toqui & (1 << i) == 0
                    && state.cities().get(site).is_some_and(|source| {
                        state.board().geometry().distance(city.plot, source.plot)
                            <= LOYALTY_RADIUS + 1
                    })
            })
        {
            apply(4 * ONE);
        }
        // The receiving plot's actual owner selects the promotion, even
        // during capture previews. Amani can be posted in a foreign city.
        let (title, amount) = if state.board().owner(city.plot) == Some(id) {
            (
                c6_rules::GovernorPromotion::GarrisonCommander,
                GovernorKind::GARRISON_LOYALTY,
            )
        } else {
            (
                c6_rules::GovernorPromotion::Emissary,
                GovernorKind::EMISSARY_LOYALTY,
            )
        };
        let site = p.governor_assignments[title.governor() as usize];
        if p.has_established_promotion(site, title)
            && let Some(source) = state.cities().get(site)
            && state.board().geometry().distance(city.plot, source.plot) <= LOYALTY_RADIUS + 1
        {
            apply(ONE * amount);
        }
    }

    let hypothetical;
    let neighbors = if state
        .cities()
        .get(city.id)
        .is_some_and(|c| c.plot == city.plot)
    {
        &state.derived().neighbors[city.id.index()]
    } else {
        hypothetical = nearby(state, city);
        &hypothetical
    };
    // Windows XP2 (0x113c26) leaves the previous source's population
    // pressure in the slot when a Free City influences a city-state.
    // Only this combination needs IterateNeighbors order for the ratio.
    let mut ordered;
    let minor = state
        .players()
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::CityState);
    let neighbors = if minor
        && neighbors.iter().any(|&(id, _)| {
            let other = state.cities().get(id).unwrap().owner;
            state
                .players()
                .get(other)
                .is_some_and(|p| p.kind == PlayerKind::FreeCities)
        }) {
        ordered = neighbors.clone();
        ordered.sort_by_cached_key(|&(id, _)| {
            source_rank(state, city, state.cities().get(id).unwrap().plot)
        });
        &ordered
    } else {
        neighbors
    };
    let mut previous = 0;
    let destination = state.board().owner(city.plot);
    for &(id, dist) in neighbors {
        let source = state.cities().get(id).unwrap();
        let other = source.owner;
        let Some(p) = state.players().get(other) else {
            continue;
        };
        let captured = id == city.id && other != owner;
        let foreign = other != owner && !captured;
        let reuse = foreign && minor && p.kind == PlayerKind::FreeCities;
        if foreign
            && ((!reuse
                && (p.kind != PlayerKind::Major || !state.diplomacy().has_met(other, owner)))
                || !p.alive
                || team == Some(p.team)
                || exempt == Some(other)
                || liberator == Some(other)
                || state.diplomacy().get(owner, other).alliance_kind == Some(Alliance::Cultural))
        {
            continue;
        }
        let rejected = city
            .identity
            .rejected
            .contains(if captured { owner } else { other }.index());
        // Great Works contribute directly and include the outer ring where
        // the citizen distance multiplier has already reached zero.
        if foreign
            && !source.works.is_empty()
            && !source.identity.rejected.contains(other.index())
            && Evaluation::for_player(state, other).has_flag(RuleFlag::CourtOfLove)
        {
            let works = source.works.len() as i32 * ONE;
            result.direct -= works;
            if !rejected {
                credit(other, i64::from(works), Origin::Work);
            }
        }
        if rejected {
            continue;
        }
        if reuse {
            result.foreign += previous;
            continue;
        }
        previous = 0;
        if dist > LOYALTY_RADIUS {
            continue;
        }
        // GetIdentityPerTurnPerCitizen replaces the capital's extra
        // pressure with this city's only when the owner has a capital.
        // A surviving empire can lose its palace to direct destruction.
        let age = match p.ages.age {
            _ if p.capital.is_none() => 0,
            Age::Normal => 0,
            Age::Dark => -ONE / 2,
            Age::Golden | Age::Heroic => ONE / 2,
        };
        let project = match source.active_order().map(|order| order.item) {
            Some(crate::state::ProductionItem::Project(kind)) => {
                i32::from(rules.project(kind).citizen_pressure_q8)
            }
            _ => 0,
        };
        let strength = ONE
            + ONE * state.congress().nuclear_pressure(other)
            + age
            + i32::from(p.capital == id) * ONE
            + project;
        let mut raw = i64::from(strength) * i64::from(source.population);
        // The preview reassigns the target only for grouping sources.
        // Dominance still checks the actual owner of the destination plot.
        if other != city.owner
            && destination
                .is_some_and(|id| id != other && p.tourism.dominant_over.contains(id.index()))
        {
            raw = raw * 125 / 100;
        }
        // A failed nuclear emergency can outweigh a Dark Age city's
        // pressure. XP2 discards nonpositive sources before distance.
        if raw <= 0 {
            continue;
        }
        let factor = (10 - dist) * 256 / 10;
        raw = raw * i64::from(factor) / 256;
        previous = raw;
        if foreign {
            result.foreign += raw;
            credit(other, raw, Origin::Citizen(source.plot));
        } else {
            result.domestic += raw;
        }
    }
    result
}

fn local(state: &GameState, city: &City, opening: economy::OpeningYields) -> i32 {
    let owner = city.owner;
    let Some(p) = state.players().get(owner) else {
        return 0;
    };
    let mut ctx = Evaluation::for_city(state, city.id);
    ctx.plot = Some(city.plot);
    let preslav = if state.has_city_state_bonus(owner, c6_rules::CityState::Preslav) {
        2 * economy::military_tiers(state, city)
    } else {
        0
    };
    let routes = if p.leader == Some(c6_rules::Leader::Wilhelmina) {
        2 * state
            .routes_at(city.id)
            .filter(|r| {
                r.origin == city.id
                    && state
                        .cities()
                        .get(r.destination)
                        .is_some_and(|d| d.owner == owner)
            })
            .count() as i32
    } else {
        0
    };
    let mut points = routes
        + i32::from(city.military_loyalty)
        + state.congress().emergency_loyalty(city.plot)
        + preslav
        + ctx.sum_i32(TargetKind::City, Channel::LoyaltyPerTurn);
    points += match state
        .congress()
        .outcome(crate::state::congress::Target::Migration(owner))
    {
        Some(true) => -5,
        Some(false) => 5,
        None => 0,
    };
    if let Some(g) = p.governor_at(city.id) {
        points += 8 + i32::from(p.governor_title_count(g))
            * ctx.sum_i32(TargetKind::City, Channel::LoyaltyPerTitle);
    }
    // Martial law queries the actual district defenders. The separate
    // garrison requirement can instead select the arriving unit alone.
    let arrival = economy::center_arrival(state, city);
    let defender = if arrival.is_none() || city.occupied {
        economy::garrisons(state, city).max_by_key(|u| u.formation as u8)
    } else {
        None
    };
    if city.occupied && defender.is_some() {
        points += 8 + ctx.sum_i32(TargetKind::City, Channel::MartialLawLoyalty);
    }
    if let Some(garrison) = arrival.or(defender) {
        let ctx = ctx.with_unit(garrison.id);
        points += ctx.sum_i32(TargetKind::City, Channel::GarrisonLoyalty);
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

fn opening(state: &GameState, city_id: CityId) -> economy::OpeningYields {
    economy::opening_yields(state, city_id)
}

/// Identity pressure at an existing city, before local loyalty effects
/// such as amenities, garrison, governors and envoy bonuses.
pub fn identity_pressure_q8(state: &GameState, city: &City) -> i32 {
    pressure(state, city).delta()
}

pub fn loyalty_per_turn_q8(state: &crate::state::GameState, city_id: CityId) -> i32 {
    let Some(c) = state.cities().get(city_id) else {
        return 0;
    };
    // The cache displays zero under a full loyalty guarantee. The turn
    // update can still restore a shortfall left by an immediate effect.
    if loyalty_floor(state, c) == 100 {
        return 0;
    }
    identity_pressure_q8(state, c) + local(state, c, opening(state, city_id))
}

pub use crate::state::entities::LoyaltyTrend;

/// Whole points for display. Settlement retains the fractional balance.
pub fn loyalty_per_turn(state: &crate::state::GameState, city_id: CityId) -> i16 {
    let raw = loyalty_per_turn_q8(state, city_id);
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

fn loyalty_floor(state: &GameState, city: &City) -> i32 {
    Evaluation::for_city(state, city.id)
        .sum_i32(TargetKind::City, Channel::LoyaltyFloor)
        .clamp(0, 100)
}

/// AdjustCityAlwaysLoyal recalculates affected cities on both attachment
/// and removal. Compare the actual rule results so unrelated cities keep
/// their cached timer through a change of wonder ownership.
#[derive(Default)]
pub(crate) struct Guarantees(Vec<(CityId, i32)>);

impl Guarantees {
    pub(crate) fn before(s: &GameState, wonder: &c6_rules::WonderDef) -> Self {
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
                .map(|(id, c)| (id, loyalty_floor(s, c)))
                .collect(),
        )
    }

    pub(crate) fn at_city(s: &GameState, city: CityId) -> Self {
        let r = s.rules();
        r.wonders
            .iter()
            .find(|d| {
                s.operating_wonder_city(d.kind) == Some(city)
                    && d.modifiers
                        .iter()
                        .any(|m| m.channel == Channel::LoyaltyFloor)
            })
            .map(|d| Self::before(s, d))
            .unwrap_or_default()
    }

    pub(crate) fn resolve(self, w: &mut WorldMut<'_>) {
        for (id, prior) in self.0 {
            if let Some(c) = w.state().cities().get(id)
                && loyalty_floor(w.state(), c) != prior
            {
                refresh_trend(w, id);
            }
        }
    }
}

/// XP2 caches the direction and timer on city events. Pressure changes
/// elsewhere can alter the live rate without updating this forecast.
pub(crate) fn refresh_trend(w: &mut WorldMut<'_>, id: CityId) {
    let s = w.state();
    let Some(c) = s.cities().get(id) else { return };
    let trend = if loyalty_floor(s, c) == 100 {
        LoyaltyTrend::Stable
    } else {
        LoyaltyTrend::at_rate(
            c.loyalty_q8(),
            identity_pressure_q8(s, c) + local(s, c, opening(s, id)),
        )
    };
    if c.identity.trend != trend {
        w.set_city_identity_trend(id, trend);
    }
}

pub(crate) fn settle(
    world: &mut WorldMut<'_>,
    id: CityId,
    opening: economy::OpeningYields,
) -> Option<Rebellion> {
    let state = world.state();
    let city = state.cities().get(id)?;
    let free = state.players().get(city.owner)?.kind == PlayerKind::FreeCities;
    let mut totals = [0; 64];
    let floor = loyalty_floor(state, city);
    // Independent cities accumulate foreign contributions even while
    // protected. A guarantee restores only the missing balance.
    let mut newcomers = Vec::new();
    let pressure = if free {
        pressure_for_owner(state, city, city.owner, |player, amount, origin| {
            totals[player.index()] += amount;
            if amount > 0 && !city.identity.accumulated.iter().any(|&(p, _)| p == player) {
                let rank = match origin {
                    Origin::Citizen(plot) => source_rank(state, city, plot),
                    Origin::Governor => usize::MAX - 1,
                    Origin::Work => usize::MAX,
                };
                newcomers.push((rank, player));
            }
        })
    } else if floor == 100 {
        Pressure::default()
    } else {
        pressure(state, city)
    };
    newcomers.sort_unstable();
    let delta = if floor == 100 {
        100 * ONE - city.loyalty_q8()
    } else {
        pressure.delta() + local(state, city, opening)
    };
    let next = (city.loyalty_q8() + delta).clamp(floor * ONE, 100 * ONE);
    let trend = if floor == 100 {
        LoyaltyTrend::Stable
    } else {
        LoyaltyTrend::at_rate(next, delta)
    };
    if trend != city.identity.trend
        || next != city.loyalty_q8()
        || free
        || (delta != 0 && (next == 0 || delta != city.identity.last_change_q8))
    {
        world.apply_city_loyalty_tick(
            id,
            trend,
            delta,
            floor,
            free,
            totals,
            newcomers.into_iter().map(|(_, player)| player).collect(),
        );
    }
    world.state().cities().get(id)?.identity.transfer
}

pub(crate) fn transfer_target(state: &GameState, city: &City) -> Option<Rebellion> {
    if city.loyalty_q8() != 0 {
        return None;
    }
    if state.players().get(city.owner)?.kind == PlayerKind::FreeCities {
        return winner(city).map(Rebellion::Join);
    }
    let mut totals = [0; 64];
    pressure_for_owner(state, city, city.owner, |player, amount, _| {
        totals[player.index()] += amount;
    });
    // Direct accessions use this turn's strongest source, in player order.
    let mut most = 0;
    let mut target = Rebellion::Free;
    for (i, &v) in totals.iter().enumerate() {
        let pid = PlayerId::new(i as u32);
        if v > most
            && pid != city.owner
            && state
                .players()
                .get(pid)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        {
            most = v;
            target = if Evaluation::for_player(state, pid).has_flag(RuleFlag::CourtOfLove) {
                Rebellion::Join(pid)
            } else {
                Rebellion::Free
            };
        }
    }
    Some(target)
}

pub fn settle_city_loyalty(world: &mut WorldMut<'_>, id: CityId) -> bool {
    let yields = opening(world.state(), id);
    settle(world, id, yields).is_some()
}

#[test]
fn free_city_repeats_preceding_population_pressure_against_a_city_state() {
    use crate::state::Board;
    use c6_core::{GovernmentKind, PlotId};
    use c6_rules::Terrain;

    let mut state = GameState::new(
        Board::new(20, 20, false, Terrain::Grassland),
        Default::default(),
    );
    let mut rt = crate::SimRuntime::setup();
    let mut w = state.world_mut(&mut rt);
    let [major, minor, free] = [
        PlayerKind::Major,
        PlayerKind::CityState,
        PlayerKind::FreeCities,
    ]
    .map(|kind| w.add_player(String::new(), kind, GovernmentKind::Chiefdom));
    w.set_met(major, minor);
    // Both sources are four tiles away. Insert them in reverse scan order.
    let mut add = |owner, x: u32, y: u32, population| {
        let mut city = City::new(owner, PlotId::new(x + 20 * y), 1);
        city.population = population;
        city.territory.push(city.plot);
        w.insert_city(city)
    };
    let target = add(minor, 10, 9, 3);
    add(free, 7, 7, 5);
    add(major, 9, 13, 3);
    let state = w.state();
    let p = pressure(state, state.cities().get(target).unwrap());
    assert_eq!(p.domestic, 3 * 512);
    assert_eq!(p.foreign, 2 * 3 * 2 * 153);
    assert_eq!(p.delta(), -500);
}
