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
pub(crate) mod ranking;
pub mod religion;
pub mod research;
pub mod space;
pub mod works;

use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{GameState, income::CENT};
use c6_core::{CivicKind, PlayerId, TechKind};
use c6_core::{Precise, Q8};
use c6_rules::CompiledRules;

/// Player::Eras samples both trees once, after empire yields and before cities.
/// A discovery later in the turn counts for historic moments immediately but
/// only affects era-dependent effects and roads on the next activation.
pub fn activate_era(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(p) = world.state().players().get(actor) else {
        return;
    };
    // A converted clan founds in the world era. CalculateEra then samples
    // only completed research, even if this sends the player back to Ancient.
    let converted = p.clan_origin.is_some();
    let era = rules
        .techs
        .iter()
        .filter(|t| (converted || t.era > p.era) && p.has_tech(t.kind))
        .map(|t| t.era)
        .chain(
            rules
                .civics
                .iter()
                .filter(|c| (converted || c.era > p.era) && p.has_civic(c.kind))
                .map(|c| c.era),
        )
        .max()
        .unwrap_or(if converted {
            c6_rules::Era::Ancient
        } else {
            p.era
        });
    if era != p.era {
        let old = p.era;
        world.player_mut(actor).unwrap().set_era(era);
        gossip::era_changed(world, actor, Some(old), era);
        crate::economy::routes::upgrade(rules, world, actor, era);
    }
}

/// XP2 NameUnit compares the one-based level against
/// UNIT_EXPERIENCE_LEVEL_FOR_CUSTOM_NAME (2). Direct grants do not
/// increase it. No immediately named unit types occur in stock Duel.
pub fn can_name_unit(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    id: c6_core::UnitId,
) -> bool {
    let Some(u) = s.units().get(id).filter(|u| u.owner == actor) else {
        return false;
    };
    let def = r.unit(u.kind);
    s.unit_name(id).is_none()
        && (def.promotion_class == c6_rules::UnitClass::RockBand
            || (def.is_combat() || def.promotion_class == c6_rules::UnitClass::Monk)
                && u.level >= 2)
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
    crate::traits::grant_researched_promotions(r, w, id);
    if !levied {
        ages::military::created(r, w, owner, kind);
    }
    if let Some((wonder, t)) = r.unit(kind).wonder_training
        && w.state()
            .operating_wonder_city(wonder)
            .and_then(|city| w.state().cities().get(city))
            .is_some_and(|c| c.owner == owner)
    {
        w.edit_unit_grants(id, |g| g.training.insert(t));
    }
    if r.unit(kind).flags.can_found_city
        && w.state()
            .players()
            .get(owner)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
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
    improvement_signal(rules, w, plot, false);
}

/// Only the historic moment dispatcher filters out city transfers.
/// The resort gossip uses the plot owner, and research sees the rebuilt
/// improvement before the previous pillage flag is restored.
pub(crate) fn improvement_signal(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    plot: c6_core::PlotId,
    city_transfer: bool,
) {
    let b = w.state().board();
    if b.improvement(plot)
        .is_some_and(|kind| rules.improvement(kind).seaside_resort)
        && let Some(owner) = b.owner(plot)
    {
        gossip::plot_created(w, Gossip::Resort, owner, plot);
    }
    crate::economy::luxuries::monopolies::record(rules, w);
    crate::economy::luxuries::monopolies::opportunities::constructed(rules, w, plot);
    if !city_transfer {
        ages::settlement::improvement(rules, w, plot);
    }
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
    can_queue_tech(rules, state, p, tech, p.techs)
}

pub(crate) fn can_queue_tech(
    rules: &CompiledRules,
    state: &GameState,
    p: &crate::state::Player,
    tech: TechKind,
    known: c6_core::BitMask128,
) -> bool {
    rules.techs.get(tech.index()).is_some_and(|def| {
        let node = state.technology_node(def);
        (!p.has_tech(tech) || def.repeatable)
            && (def.era != c6_rules::Era::Future
                || state.research().is_some() && p.technology_revealed(tech, node))
            && known.is_superset(node.prereqs)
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
    can_queue_civic(rules, state, p, civic, p.civics)
}

pub(crate) fn can_queue_civic(
    rules: &CompiledRules,
    state: &GameState,
    p: &crate::state::Player,
    civic: CivicKind,
    known: c6_core::BitMask128,
) -> bool {
    rules.civics.get(civic.index()).is_some_and(|def| {
        let node = state.civic_node(def);
        (!p.has_civic(civic) || def.repeatable)
            && (def.era != c6_rules::Era::Future
                || state.research().is_some() && p.civic_revealed(civic, node))
            && known.is_superset(node.prereqs)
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

fn record_tech(p: &mut crate::state::world_mut::PlayerEdit<'_>, def: &c6_rules::TechDef) {
    if def.repeatable && p.has_tech(def.kind) {
        p.repeat_tech()
    }
    p.add_researched_tech(def.kind);
    p.change_diplomatic_victory_points(i32::from(def.victory_points));
}
fn record_civic(p: &mut crate::state::world_mut::PlayerEdit<'_>, def: &c6_rules::CivicDef) {
    if def.repeatable && p.has_civic(def.kind) {
        p.repeat_civic()
    }
    p.add_researched_civic(def.kind, def.governor_titles);
    civic_grants(p, def);
}

/// CivicModifiers also attach on direct SetCivic, without a discovery
/// report or any change to the recipient's research queue.
pub(crate) fn civic_grants(
    p: &mut crate::state::world_mut::PlayerEdit<'_>,
    def: &c6_rules::CivicDef,
) {
    p.set_envoys_available(p.envoys_available.saturating_add(def.envoy_grant as u16));
    p.set_trade_capacity(p.trade_capacity.saturating_add(def.trade_routes));
    p.change_diplomatic_victory_points(i32::from(def.victory_points));
    p.change_diplomatic_favor(def.favor);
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
        || p.kind == crate::state::PlayerKind::Barbarian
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
    world
        .player_mut(actor)
        .unwrap()
        .trigger_boost(c6_rules::boosts::Reward::Eureka(tech));
    crate::diplomacy::quests::complete(
        rules,
        world,
        actor,
        crate::state::quests::Quest::Eureka(tech),
    );
    ages::record_with_rules(rules, world, actor, ages::Moment::Eureka);
    let before = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .tech_progress_precise(tech.index());
    set_science(
        rules,
        world,
        actor,
        tech,
        before
            .saturating_add(i64::from(boost) * CENT)
            .min(i64::from(cost) * CENT),
        cost,
    );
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
        || p.kind == crate::state::PlayerKind::Barbarian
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
    world
        .player_mut(actor)
        .unwrap()
        .trigger_boost(c6_rules::boosts::Reward::Inspiration(civic));
    crate::diplomacy::quests::complete(
        rules,
        world,
        actor,
        crate::state::quests::Quest::Inspiration(civic),
    );
    ages::record_with_rules(rules, world, actor, ages::Moment::Inspiration);
    let before = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .civic_progress_precise(civic.index());
    set_culture(
        rules,
        world,
        actor,
        civic,
        before
            .saturating_add(i64::from(boost) * CENT)
            .min(i64::from(cost) * CENT),
        cost,
    );
    true
}

/// Nalanda, tribal villages, wonders and Great People use the same research pool.
pub(crate) fn grant_random_technologies(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    n: u8,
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
    }
}

/// A free technology keeps any unrelated research selection and overflow.
pub(crate) fn grant_technology(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: TechKind,
) {
    if !w.state().players().get(owner).unwrap().has_tech(kind) {
        let cost = technology_cost(w.state(), rules.tech(kind));
        set_science(rules, w, owner, kind, i64::from(cost) * CENT, cost);
    }
}

pub(crate) fn grant_civic(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: CivicKind,
) {
    if !w.state().players().get(owner).unwrap().has_civic(kind) {
        let cost = civic_cost(w.state(), rules.civic(kind));
        set_culture(rules, w, owner, kind, i64::from(cost) * CENT, cost);
    }
}

/// Opening yields draw down the previous overflow even on a zero-yield turn.
/// Instant rewards only replace the bank if they overshoot the current cost.
#[derive(Clone, Copy)]
enum Income {
    Opening(Precise),
    Instant(Precise),
}
impl Income {
    fn change(self, bank: i64) -> i64 {
        match self {
            Self::Opening(n) => n.0.saturating_add(bank),
            Self::Instant(n) => n.0,
        }
    }
}

pub fn credit_science(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    amount: i32,
) -> Option<TechKind> {
    science(r, w, id, Income::Opening(Precise::from_hundredths(amount)))
}

pub(crate) fn credit_science_q8(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    ticks: i64,
) -> Option<TechKind> {
    science(r, w, id, Income::Opening(Q8(ticks).precise()))
}

pub(crate) fn instant_science(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    amount: i32,
) -> Option<TechKind> {
    science(r, w, id, Income::Instant(Precise::from_hundredths(amount)))
}

fn science(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    income: Income,
) -> Option<TechKind> {
    let mut p = w.player_mut(id)?;
    let gain = income.change(p.science_overflow_precise());
    if matches!(income, Income::Opening(_)) {
        p.set_science_overflow(0);
    }
    let Some(tech) = p
        .current_tech
        .filter(|&k| !p.has_tech(k) || r.tech(k).repeatable)
    else {
        p.set_science_overflow_precise(p.science_overflow_precise().saturating_add(gain));
        return None;
    };
    let progress = p.tech_progress_precise(tech.index()).saturating_add(gain);
    let cost = technology_cost(w.state(), r.tech(tech));
    if progress > i64::from(cost) * CENT {
        w.player_mut(id)
            .unwrap()
            .set_science_overflow_precise(progress - i64::from(cost) * CENT);
    }
    set_science(r, w, id, tech, progress, cost)
}

fn set_science(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    tech: TechKind,
    progress: i64,
    cost: i32,
) -> Option<TechKind> {
    let mut p = world.player_mut(actor)?;
    p.set_tech_progress_precise(tech.index(), progress);
    if progress < i64::from(cost) * CENT {
        return None;
    }
    let def = rules.tech(tech);
    record_tech(&mut p, def);
    p.set_district_discounts(None);
    crate::movement::technology_updated(rules, world, actor);
    crate::economy::refresh_research_prices(rules, world, actor);
    crate::economy::district_cost::refresh_all(rules, world, actor);
    teammate_boosts(world, actor, |world, other| {
        boost_tech(rules, world, other, tech);
    });
    for resource in rules
        .resources
        .iter()
        .filter(|res| res.reveal_tech == Some(tech))
    {
        crate::visibility::reveal_resource(rules, world, actor, resource);
    }
    crate::economy::luxuries::monopolies::opportunities::researched(rules, world, actor, tech);
    gossip::research(world, actor, def.era, Gossip::Technology(tech));
    ages::record_with_rules(rules, world, actor, ages::Moment::Technology(def.era));
    share_tech(world, actor, tech, cost);
    crate::traits::researched(rules, world, actor, tech);
    boosts::researched(rules, world, actor, tech);
    world.player_mut(actor).unwrap().finish_tech(tech);
    Some(tech)
}

pub fn credit_culture(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    amount: i32,
) -> Option<CivicKind> {
    culture_income(r, w, id, Income::Opening(Precise::from_hundredths(amount)))
}

pub(crate) fn credit_culture_q8(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    ticks: i64,
) -> Option<CivicKind> {
    culture_income(r, w, id, Income::Opening(Q8(ticks).precise()))
}

pub(crate) fn instant_culture(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    amount: i32,
) -> Option<CivicKind> {
    culture_income(r, w, id, Income::Instant(Precise::from_hundredths(amount)))
}

pub(crate) fn instant_culture_q8(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    ticks: i64,
) -> Option<CivicKind> {
    culture_income(r, w, id, Income::Instant(Q8(ticks).precise()))
}

fn culture_income(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: PlayerId,
    income: Income,
) -> Option<CivicKind> {
    let mut p = w.player_mut(id)?;
    let gain = income.change(p.culture_overflow_precise());
    if matches!(income, Income::Opening(_)) {
        p.set_culture_overflow(0);
    }
    let Some(civic) = p
        .current_civic
        .filter(|&k| !p.has_civic(k) || r.civic(k).repeatable)
    else {
        p.set_culture_overflow_precise(p.culture_overflow_precise().saturating_add(gain));
        return None;
    };
    let progress = p.civic_progress_precise(civic.index()).saturating_add(gain);
    let cost = civic_cost(w.state(), r.civic(civic));
    if progress > i64::from(cost) * CENT {
        w.player_mut(id)
            .unwrap()
            .set_culture_overflow_precise(progress - i64::from(cost) * CENT);
    }
    set_culture(r, w, id, civic, progress, cost)
}

fn set_culture(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    civic: CivicKind,
    progress: i64,
    cost: i32,
) -> Option<CivicKind> {
    let mut p = world.player_mut(actor)?;
    let progress = progress.min(i64::from(cost) * CENT);
    let applied = progress.saturating_sub(p.civic_progress_precise(civic.index()));
    p.set_civic_progress_precise(civic.index(), progress);
    if applied > 0 {
        p.set_lifetime_culture_precise(p.lifetime_culture_precise() + applied);
    }
    let def = rules.civic(civic);
    if progress >= i64::from(cost) * CENT {
        record_civic(&mut p, def);
        p.set_district_discounts(None);
    }
    if applied > 0 {
        culture::refresh_departures(world, actor);
    }
    if progress < i64::from(cost) * CENT {
        return None;
    }
    crate::economy::refresh_research_prices(rules, world, actor);
    crate::economy::district_cost::refresh_all(rules, world, actor);
    teammate_boosts(world, actor, |world, other| {
        boost_civic(rules, world, other, civic);
    });
    gossip::research(world, actor, def.era, Gossip::Civic(civic));
    ages::record_with_rules(rules, world, actor, ages::Moment::Civic(def.era));
    share_civic(world, actor, civic, cost);
    archaeology::reveal(rules, world, actor, civic);
    if def.grants_random_agenda {
        crate::diplomacy::agendas::nationalism(rules, world, actor);
    }
    boosts::cultured(rules, world, actor, civic);
    if def.enables_embassies {
        crate::diplomacy::missions::expire(world, actor);
    }
    if def.enforces_borders {
        crate::movement::borders::enforce(rules, world, actor);
    }
    // The last returning discovery determines ConsiderGovernmentChange,
    // even if a nested Inspiration unlocked a government in the meantime.
    let mut p = world.player_mut(actor).unwrap();
    p.finish_civic(civic);
    use crate::state::GovernmentReview;
    if p.government_review != GovernmentReview::Considered {
        let opens = rules
            .governments
            .iter()
            .any(|g| g.prereq_civic == Some(def.kind));
        p.set_government_review(if opens {
            GovernmentReview::CivicUnlock
        } else {
            GovernmentReview::None
        });
    }
    // A completion waives the price but leaves the last actual swap intact.
    p.set_policy_unlocked_this_turn(true);
    Some(civic)
}

/// Unit, class and prerequisite validation for both the view and execution.
pub fn can_promote(
    rules: &CompiledRules,
    unit: &crate::state::Unit,
    promotion: c6_core::PromotionKind,
) -> bool {
    !unit.has_pending_operation() && can_promote_when_clear(rules, unit, promotion)
}

/// Tactical evaluates the candidates before clearing the pending operation.
pub fn can_promote_when_clear(
    rules: &CompiledRules,
    unit: &crate::state::Unit,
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

fn assign_progress<K: Copy + Eq>(entries: &mut Vec<(K, i64)>, kind: K, amount: i64) -> i64 {
    if let Some((_, previous)) = entries.iter_mut().find(|(k, _)| *k == kind) {
        (amount - std::mem::replace(previous, amount)).max(0)
    } else {
        entries.push((kind, amount));
        amount
    }
}

fn share_tech(world: &mut WorldMut<'_>, actor: PlayerId, tech: TechKind, cost: i32) {
    catch_up(
        world,
        actor,
        |p| p.has_tech(tech),
        |pending| {
            assign_progress(
                &mut pending.technologies,
                tech,
                i64::from(cost - 100) * CENT,
            );
        },
        |p| {
            // The stock setter assigns directly, including a fractional last point.
            p.set_tech_progress_precise(tech.index(), i64::from(cost - 100) * CENT);
        },
    );
}

fn share_civic(world: &mut WorldMut<'_>, actor: PlayerId, civic: CivicKind, cost: i32) {
    catch_up(
        world,
        actor,
        |p| p.has_civic(civic),
        |pending| {
            pending.lifetime_culture +=
                assign_progress(&mut pending.civics, civic, i64::from(cost - 100) * CENT);
        },
        |p| {
            let target = i64::from(cost - 100) * CENT;
            let delta = (target - p.civic_progress_precise(civic.index())).max(0);
            p.set_civic_progress_precise(civic.index(), target);
            p.set_lifetime_culture_precise(p.lifetime_culture_precise() + delta);
        },
    );
}

/// OnPlayerTechResearched / OnPlayerCivicCulturevated give minors a head
/// start, without awarding the discovery or changing their research queue.
fn catch_up(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    knows: impl Fn(&crate::state::Player) -> bool,
    dormant: impl FnOnce(&mut crate::state::game::FreeCityResearch),
    apply: impl Fn(&mut crate::state::world_mut::PlayerEdit<'_>),
) {
    use crate::state::PlayerKind::*;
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
    let slots = players.slot_count();
    if !players.iter().any(|(_, p)| p.kind == FreeCities) {
        w.edit_free_city_research(dormant);
    }
    for i in 0..slots {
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

/// SetTech and SetCivic refresh district prices and resolve team boosts
/// before the global research signal. Nested completions therefore count
/// for both players when the outer historic moment checks world priority.
fn teammate_boosts(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    mut boost: impl FnMut(&mut WorldMut<'_>, PlayerId),
) {
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::new(i as u32);
        if id != actor
            && w.state().same_team(id, actor)
            && w.state()
                .players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == crate::state::PlayerKind::Major)
        {
            boost(w, id)
        }
    }
}

#[cfg(test)]
mod duel;
