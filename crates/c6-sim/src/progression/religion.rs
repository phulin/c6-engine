//! Religion & Pantheons: Pantheon founding, Great Prophet religion
//! founding, Missionary/Apostle spreading, passive pressure (radius 10), and
//! Religious Victory evaluation.

pub mod benefits;
pub mod conversion;
pub(crate) mod guru;

pub fn can_religious_heal(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &crate::SimRuntime,
    actor: PlayerId,
    unit: UnitId,
) -> bool {
    religious_healing(rules, state, runtime, actor, unit)
        .next()
        .is_some()
}

/// Visible targets and HP restored, including a wounded healer itself.
pub fn religious_healing(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &crate::SimRuntime,
    actor: PlayerId,
    unit: UnitId,
) -> impl Iterator<Item = (UnitId, i16)> {
    let targets = guru::targets(rules, state, runtime, actor, unit).unwrap_or_default();
    targets.into_iter().filter_map(move |id| {
        let target = state.units().get(id)?;
        if target.owner != actor
            && !crate::visibility::sees_unit(rules, state, state.players().get(actor)?, target)
        {
            return None;
        }
        let amount = rules.unit(state.units().get(unit)?.kind).religious_heal;
        Some((id, amount.min(crate::state::Unit::MAX_HP - target.hp)))
    })
}
mod forecast;
pub(crate) use forecast::update_forecasts;
mod pressure;
pub(crate) use pressure::project_pressure;
pub use pressure::{city_pressure_q8, settle_pressure};

use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::modifiers::{self, EvalContext};
use crate::state::{GameState, PlayerKind, Religion, Victory, VictoryKind};
use c6_core::{BeliefId, CityId, EntityId, MovementPoints, PlayerId, ReligionId, UnitId};
use c6_rules::{BeliefKind, Channel, CompiledRules, TargetKind};

/// XP2 rounds the minimum to whole Faith before comparing or spending.
pub fn pantheon_cost(state: &GameState) -> i64 {
    i64::from(state.game_speed().adjust(25)) * 100
}
pub const PASSIVE_PRESSURE_RADIUS: u32 = 10;

/// Game::Religion chooses once before player income. The previous player
/// sits out one round unless nobody else is waiting. Equal balances keep
/// the first living major in roster order, even below the Faith threshold.
pub(crate) fn select_pantheon_founder(world: &mut WorldMut<'_>) {
    let s = world.state();
    let previous = s.pantheon_founder();
    let next = s
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major && p.pantheon.is_none())
        .max_by_key(|(id, p)| {
            (
                Some(*id) != previous,
                p.faith_precise(),
                std::cmp::Reverse(*id),
            )
        })
        .map(|(id, _)| id);
    world.set_pantheon_founder(next);
}

fn pantheon_eligible(state: &GameState, actor: PlayerId) -> Result<(), &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    if !p.alive || p.kind != PlayerKind::Major || state.pantheon_founder() != Some(actor) {
        return Err("not this player's turn to found a pantheon");
    }
    if p.pantheon.is_some() || p.religion.is_some() {
        return Err("pantheon already founded");
    }
    if p.faith < pantheon_cost(state) {
        return Err("insufficient faith for a pantheon");
    }
    Ok(())
}

/// DoReligion checks after Faith income and pressure. A later Faith grant
/// can enable the operation without sending a fresh notification.
pub(crate) fn check_pantheon_notification(world: &mut WorldMut<'_>, actor: PlayerId) {
    let eligible = pantheon_eligible(world.state(), actor).is_ok();
    if let Some(p) = world.state().players().get(actor)
        && p.human_difficulty.is_some()
        && p.religion_progress.pantheon_notification != eligible
    {
        let mut progress = p.religion_progress;
        progress.pantheon_notification = eligible;
        world
            .player_mut(actor)
            .unwrap()
            .set_religion_progress(progress);
    }
}

pub(crate) fn obligation(s: &GameState, p: &crate::state::Player) -> Option<crate::Obligation> {
    use crate::Obligation::*;
    p.human_difficulty?;
    if p.religion_progress.unspent_beliefs > 0 {
        return Some(if p.religion.is_none() {
            ChooseReligion
        } else {
            ChooseBelief
        });
    }
    (p.religion_progress.pantheon_notification && pantheon_eligible(s, p.id).is_ok())
        .then_some(ChoosePantheon)
}

pub fn can_found_pantheon(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    belief: BeliefId,
) -> Result<(), &'static str> {
    pantheon_eligible(state, actor)?;
    let def = rules.beliefs.get(belief.index()).ok_or("unknown belief")?;
    if def.kind != BeliefKind::Pantheon {
        return Err("belief is not a pantheon");
    }
    if state.pantheons_claimed().contains(belief.index()) {
        return Err("pantheon already claimed");
    }
    Ok(())
}

pub fn apply_found_pantheon(world: &mut WorldMut<'_>, actor: PlayerId, belief: BeliefId) {
    found_pantheon(c6_rules::stock_rules().0, world, actor, belief)
}

pub(crate) fn found_pantheon(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    belief: BeliefId,
) {
    world.claim_pantheon(actor, belief);
    check_pantheon_notification(world, actor);
    grant_pantheon_unit(rules, world, actor);
    let cost = pantheon_cost(world.state());
    if let Some(mut p) = world.player_mut(actor) {
        *p.faith_mut() = p.faith.saturating_sub(cost);
    }
    gossip::notify(world, Gossip::Pantheon(belief), actor, None);
    if let Some(b) = &rules.boosts {
        super::boost_civic(rules, world, actor, b.pantheon);
    }
    super::ages::record_with_rules(rules, world, actor, super::ages::Moment::Pantheon);
    refresh_cities(
        world,
        Some(actor),
        crate::state::reports::CityReligionChange::Pantheon,
    );
}

fn refresh_cities(
    world: &mut WorldMut<'_>,
    owner: Option<PlayerId>,
    change: crate::state::reports::CityReligionChange,
) {
    let cities = world
        .state()
        .players()
        .iter()
        .filter(|(id, p)| owner.map_or(p.alive, |actor| *id == actor))
        .flat_map(|(_, p)| p.cities_in_slot_order())
        .collect::<Vec<_>>();
    for city in cities {
        world.report_city_religion(city, change);
    }
}

/// The run-once modifier requires a capital. An unsettled player receives
/// the grant on acquiring their first city instead.
pub(crate) fn grant_pantheon_unit(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    if let Some(p) = world.state().players().get(actor)
        && let Some(belief) = p.pantheon
        && let Some(unit) = rules.belief(belief).free_unit
        && let Some(city) = p.capital.into_option()
    {
        // XP2 spends the free unit's moves before placing it in the
        // capital (Religious Settlements, Online event 22651).
        if let Some(id) = crate::economy::construction::grant_formation(
            rules,
            world,
            city,
            unit,
            c6_rules::MilitaryFormation::Single,
        ) {
            crate::movement::finish_unit_moves(world, id);
        }
    }
}

pub fn belief_claimed(state: &GameState, belief: BeliefId) -> bool {
    state.pantheons_claimed().contains(belief.index())
        || state.religions().iter().any(|(_, r)| {
            r.founder_belief == belief
                || r.follower_belief == belief
                || r.enhancer == Some(belief)
                || r.worship == Some(belief)
        })
}

/// All three secondary classes have the same adoption order. The same
/// slot check applies on founding and on either subsequent evangelization.
fn secondary_slot(rules: &CompiledRules, belief: BeliefId, religion: Option<&Religion>) -> bool {
    match rules.beliefs.get(belief.index()).map(|d| d.kind) {
        Some(BeliefKind::Founder) => religion.is_none_or(|r| r.founder_belief.is_none()),
        Some(BeliefKind::Enhancer) => religion.is_none_or(|r| r.enhancer.is_none()),
        Some(BeliefKind::Worship) => religion.is_none_or(|r| r.worship.is_none()),
        _ => false,
    }
}

fn choose_secondary(rules: &CompiledRules, rel: &mut Religion, belief: BeliefId) {
    match rules.belief(belief).kind {
        BeliefKind::Founder => rel.founder_belief = belief,
        BeliefKind::Enhancer => rel.enhancer = Some(belief),
        BeliefKind::Worship => rel.worship = Some(belief),
        _ => unreachable!("validated secondary belief"),
    }
}

pub fn can_earn_belief(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    apostle: UnitId,
) -> Result<ReligionId, &'static str> {
    let u = state.units().get(apostle).ok_or("unknown apostle")?;
    let def = rules.unit(u.kind);
    if u.owner != actor
        || !def.flags.evangelize_belief
        || u.charges < def.charges
        || u.movement.is_zero()
    {
        return Err("evangelizing requires movement and all base spread charges");
    }
    if state.board().owner(u.plot) != Some(actor) {
        return Err("evangelizing requires home territory");
    }
    // The operation grants a belief to the player's founded religion,
    // independent of which religion this particular apostle spreads.
    let player = state.players().get(actor).ok_or("unknown player")?;
    let id = player.religion.ok_or("player has no founded religion")?;
    let rel = state.religions().get(id).ok_or("unknown religion")?;
    if rel.founder != actor || rel.belief_count() + player.religion_progress.unspent_beliefs >= 4 {
        return Err("all beliefs already earned");
    }
    Ok(id)
}

fn validate_choice(
    rules: &CompiledRules,
    state: &GameState,
    id: ReligionId,
    belief: BeliefId,
) -> Result<ReligionId, &'static str> {
    let rel = state.religions().get(id).ok_or("unknown religion")?;
    let allowed = if rel.follower_belief.is_none() {
        rules
            .beliefs
            .get(belief.index())
            .is_some_and(|d| d.kind == BeliefKind::Follower)
    } else {
        secondary_slot(rules, belief, Some(rel))
    };
    if !allowed || belief_claimed(state, belief) {
        return Err("requires an unclaimed belief in an open class");
    }
    Ok(id)
}

pub fn can_add_belief(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    belief: BeliefId,
) -> Result<ReligionId, &'static str> {
    let player = state.players().get(actor).ok_or("unknown player")?;
    if player.religion_progress.unspent_beliefs == 0 {
        return Err("no belief available");
    }
    validate_choice(
        rules,
        state,
        player.religion.ok_or("define a religion first")?,
        belief,
    )
}

pub fn can_evangelize(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    apostle: UnitId,
    belief: BeliefId,
) -> Result<ReligionId, &'static str> {
    let id = can_earn_belief(rules, state, actor, apostle)?;
    validate_choice(rules, state, id, belief)
}

pub(crate) fn earn_belief(world: &mut WorldMut<'_>, actor: PlayerId, apostle: UnitId) {
    let mut progress = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .religion_progress;
    progress.unspent_beliefs += 1;
    world
        .player_mut(actor)
        .unwrap()
        .set_religion_progress(progress);
    world.delay_unit_death(apostle);
}

pub(crate) fn add_belief(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    id: ReligionId,
    belief: BeliefId,
) {
    let rel = world.state().religions().get(id).unwrap();
    let founder = rel.founder;
    let mut progress = world
        .state()
        .players()
        .get(founder)
        .unwrap()
        .religion_progress;
    let earned = rel.belief_count() + progress.unspent_beliefs;
    progress.unspent_beliefs -= 1;
    world
        .player_mut(founder)
        .unwrap()
        .set_religion_progress(progress);
    world.edit_religion(id, |rel| {
        if rules.belief(belief).kind == BeliefKind::Follower {
            rel.follower_belief = belief;
        } else {
            choose_secondary(rules, rel, belief);
        }
    });
    // The moment dispatcher checks earned slots when a belief is attached.
    // Two apostles may retire before either choice is made.
    let key = crate::state::MomentKey::MaxBeliefs;
    if earned >= 4 && world.remember_moment(founder, key) {
        let world_first = !world
            .state()
            .history()
            .iter()
            .any(|&(other, k)| other != founder && k == key)
            && !world
                .state()
                .religions()
                .iter()
                .any(|(other, r)| other != id && r.belief_count() == 4);
        super::ages::record_with_rules(
            rules,
            world,
            founder,
            super::ages::Moment::CompleteBeliefs { world_first },
        );
    }
    refresh_cities(
        world,
        None,
        crate::state::reports::CityReligionChange::Religion(Some(id)),
    );
}

pub fn can_found_religion(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    prophet_id: UnitId,
    founder_belief: BeliefId,
    follower_belief: BeliefId,
) -> Result<CityId, &'static str> {
    let city = founding_site(rules, state, actor, prophet_id)?;
    if belief_claimed(state, founder_belief) || belief_claimed(state, follower_belief) {
        return Err("belief already taken");
    }
    if !secondary_slot(rules, founder_belief, None)
        || !rules
            .beliefs
            .get(follower_belief.index())
            .is_some_and(|d| d.kind == BeliefKind::Follower)
    {
        return Err("invalid belief categories");
    }
    Ok(city)
}

/// The Prophet may offer a founding choice only at its current location.
pub fn founding_site(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    prophet_id: UnitId,
) -> Result<CityId, &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    if p.pantheon.is_none() {
        return Err("must found a pantheon first");
    }
    if p.religion.is_some() || p.religion_progress.unspent_beliefs > 0 {
        return Err("religion already founded");
    }
    let u = state.units().get(prophet_id).ok_or("unknown unit")?;
    if u.owner != actor
        || u.movement.is_zero()
        || u.hp <= 0
        || !rules.unit(u.kind).flags.can_found_religion
    {
        return Err("unit cannot found religion");
    }
    if crate::movement::orders::crowded_on_board(rules, state, u) {
        return Err("founding site exceeds the unit limit");
    }
    // A qualifying site elsewhere in the city does not authorize this plot.
    let city_id = state
        .board()
        .city_owner(u.plot)
        .ok_or("must be inside own city with a Holy Site")?;
    let city = state.cities().get(city_id).ok_or("unknown city")?;
    if city.owner != actor {
        return Err("must be in own city");
    }
    let district = state
        .board()
        .district(u.plot)
        .and_then(|id| state.districts().get(id));
    let site = district.is_some_and(|d| {
        d.city == city_id
            && d.completed
            && !d.pillaged
            && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
    });
    let wonder = state.board().wonder(u.plot).is_some_and(|kind| {
        let ctx = EvalContext::for_city(actor, city_id);
        rules
            .modifiers
            .flags(p.leader, c6_rules::RuleFlag::ProphetSite)
            .any(|m| {
                m.source == c6_rules::ModifierSource::Wonder(kind)
                    && modifiers::active(rules, state, &ctx, m)
            })
    });
    if !site && !wonder {
        return Err("prophet must stand on a completed intact founding site");
    }
    Ok(city_id)
}

fn has_holy_site(rules: &CompiledRules, state: &GameState, city_id: CityId) -> bool {
    let Some(city) = state.cities().get(city_id) else {
        return false;
    };
    city.districts.iter().any(|&id| {
        state.districts().get(id).is_some_and(|d| {
            d.completed && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
        })
    }) || modifiers::has_flag(
        rules,
        state,
        c6_rules::RuleFlag::ProphetSite,
        &EvalContext::for_city(city.owner, city_id),
    )
}

pub fn apply_found_religion(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    prophet_id: UnitId,
    holy_city: CityId,
    founder_belief: BeliefId,
    follower_belief: BeliefId,
) -> ReligionId {
    found(
        c6_rules::stock_rules().0,
        world,
        actor,
        prophet_id,
        holy_city,
        world
            .state()
            .default_religion()
            .expect("no available named religion"),
        [founder_belief, follower_belief],
    )
}

pub(crate) fn found(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    prophet_id: UnitId,
    holy_city: CityId,
    identity: c6_rules::ReligionIdentity,
    [founder_belief, follower_belief]: [BeliefId; 2],
) -> ReligionId {
    activate_prophet(rules, world, actor, prophet_id, holy_city);
    let id = define_religion(rules, world, actor, identity, Some(holy_city));
    add_belief(rules, world, id, follower_belief);
    add_belief(rules, world, id, founder_belief);
    id
}

pub(crate) fn activate_prophet(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    prophet_id: UnitId,
    holy_city: CityId,
) {
    let mut progress = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .religion_progress;
    progress.holy_plot = world.state().cities().get(holy_city).map(|c| c.plot);
    world
        .player_mut(actor)
        .unwrap()
        .set_religion_progress(progress);
    super::great_people::activated(rules, world, prophet_id);
    super::great_people::finish_activation(rules, world, prophet_id, true);
    progress.prophet = world.state().great_people().individual(prophet_id);
    progress.unspent_beliefs = 2;
    world
        .player_mut(actor)
        .unwrap()
        .set_religion_progress(progress);
}

pub fn can_define_religion(s: &GameState, actor: PlayerId) -> bool {
    s.players()
        .get(actor)
        .is_some_and(|p| p.religion.is_none() && p.religion_progress.unspent_beliefs > 0)
}

pub(crate) fn define_religion(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    identity: c6_rules::ReligionIdentity,
    // The combined operation already checked this site. A later definition
    // must test all cities again, even a new settlement at the same plot.
    checked_site: Option<CityId>,
) -> ReligionId {
    let holy_city = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .religion_progress
        .holy_plot
        .and_then(|plot| world.state().city_at_plot(plot))
        .map_or(CityId::NONE, |(id, _)| id);
    let religion = Religion {
        id: ReligionId::NONE,
        founder: actor,
        holy_city,
        founder_belief: BeliefId::NONE,
        follower_belief: BeliefId::NONE,
        worship: None,
        enhancer: None,
    };
    let id = world.register_religion_with_identity(religion, identity);
    // Game::FoundReligion converts in local slot order before publishing
    // OnReligionFounded. Conversion moments and boosts can fire in the loop.
    let cities = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .cities_in_slot_order()
        .collect::<Vec<_>>();
    for city in cities {
        if Some(city) == checked_site || has_holy_site(rules, world.state(), city) {
            benefits::change(rules, world, city, |c| c.apply_founding_pressure(id));
        }
    }
    super::ages::record_with_rules(rules, world, actor, super::ages::Moment::Religion);
    gossip::notify(world, Gossip::ReligionFounded(id), actor, None);
    crate::diplomacy::opinion::religion_founded(world, actor);
    if let Some(b) = &rules.boosts {
        super::boost_civic(rules, world, actor, b.religion);
    }
    id
}

pub fn can_spread_religion(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit_id: UnitId,
) -> Result<(CityId, ReligionId), &'static str> {
    spread_target(rules, state, actor, unit_id, false)
}

pub fn can_launch_inquisition(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    id: UnitId,
) -> bool {
    inquisition_cost(rules, state, actor, id).is_ok()
}

/// Charges consumed by Launch Inquisition. Spending all charges retires the Apostle.
pub fn inquisition_cost(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    id: UnitId,
) -> Result<u8, &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    let u = state.units().get(id).ok_or("unknown apostle")?;
    let def = rules.unit(u.kind);
    if u.owner != actor
        || !def.flags.launch_inquisition
        || u.movement.is_zero()
        || state.board().owner(u.plot) != Some(actor)
        || p.religion.is_none()
        || p.launched_inquisition
    {
        return Err("cannot launch inquisition");
    }
    let cost = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        Channel::InquisitionCharges,
        &EvalContext::for_player(actor),
    ) as u8;
    if cost == 0 && u.charges < def.charges {
        return Err("apostle needs full base charges");
    }
    Ok(if cost == 0 { u.charges } else { cost })
}

pub(crate) fn spread_target(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit_id: UnitId,
    purge: bool,
) -> Result<(CityId, ReligionId), &'static str> {
    let u = state.units().get(unit_id).ok_or("unknown unit")?;
    let flags = rules.unit(u.kind).flags;
    if u.owner != actor
        || !(if purge {
            flags.requires_inquisition
        } else {
            flags.can_spread_religion
        })
    {
        return Err("unit cannot spread religion");
    }
    if u.charges == 0 || u.movement.is_zero() {
        return Err("unit has no spread charges or movement");
    }
    let rel = u
        .religion
        .filter(|&id| state.religions().get(id).is_some())
        .ok_or("no religion associated with unit")?;
    let geom = state.board().geometry();
    let target = std::iter::once(u.plot)
        .chain(
            geom.neighbors_raw(u.plot)
                .iter()
                .copied()
                .filter(|id| id.is_some()),
        )
        .find_map(|plot| {
            let (id, city) = state.city_at_plot(plot)?;
            (city.owner == actor || (!purge && plot != u.plot)).then_some(id)
        })
        .ok_or("no eligible city in range")?;
    Ok((target, rel))
}

/// Results displayed for Spread Religion and Remove Heresy. Followers
/// here count the spreading faith even if it fails to gain a majority.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpreadForecast {
    pub city: CityId,
    pub religion: ReligionId,
    pub followers: u16,
    pub majority: Option<ReligionId>,
    pub remove_heresy: bool,
    /// Actual pressure gained by this faith and lost by competing faiths.
    pub added_q8: i32,
    pub removed_q8: i64,
    /// Zero retires the unit immediately.
    pub charges_remaining: u8,
}

pub fn forecast_spread(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit_id: UnitId,
) -> Option<SpreadForecast> {
    let unit = state.units().get(unit_id)?;
    let remove_heresy = rules.unit(unit.kind).flags.requires_inquisition;
    let (id, religion) = spread_target(rules, state, actor, unit_id, remove_heresy).ok()?;
    let city = state.cities().get(id)?;
    if city.owner != actor
        && !state
            .players()
            .get(actor)?
            .visible
            .contains(city.plot.index())
    {
        return None;
    }
    let mut projected = city.clone();
    spread_effect(rules, state, unit, city, religion)(&mut projected);
    Some(SpreadForecast {
        city: id,
        religion,
        followers: projected.followers(religion),
        majority: projected.majority_religion(),
        remove_heresy,
        added_q8: projected.pressure_q8(religion) - city.pressure_q8(religion),
        removed_q8: city
            .faiths
            .iter()
            .filter(|entry| entry.religion != religion)
            .map(|entry| i64::from(entry.pressure_q8 - projected.pressure_q8(entry.religion)))
            .sum(),
        charges_remaining: unit.charges - 1,
    })
}

/// Damage is subtracted in whole pressure before the foreign-city
/// multiplier. Eviction and addition produce a single follower update.
fn spread_effect(
    rules: &CompiledRules,
    state: &GameState,
    unit: &crate::state::Unit,
    city: &crate::state::City,
    religion: ReligionId,
) -> impl FnOnce(&mut crate::state::City) + use<> {
    let extra = if unit.owner != city.owner {
        modifiers::unit_bonus(rules, state, unit, Channel::SpreadStrength)
    } else {
        0
    };
    let def = rules.unit(unit.kind);
    let pressure = (2 * i32::from(def.religious_strength)
        - i32::from(crate::state::Unit::MAX_HP - unit.hp))
    .max(0);
    let strength = (i64::from(pressure) * 256 * i64::from(100 + extra.max(0)) / 100) as i32;
    let remove = (i32::from(def.religion_evict_percent)
        + modifiers::unit_bonus(rules, state, unit, Channel::PressureRemoval))
    .clamp(0, 100);
    move |c| {
        c.remove_other_religions(religion, remove);
        c.add_pressure_q8(religion, strength);
    }
}

pub fn apply_spread_religion(
    world: &mut WorldMut<'_>,
    unit_id: UnitId,
    city_id: CityId,
    religion: ReligionId,
) {
    apply_spread(c6_rules::stock_rules().0, world, unit_id, city_id, religion);
}

pub fn apply_spread(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    unit_id: UnitId,
    city_id: CityId,
    religion: ReligionId,
) {
    let unit = world.state().units().get(unit_id).unwrap();
    let city = world.state().cities().get(city_id).unwrap();
    let owner = unit.owner;
    let gold = modifiers::unit_bonus(rules, world.state(), unit, Channel::ConversionGold);
    let spread = spread_effect(rules, world.state(), unit, city, religion);
    let population = i32::from(city.population);
    // The unit checks the pre-spread initiation flag and the final majority.
    // The city-change callback can award envoys and change patronage between
    // those two reads. Resolve the population reward with the new patron.
    let initiated = city.initiated(religion);
    benefits::attributed_change(rules, world, city_id, owner, spread);
    let initiated_now = !initiated
        && world
            .state()
            .cities()
            .get(city_id)
            .is_some_and(|c| c.majority_religion() == Some(religion));
    if initiated_now
        && world
            .state()
            .has_city_state_bonus(owner, c6_rules::CityState::Fez)
    {
        let science = world.state().game_speed().adjust(20 * population);
        super::instant_science(rules, world, owner, science * 100);
    }
    if initiated_now
        && gold > 0
        && let Some(mut player) = world.player_mut(owner)
    {
        *player.gold_mut() += i64::from(gold) * 100;
    }
    spend_charges(world, unit_id, 1);
}

/// Religious operations finish movement without changing heal eligibility.
/// Only an earlier move or attack prevents recovery at deactivation.
pub(crate) fn spend_charges(world: &mut WorldMut<'_>, id: UnitId, spent: u8) {
    if world.state().units().get(id).unwrap().charges <= spent {
        world.delay_unit_death(id);
    } else {
        crate::movement::orders::clear(world, id, true);
        world.edit_unit(id, |u| {
            u.charges -= spent;
            u.movement = MovementPoints::ZERO;
        });
    }
}

/// Spread the religion founded by `actor` from every city where it leads.
pub fn settle_passive_pressure(world: &mut WorldMut<'_>, actor: PlayerId) {
    settle_pressure(c6_rules::stock_rules().0, world, actor);
}

/// Every opposing living major must follow a religion founded by the team.
/// Different opponents may follow different team members’ religions.
pub fn evaluate_religious_victory(state: &GameState) -> Option<Victory> {
    if !state.victory_options().religion || state.religions().is_empty() {
        return None;
    }
    state
        .players()
        .iter()
        .filter(|(owner, p)| {
            p.alive
                && p.kind == PlayerKind::Major
                && state.team_representative(*owner) == Some(*owner)
        })
        .filter_map(|(owner, _)| team_result(state, owner))
        .min_by_key(|v| state.victory_priority(v.winner))
}

fn team_result(state: &GameState, owner: PlayerId) -> Option<Victory> {
    if !state.has_multiteam_requirements(owner) {
        return None;
    }
    let mut rivals = state
        .players()
        .iter()
        .filter(|(id, p)| p.alive && p.kind == PlayerKind::Major && !state.same_team(owner, *id))
        .peekable();
    rivals.peek()?;
    rivals
        .all(|(_, p)| {
            super::culture::majority_religion(state, p)
                .and_then(|id| state.religions().get(id))
                .is_some_and(|r| state.same_team(owner, r.founder))
        })
        .then_some(Victory {
            winner: owner,
            kind: VictoryKind::Religion,
            turn: state.turn(),
        })
}

/// Only the opposing major whose city changed religion invalidates this
/// comparison. An eliminated founder's religion still belongs to their team.
fn city_converted(world: &mut WorldMut<'_>, owner: PlayerId) {
    let s = world.state();
    if !s.victory_options().religion || s.victory().is_some() || s.pending_victory().is_some() {
        return;
    }
    let Some(p) = s
        .players()
        .get(owner)
        .filter(|p| p.alive && p.kind == PlayerKind::Major)
    else {
        return;
    };
    let Some(team) = super::culture::majority_religion(s, p)
        .and_then(|faith| s.religions().get(faith))
        .and_then(|r| s.team_representative(r.founder))
    else {
        return;
    };
    if !s.same_team(owner, team)
        && let Some(result) = team_result(s, team)
    {
        world.claim_victory(result);
    }
}
