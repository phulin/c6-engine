//! Research (Technologies & Civics), Eurekas/Inspirations (40% GS boosts),
//! Governments, Policy Slot loadouts, Religion, Culture/Tourism, and Great People.

pub mod ages;
pub mod archaeology;
pub mod boosts;
pub(crate) mod choices;
pub mod concerts;
pub mod culture;
pub(crate) mod experience;
pub mod government;
pub mod great_people;
pub(crate) use government::expire_policies;
pub use government::{
    can_adopt_government, policy_available, policy_unlock_cost, validate_policies,
};
pub mod parks;
pub mod religion;
pub mod research;
pub mod space;
pub mod works;

use crate::diplomacy::intelligence::gossip::{self, Gossip};
use c6_core::{CivicKind, PlayerId, TechKind};
use c6_rules::CompiledRules;
use c6_state::{GameState, WorldMut};

fn advance_era(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    era: c6_rules::Era,
) {
    if world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.era < era)
    {
        world.player_mut(actor).unwrap().set_era(era);
        crate::economy::routes::upgrade(rules, world, actor, era);
    }
}

/// Creation effects shared by trained, granted and upgraded units.
pub(crate) fn unit_created(r: &CompiledRules, w: &mut WorldMut<'_>, id: c6_core::UnitId) {
    let s = w.state();
    let u = s.units().get(id).unwrap();
    let levied = s.diplomacy().is_levied(id);
    if !levied && r.unit(u.kind).flags.free_promotion {
        experience::promote(r, w, id);
    }
    creation_effects(r, w, id, levied);
}

/// Ownership replacement restores the predecessor's experience and eligibility
/// after initialization. Never award another starting promotion on that path.
pub(crate) fn creation_effects(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: c6_core::UnitId,
    levied: bool,
) {
    let u = w.state().units().get(id).unwrap();
    let (owner, kind) = (u.owner, u.kind);
    if !levied {
        ages::military::created(r, w, owner, kind);
    }
    if let Some((wonder, t)) = r.unit(kind).wonder_training
        && w.state()
            .wonder_city(wonder)
            .and_then(|city| w.state().cities().get(city))
            .is_some_and(|c| c.owner == owner)
    {
        w.edit_unit_grants(id, |g| g.training.insert(t));
    }
    if r.unit(kind).flags.can_found_city
        && w.state()
            .players()
            .get(owner)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::Major)
    {
        gossip::notify(w, Gossip::Settler(kind), owner, None);
    }
    boosts::unit_created(r, w, owner, kind);
}

/// Called for newly constructed improvements, including rebuilds during
/// annexation. Ordinary repairs recheck boosts separately.
pub(crate) fn constructed_improvement(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    plot: c6_core::PlotId,
) {
    let b = w.state().board();
    if b.improvement(plot)
        .is_some_and(|kind| rules.improvement(kind).seaside_resort)
        && let Some(owner) = b.improvement_owner(plot)
    {
        gossip::notify(w, Gossip::Resort, owner, None);
    }
    ages::settlement::improvement(rules, w, plot);
    boosts::improvement(rules, w, plot, true);
}

#[inline]
pub fn can_research_tech(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    tech: TechKind,
) -> bool {
    let Some(p) = state.players().get(actor) else {
        return false;
    };
    rules.techs.get(tech.index()).is_some_and(|def| {
        (!p.has_tech(tech) || def.repeatable)
            && (def.era != c6_rules::Era::Future || state.research().is_some())
            && p.techs.is_superset(state.technology_node(def).prereqs)
    })
}

#[inline]
pub fn can_research_civic(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    civic: CivicKind,
) -> bool {
    let Some(p) = state.players().get(actor) else {
        return false;
    };
    rules.civics.get(civic.index()).is_some_and(|def| {
        (!p.has_civic(civic) || def.repeatable)
            && (def.era != c6_rules::Era::Future || state.research().is_some())
            && p.civics.is_superset(state.civic_node(def).prereqs)
    })
}

/// Era-scaled tech/civic cost in hundredths (-20% earlier era, +20% later era).
#[inline]
pub fn scaled_research_cost(
    base_cost: i32,
    item_era: c6_rules::Era,
    world_era: c6_rules::Era,
) -> i32 {
    research_cost_at_speed(
        base_cost,
        item_era,
        world_era,
        c6_rules::GameSpeed::Standard,
    )
}

/// Game::Techs and Game::Culture keep the fractional era price until after
/// applying game speed. Only the final result is truncated to whole points.
pub fn research_cost_at_speed(
    base_cost: i32,
    item_era: c6_rules::Era,
    world_era: c6_rules::Era,
    speed: c6_rules::GameSpeed,
) -> i32 {
    let mult = if item_era < world_era {
        80
    } else if item_era > world_era {
        120
    } else {
        100
    };
    let q8 = (i64::from(base_cost) * 256 * mult / 100) as i32;
    let adjusted = speed.adjust_q8(q8);
    if adjusted <= 0 {
        100
    } else {
        (adjusted >> 8) * 100
    }
}

fn technology_cost(s: &GameState, d: &c6_rules::TechDef) -> i32 {
    research_cost_at_speed(
        s.technology_node(d).cost,
        d.era,
        s.world_era(),
        s.game_speed(),
    )
}
pub(crate) fn civic_cost(s: &GameState, d: &c6_rules::CivicDef) -> i32 {
    research_cost_at_speed(s.civic_node(d).cost, d.era, s.world_era(), s.game_speed())
}

fn record_tech(p: &mut c6_state::world_mut::PlayerEdit<'_>, def: &c6_rules::TechDef) {
    if def.repeatable && p.has_tech(def.kind) {
        p.repeat_tech()
    }
    p.insert_tech(def.kind);
    p.set_diplomatic_victory_points(
        p.diplomatic_victory_points
            .saturating_add(def.victory_points),
    );
}
fn record_civic(
    r: &CompiledRules,
    p: &mut c6_state::world_mut::PlayerEdit<'_>,
    def: &c6_rules::CivicDef,
) {
    if def.repeatable && p.has_civic(def.kind) {
        p.repeat_civic()
    }
    p.insert_civic(def.kind);
    use c6_state::GovernmentReview;
    if p.government_review != GovernmentReview::Considered {
        let opens = r
            .governments
            .iter()
            .any(|g| g.prereq_civic == Some(def.kind));
        p.set_government_review(if opens {
            GovernmentReview::CivicUnlock
        } else {
            GovernmentReview::None
        });
    }
    p.set_last_policy_change(None);
    p.set_policy_unlocked_this_turn(true);
    p.set_envoys_available(p.envoys_available.saturating_add(def.envoy_grant as u16));
    p.set_trade_capacity(p.trade_capacity.saturating_add(def.trade_routes));
    p.set_governor_titles(p.governor_titles.saturating_add(def.governor_titles));
    p.set_diplomatic_victory_points(
        p.diplomatic_victory_points
            .saturating_add(def.victory_points),
    );
    p.set_diplomatic_favor(p.diplomatic_favor.saturating_add(def.favor));
}

/// Grant a 40% Eureka boost to `tech` if not yet boosted or completed.
pub fn boost_tech(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    tech: TechKind,
) -> bool {
    let def = rules.tech(tech);
    let Some(p) = world.state().players().get(actor) else {
        return false;
    };
    if !def.has_boost
        || p.kind == c6_state::PlayerKind::Barbarian
        || p.has_tech(tech)
        || p.tech_boosts.contains(tech.index())
    {
        return false;
    }
    let cost = technology_cost(world.state(), def);
    let extra = crate::modifiers::sum_i32(
        rules,
        world.state(),
        c6_rules::TargetKind::Player,
        c6_rules::Channel::EurekaPercent,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    let boost = boosts::amount(cost, rules.boost_percent, extra);
    let mut p = world.player_mut(actor).unwrap();
    p.tech_boosts_mut().insert(tech.index());
    let slot = &mut p.tech_progress_mut()[tech.index()];
    *slot = (*slot + boost).min(cost);
    let completed = *slot >= cost;
    if completed {
        record_tech(&mut p, def);
        p.set_district_discounts(None);
        if p.current_tech == Some(tech) {
            p.set_current_tech(None);
        }
        advance_era(rules, world, actor, def.era);
    }
    crate::diplomacy::quests::complete(rules, world, actor, c6_state::quests::Quest::Eureka(tech));
    if completed {
        crate::economy::district_cost::refresh_all(rules, world, actor);
        gossip::research(world, actor, def.era, Gossip::Technology(tech));
        ages::record_with_rules(rules, world, actor, ages::Moment::Technology(def.era));
        share_tech(world, actor, tech, cost);
        crate::traits::researched(rules, world, actor, tech);
        teammate_boosts(world, actor, |world, other| {
            boost_tech(rules, world, other, tech);
        });
        boosts::researched(rules, world, actor, tech);
    }
    ages::record_with_rules(rules, world, actor, ages::Moment::Eureka);
    true
}

/// Grant an Inspiration boost to `civic` if not yet boosted or completed.
pub fn boost_civic(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    civic: CivicKind,
) -> bool {
    let def = rules.civic(civic);
    let Some(p) = world.state().players().get(actor) else {
        return false;
    };
    if !def.has_boost
        || p.kind == c6_state::PlayerKind::Barbarian
        || p.has_civic(civic)
        || p.civic_boosts.contains(civic.index())
    {
        return false;
    }
    let cost = civic_cost(world.state(), def);
    let extra = crate::modifiers::sum_i32(
        rules,
        world.state(),
        c6_rules::TargetKind::Player,
        c6_rules::Channel::InspirationPercent,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    let percent = rules
        .boosts
        .as_ref()
        .map(|b| b.inspiration_override)
        .filter(|&(k, _)| k == civic)
        .map_or(rules.boost_percent, |(_, percent)| percent);
    let boost = boosts::amount(cost, percent, extra);
    let mut p = world.player_mut(actor).unwrap();
    p.civic_boosts_mut().insert(civic.index());
    let before = p.civic_progress[civic.index()];
    let progress = before.saturating_add(boost).min(cost);
    p.civic_progress_mut()[civic.index()] = progress;
    *p.lifetime_culture_mut() += i64::from((progress - before).max(0));
    if progress >= cost {
        record_civic(rules, &mut p, def);
        p.set_district_discounts(None);
        if p.current_civic == Some(civic) {
            p.set_current_civic(None);
        }
    }
    let completed = p.civics.contains(civic.index());
    if completed {
        advance_era(rules, world, actor, def.era);
    }
    crate::diplomacy::quests::complete(
        rules,
        world,
        actor,
        c6_state::quests::Quest::Inspiration(civic),
    );
    if progress > before {
        culture::refresh_departures(world, actor);
    }
    if completed {
        gossip::research(world, actor, def.era, Gossip::Civic(civic));
        ages::record_with_rules(rules, world, actor, ages::Moment::Civic(def.era));
        share_civic(world, actor, civic, cost);
        archaeology::reveal(rules, world, actor, civic);
        teammate_boosts(world, actor, |world, other| {
            boost_civic(rules, world, other, civic);
        });
        boosts::cultured(rules, world, actor, civic);
        crate::economy::district_cost::refresh_all(rules, world, actor);
        expire_policies(rules, world, actor);
        if def.enables_embassies {
            crate::diplomacy::missions::expire(world, actor);
        }
        if def.enforces_borders {
            crate::movement::borders::enforce(rules, world, actor);
        }
    }
    ages::record_with_rules(rules, world, actor, ages::Moment::Inspiration);
    true
}

/// Nalanda, tribal villages, wonders and Great People use the same research pool.
pub(crate) fn grant_random_technologies(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    n: u8,
    mut granted: impl FnMut(TechKind),
) {
    // XP2 builds one weighted list before the first award.
    let mut choices: Vec<_> = r
        .techs
        .iter()
        .filter(|d| {
            !w.state().players().get(actor).unwrap().has_tech(d.kind)
                && can_research_tech(r, w.state(), actor, d.kind)
        })
        .collect();
    choices.sort_unstable_by_key(|d| d.collection_index);
    for _ in 0..choices.len().min(usize::from(n)) {
        let i = w.gameplay_rng().draw_index(choices.len());
        let tech = choices.remove(i).kind;
        grant_technology(r, w, actor, tech);
        granted(tech);
    }
}

/// A free technology keeps any unrelated research selection and overflow.
pub(crate) fn grant_technology(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: TechKind,
) {
    let t = rules.tech(kind);
    let total = technology_cost(w.state(), t);
    let mut p = w.player_mut(owner).unwrap();
    let cost = total - p.tech_progress[t.kind.index()];
    let (old, overflow) = (p.current_tech, p.science_overflow);
    p.set_current_tech(Some(t.kind));
    p.set_science_overflow(0);
    credit_science(rules, w, owner, cost.max(1));
    let mut p = w.player_mut(owner).unwrap();
    p.set_current_tech(old.filter(|&k| k != t.kind));
    p.set_science_overflow(overflow);
}

/// Credit turn science to `actor`'s active tech. Returns `Some(completed_tech)`.
pub fn credit_science(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    science_hundredths: i32,
) -> Option<TechKind> {
    if science_hundredths <= 0 {
        return None;
    }
    let current = world.state().players().get(actor)?.current_tech;
    let Some(tech) = current else {
        if let Some(mut p) = world.player_mut(actor) {
            p.set_science_overflow(p.science_overflow.saturating_add(science_hundredths));
        }
        return None;
    };
    let def = rules.tech(tech);
    let cost = technology_cost(world.state(), def);
    let mut completed = false;
    if let Some(mut p) = world.player_mut(actor) {
        let gain = science_hundredths + std::mem::take(p.science_overflow_mut());
        let prog = &mut p.tech_progress_mut()[tech.index()];
        *prog = prog.saturating_add(gain);
        if *prog >= cost {
            let overflow = *prog - cost;
            *prog = if def.repeatable { 0 } else { cost };
            p.set_science_overflow(overflow);
            record_tech(&mut p, def);
            p.set_district_discounts(None);
            p.set_current_tech(None);
            completed = true;
        }
    }
    if completed {
        advance_era(rules, world, actor, def.era);
        gossip::research(world, actor, def.era, Gossip::Technology(tech));
        ages::record_with_rules(rules, world, actor, ages::Moment::Technology(def.era));
        share_tech(world, actor, tech, cost);
        crate::economy::district_cost::refresh_all(rules, world, actor);
        crate::traits::researched(rules, world, actor, tech);
        teammate_boosts(world, actor, |world, other| {
            boost_tech(rules, world, other, tech);
        });
        boosts::researched(rules, world, actor, tech);
        Some(tech)
    } else {
        None
    }
}

/// Credit turn culture to `actor`'s active civic. Returns `Some(completed_civic)`.
pub fn credit_culture(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    culture_hundredths: i32,
) -> Option<CivicKind> {
    if culture_hundredths < 0
        || (culture_hundredths == 0 && world.state().players().get(actor)?.culture_overflow == 0)
    {
        return None;
    }
    let current = world.state().players().get(actor)?.current_civic;
    let Some(civic) = current else {
        if let Some(mut p) = world.player_mut(actor) {
            p.set_culture_overflow(p.culture_overflow.saturating_add(culture_hundredths));
        }
        return None;
    };
    let def = rules.civic(civic);
    let cost = civic_cost(world.state(), def);
    let mut completed = false;
    if let Some(mut p) = world.player_mut(actor) {
        let gain = culture_hundredths.saturating_add(std::mem::take(p.culture_overflow_mut()));
        // Only the positive change to capped civic progress creates tourists.
        let remaining = (cost - p.civic_progress[civic.index()]).max(0);
        *p.lifetime_culture_mut() += i64::from(gain.min(remaining));
        let prog = &mut p.civic_progress_mut()[civic.index()];
        *prog = prog.saturating_add(gain);
        if *prog >= cost {
            let overflow = *prog - cost;
            *prog = if def.repeatable { 0 } else { cost };
            p.set_culture_overflow(overflow);
            record_civic(rules, &mut p, def);
            p.set_district_discounts(None);
            p.set_current_civic(None);

            completed = true;
        }
    }
    if completed {
        advance_era(rules, world, actor, def.era);
    }
    culture::refresh_departures(world, actor);
    if completed {
        gossip::research(world, actor, def.era, Gossip::Civic(civic));
        ages::record_with_rules(rules, world, actor, ages::Moment::Civic(def.era));
        share_civic(world, actor, civic, cost);
        archaeology::reveal(rules, world, actor, civic);
        teammate_boosts(world, actor, |world, other| {
            boost_civic(rules, world, other, civic);
        });
        boosts::cultured(rules, world, actor, civic);
        crate::economy::district_cost::refresh_all(rules, world, actor);
        expire_policies(rules, world, actor);
        if def.enables_embassies {
            crate::diplomacy::missions::expire(world, actor);
        }
        if def.enforces_borders {
            crate::movement::borders::enforce(rules, world, actor);
        }
        Some(civic)
    } else {
        None
    }
}

/// Unit, class and prerequisite validation for both the view and execution.
pub fn can_promote(
    rules: &CompiledRules,
    unit: &c6_state::Unit,
    promotion: c6_core::PromotionKind,
) -> bool {
    !unit.has_pending_operation() && can_promote_when_clear(rules, unit, promotion)
}

/// Tactical evaluates the candidates before clearing the pending operation.
pub fn can_promote_when_clear(
    rules: &CompiledRules,
    unit: &c6_state::Unit,
    promotion: c6_core::PromotionKind,
) -> bool {
    let class = rules.unit(unit.kind).promotion_class;
    !unit.movement.is_zero()
        && unit.can_promote()
        && class != c6_rules::UnitClass::GiantDeathRobot
        && unit
            .promotion_choices
            .is_none_or(|set| set.contains(&promotion))
        && choices::eligible(rules, class, &unit.promotions, promotion)
}

fn share_tech(world: &mut WorldMut<'_>, actor: PlayerId, tech: TechKind, cost: i32) {
    catch_up(
        world,
        actor,
        |p| p.has_tech(tech),
        |p| {
            // The stock setter assigns directly, including a fractional last point.
            p.tech_progress_mut()[tech.index()] = cost - 100;
        },
    );
}

fn share_civic(world: &mut WorldMut<'_>, actor: PlayerId, civic: CivicKind, cost: i32) {
    catch_up(
        world,
        actor,
        |p| p.has_civic(civic),
        |p| {
            let slot = &mut p.civic_progress_mut()[civic.index()];
            let delta = (cost - 100 - *slot).max(0);
            *slot = cost - 100;
            *p.lifetime_culture_mut() += i64::from(delta);
        },
    );
}

/// OnPlayerTechResearched / OnPlayerCivicCulturevated give minors a head
/// start, without awarding the discovery or changing their research queue.
fn catch_up(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    knows: impl Fn(&c6_state::Player) -> bool,
    apply: impl Fn(&mut c6_state::world_mut::PlayerEdit<'_>),
) {
    use c6_state::PlayerKind::*;
    let players = w.state().players();
    if !players.get(actor).is_some_and(|p| p.kind == Major) {
        return;
    }
    let mut living = 0usize;
    let mut completed = 0;
    for (_, p) in players.iter().filter(|(_, p)| p.alive && p.kind == Major) {
        living += 1;
        completed += usize::from(knows(p));
    }
    if completed < living.div_ceil(2).max(1) {
        return;
    }
    for i in 0..players.slot_count() {
        let id = PlayerId::new(i as u32);
        if w.state()
            .players()
            .get(id)
            .is_some_and(|p| matches!(p.kind, CityState | FreeCities) && !knows(p))
        {
            apply(&mut w.player_mut(id).unwrap());
        }
    }
}

/// A teammate completing the item triggers the ordinary boost, including
/// immediate completion, quest rewards and expiration of stale policies.
fn teammate_boosts(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    mut boost: impl FnMut(&mut WorldMut<'_>, PlayerId),
) {
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::new(i as u32);
        if id != actor
            && w.state().same_team(id, actor)
            && w.state().players().get(id).is_some_and(|p| p.alive)
        {
            boost(w, id)
        }
    }
}
