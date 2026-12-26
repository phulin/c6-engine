//! Religion & Pantheons: Pantheon founding (25 Faith), Great Prophet religion
//! founding, Missionary/Apostle spreading, passive pressure (radius 10), and
//! Religious Victory evaluation.

pub mod benefits;

use crate::modifiers::{self, EvalContext};
use c6_core::{BeliefId, CityId, MovementPoints, PlayerId, ReligionId, UnitId};
use c6_rules::{BeliefKind, Channel, CompiledRules, TargetKind, UnitClass};
use c6_state::{GameState, PlayerKind, Religion, Victory, VictoryKind, WorldMut};

pub const PANTHEON_FAITH_COST: i64 = 2500; // 25 Faith
pub const PASSIVE_PRESSURE_RADIUS: u32 = 10;

pub fn can_found_pantheon(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    belief: BeliefId,
) -> Result<(), &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    if p.pantheon.is_some() {
        return Err("pantheon already founded");
    }
    if p.faith < PANTHEON_FAITH_COST {
        return Err("need at least 25 faith for a pantheon");
    }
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
    if let Some(mut p) = world.player_mut(actor) {
        p.faith = p.faith.saturating_sub(PANTHEON_FAITH_COST);
    }
    world.claim_pantheon(actor, belief);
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

pub fn can_evangelize(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    apostle: UnitId,
    belief: BeliefId,
) -> Result<ReligionId, &'static str> {
    let u = state.units().get(apostle).ok_or("unknown apostle")?;
    if u.owner != actor
        || u.charges < 3
        || u.movement.is_zero()
        || rules.unit(u.kind).promotion_class != UnitClass::Apostle
    {
        return Err("evangelizing requires an apostle with movement and three charges");
    }
    let id = u.religion.ok_or("apostle has no religion")?;
    let rel = state.religions().get(id).ok_or("unknown religion")?;
    if rel.founder != actor || belief_claimed(state, belief) {
        return Err("not the founder or belief already taken");
    }
    match rules.beliefs.get(belief.index()).map(|b| b.kind) {
        Some(BeliefKind::Enhancer) if rel.enhancer.is_none() => Ok(id),
        Some(BeliefKind::Worship) if rel.worship.is_none() => Ok(id),
        _ => Err("requires an open enhancer or worship slot"),
    }
}

pub(crate) fn evangelize(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    id: ReligionId,
    apostle: UnitId,
    belief: BeliefId,
) {
    world.remove_unit(apostle);
    world.edit_religion(id, |rel| {
        if rules.belief(belief).kind == BeliefKind::Worship {
            rel.worship = Some(belief)
        } else {
            rel.enhancer = Some(belief)
        }
    });
}

pub fn can_found_religion(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    prophet_id: UnitId,
    founder_belief: BeliefId,
    follower_belief: BeliefId,
) -> Result<CityId, &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    if p.pantheon.is_none() {
        return Err("must found a pantheon first");
    }
    if p.religion.is_some() {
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
    if belief_claimed(state, founder_belief) || belief_claimed(state, follower_belief) {
        return Err("belief already taken");
    }
    if !rules
        .beliefs
        .get(founder_belief.index())
        .is_some_and(|d| d.kind == BeliefKind::Founder)
        || !rules
            .beliefs
            .get(follower_belief.index())
            .is_some_and(|d| d.kind == BeliefKind::Follower)
    {
        return Err("invalid belief categories");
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
    let def = rules.unit(u.kind);
    if state.units().iter().any(|(id, other)| {
        let od = rules.unit(other.kind);
        id != prophet_id
            && other.plot == u.plot
            && !state.is_at_war(actor, other.owner)
            && od.layer_mask() == def.layer_mask()
            && (other.owner != actor || od.stack_bit() == def.stack_bit())
            && state.flight(id).is_none()
    }) {
        return Err("founding site exceeds the unit limit");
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
        founder_belief,
        follower_belief,
    )
}

pub(crate) fn found(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    prophet_id: UnitId,
    holy_city: CityId,
    founder_belief: BeliefId,
    follower_belief: BeliefId,
) -> ReligionId {
    super::ages::record_with_rules(rules, world, actor, super::ages::Moment::Religion);
    world.remove_unit(prophet_id);
    let id = world.insert_religion(Religion {
        id: ReligionId::NONE,
        founder: actor,
        holy_city,
        founder_belief,
        follower_belief,
        worship: None,
        enhancer: None,
    });
    // Founding applies to every qualifying city owned by the founder.
    for i in 0..world
        .state()
        .players()
        .get(actor)
        .map_or(0, |p| p.cities.len())
    {
        let city = world.state().players().get(actor).unwrap().cities[i];
        if city != holy_city && has_holy_site(rules, world.state(), city) {
            world.edit_city(city, |c| c.found_religion(id));
        }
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

pub(crate) fn inquisition_cost(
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
    Ok(if cost < u.charges { cost } else { 0 })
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
        .or_else(|| state.players().get(actor).and_then(|p| p.religion))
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
    let extra = if unit.owner != city.owner {
        modifiers::unit_bonus(rules, world.state(), unit, Channel::SpreadStrength)
    } else {
        0
    };
    let def = rules.unit(unit.kind);
    let pressure = (2 * i32::from(def.religious_strength)
        - i32::from(c6_state::Unit::MAX_HP - unit.hp))
    .max(0);
    let strength = (i64::from(pressure) * 256 * i64::from(100 + extra.max(0)) / 100) as i32;
    let owner = unit.owner;
    let first = !city.initiated(religion);
    let gold = modifiers::unit_bonus(rules, world.state(), unit, Channel::ConversionGold);
    let remove = (i32::from(def.religion_evict_percent)
        + modifiers::unit_bonus(rules, world.state(), unit, Channel::PressureRemoval))
    .clamp(0, 100);
    world.edit_city(city_id, |c| {
        c.remove_other_religions(religion, remove);
        c.add_pressure_q8(religion, strength);
    });
    let converted = benefits::check_conversion(rules, world, city_id);
    if first && converted == Some(religion) {
        if gold > 0 {
            world.player_mut(owner).unwrap().gold += i64::from(gold) * 100;
        }
        super::ages::record_with_rules(rules, world, owner, super::ages::Moment::Conversion);
    }
    let mut remove = false;
    world.edit_unit(unit_id, |u| {
        u.charges = u.charges.saturating_sub(1);
        u.movement = MovementPoints::ZERO;
        u.acted_this_turn = true;
        if u.charges == 0 {
            remove = true;
        }
    });
    if remove {
        world.remove_unit(unit_id);
    }
}

/// Passive religious pressure spread from cities owned by `actor` (radius 10).
pub fn settle_passive_pressure(world: &mut WorldMut<'_>, actor: PlayerId) {
    settle_pressure(c6_rules::stock_rules().0, world, actor);
}

pub fn settle_pressure(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let sources: Vec<_> = world
        .state()
        .players()
        .get(actor)
        .into_iter()
        .flat_map(|p| p.cities.iter())
        .filter_map(|&cid| {
            let c = world.state().cities().get(cid)?;
            let rel = c.majority_religion()?;
            let is_holy = world
                .state()
                .religions()
                .get(rel)
                .is_some_and(|r| r.holy_city == cid);
            let ctx = EvalContext::for_city(actor, cid);
            let range = modifiers::sum_i32(
                rules,
                world.state(),
                TargetKind::City,
                Channel::PressureRange,
                &ctx,
            );
            let pct = modifiers::sum_i32(
                rules,
                world.state(),
                TargetKind::City,
                Channel::PressurePercent,
                &ctx,
            );
            let base = if is_holy { 4 } else { 1 };
            // Carry fractional pressure over a deterministic four-turn cycle.
            let rate = base * (100 + pct).max(0);
            let turn = (world.state().turn() % 100) as i32;
            let amount = (turn + 1) * rate / 100 - turn * rate / 100;
            Some((
                c.plot,
                rel,
                PASSIVE_PRESSURE_RADIUS.saturating_add_signed(range),
                amount,
            ))
        })
        .collect();

    if sources.is_empty() {
        return;
    }

    let targets: Vec<(CityId, c6_core::PlotId)> = world
        .state()
        .cities()
        .iter()
        .map(|(id, c)| (id, c.plot))
        .collect();

    let mut deltas = Vec::new();
    {
        let geom = world.state().board().geometry();
        for &(src_plot, rel, range, amount) in &sources {
            for &(tid, tplot) in &targets {
                let d = geom.distance(src_plot, tplot);
                if d > 0 && d <= range {
                    deltas.push((tid, rel, amount));
                }
            }
        }
    }
    for (cid, rel, amount) in deltas {
        world.edit_city(cid, |c| c.add_religion_pressure(rel, amount));
        benefits::check_conversion(rules, world, cid);
    }
}

/// Religious Victory: a founded religion is the majority religion in strictly >50% of
/// cities of EVERY living major civilization.
pub fn evaluate_religious_victory(state: &GameState) -> Option<Victory> {
    if state.religions().is_empty() {
        return None;
    }
    let living_majors: Vec<PlayerId> = state
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major && !p.cities.is_empty())
        .map(|(id, _)| id)
        .collect();
    if living_majors.len() < 2 {
        return None;
    }
    for (rid, rel) in state.religions().iter() {
        if !state.players().get(rel.founder).is_some_and(|p| p.alive) {
            continue;
        }
        let all_converted = living_majors.iter().all(|&pid| {
            let p = state.players().get(pid).unwrap();
            let following = p
                .cities
                .iter()
                .filter(|&&cid| {
                    state.cities().get(cid).and_then(|c| c.majority_religion()) == Some(rid)
                })
                .count();
            following * 2 > p.cities.len()
        });
        if all_converted {
            return Some(Victory {
                winner: rel.founder,
                kind: VictoryKind::Religion,
                turn: state.turn(),
            });
        }
    }
    None
}
