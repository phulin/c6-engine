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
pub fn activate_era(world: &mut WorldMut<'_>, actor: PlayerId) {
    let rules = world.rules();
    let Some(p) = world.state().players().get(actor) else {
        return;
    };
    let era = rules
        .techs
        .iter()
        .filter(|t| p.has_tech(t.kind))
        .map(|t| t.era)
        .chain(
            rules
                .civics
                .iter()
                .filter(|c| p.has_civic(c.kind))
                .map(|c| c.era),
        )
        .max()
        .unwrap_or(c6_rules::Era::Ancient);
    if era != p.era {
        world.set_era(actor, era);
        crate::economy::routes::upgrade(world, actor, era);
    }
}

/// Creation effects shared by trained, granted and upgraded units.
pub(crate) fn unit_created(w: &mut WorldMut<'_>, id: c6_core::UnitId) {
    let s = w.state();
    let u = s.units().get(id).unwrap();
    let levied = s.diplomacy().is_levied(id);
    if !levied && w.rules().unit(u.kind).flags.free_promotion {
        experience::promote(w, id);
    }
    creation_effects(w, id, levied);
}

/// Ownership replacement restores the predecessor's experience and eligibility
/// after initialization. Never award another starting promotion on that path.
pub(crate) fn creation_effects(w: &mut WorldMut<'_>, id: c6_core::UnitId, levied: bool) {
    let r = w.rules();
    let u = w.state().units().get(id).unwrap();
    let (owner, kind) = (u.owner, u.kind);
    crate::traits::grant_researched_promotions(w, id);
    if !levied {
        ages::military::created(w, owner, kind);
    }
    if let Some((wonder, t)) = r.unit(kind).wonder_training
        && w.state()
            .operating_wonder_city(wonder)
            .and_then(|city| w.state().cities().get(city))
            .is_some_and(|c| c.owner == owner)
    {
        w.add_unit_training(id, t);
    }
    if r.unit(kind).flags.can_found_city
        && w.state()
            .players()
            .get(owner)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
    {
        gossip::notify(w, Gossip::Settler(kind), owner, None);
    }
    boosts::unit_created(w, owner, kind);
}

/// Called for newly constructed improvements, including rebuilds during
/// annexation. Ordinary repairs recheck boosts separately.
pub(crate) fn constructed_improvement(w: &mut WorldMut<'_>, plot: c6_core::PlotId) {
    improvement_signal(w, plot, false);
}

/// Only the historic moment dispatcher filters out city transfers.
/// The resort gossip uses the plot owner, and research sees the rebuilt
/// improvement before the previous pillage flag is restored.
pub(crate) fn improvement_signal(w: &mut WorldMut<'_>, plot: c6_core::PlotId, city_transfer: bool) {
    let rules = w.rules();
    let b = w.state().board();
    if b.improvement(plot)
        .is_some_and(|kind| rules.improvement(kind).seaside_resort)
        && let Some(owner) = b.owner(plot)
    {
        gossip::notify(w, Gossip::Resort, owner, None);
    }
    crate::economy::luxuries::monopolies::record(w);
    if !city_transfer {
        ages::settlement::improvement(w, plot);
    }
    boosts::improvement(w, plot, true);
}

#[inline]
pub fn can_research_tech(state: &GameState, actor: PlayerId, tech: TechKind) -> bool {
    let Some(p) = state.players().get(actor) else {
        return false;
    };
    let rules = state.rules();
    rules.techs.get(tech.index()).is_some_and(|def| {
        let node = state.technology_node(def);
        (!p.has_tech(tech) || def.repeatable)
            && (def.era != c6_rules::Era::Future
                || state.research().is_some() && p.technology_revealed(tech, node))
            && p.techs.is_superset(node.prereqs)
    })
}

#[inline]
pub fn can_research_civic(state: &GameState, actor: PlayerId, civic: CivicKind) -> bool {
    let Some(p) = state.players().get(actor) else {
        return false;
    };
    let rules = state.rules();
    rules.civics.get(civic.index()).is_some_and(|def| {
        let node = state.civic_node(def);
        (!p.has_civic(civic) || def.repeatable)
            && (def.era != c6_rules::Era::Future
                || state.research().is_some() && p.civic_revealed(civic, node))
            && p.civics.is_superset(node.prereqs)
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

pub(crate) fn record_tech(p: &mut crate::state::Player, def: &c6_rules::TechDef) {
    if def.repeatable && p.has_tech(def.kind) {
        p.repeated_techs += 1
    }
    p.add_researched_tech(def.kind);
    p.change_diplomatic_victory_points(i32::from(def.victory_points));
}
pub(crate) fn record_civic(p: &mut crate::state::Player, def: &c6_rules::CivicDef) {
    if def.repeatable && p.has_civic(def.kind) {
        p.repeated_civics += 1
    }
    p.add_researched_civic(def.kind, def.governor_titles);
    civic_grants(p, def);
}

/// CivicModifiers also attach on direct SetCivic, without a discovery
/// report or any change to the recipient's research queue.
pub(crate) fn civic_grants(p: &mut crate::state::Player, def: &c6_rules::CivicDef) {
    p.set_envoys_available(p.envoys_available.saturating_add(def.envoy_grant as u16));
    p.trade_capacity = p.trade_capacity.saturating_add(def.trade_routes);
    p.change_diplomatic_victory_points(i32::from(def.victory_points));
    p.change_diplomatic_favor(def.favor);
}

/// Grant a 40% Eureka boost to `tech` if not yet boosted or completed.
pub fn boost_tech(world: &mut WorldMut<'_>, actor: PlayerId, tech: TechKind) -> bool {
    let rules = world.rules();
    let def = rules.tech(tech);
    let Some(p) = world.state().players().get(actor) else {
        return false;
    };
    if p.kind == crate::state::PlayerKind::Barbarian
        || p.has_tech(tech)
        || p.tech_boosts.contains(tech.index())
    {
        return false;
    }
    world.trigger_boost(actor, c6_rules::boosts::Reward::Eureka(tech));
    if !def.has_boost {
        return true;
    }
    let cost = technology_cost(world.state(), def);
    let extra = crate::modifiers::Evaluation::for_player(world.state(), actor).sum_i32(
        c6_rules::TargetKind::Player,
        c6_rules::Channel::EurekaPercent,
    );
    let boost = boosts::amount(cost, rules.boost_percent, extra);
    crate::diplomacy::quests::complete(world, actor, crate::state::quests::Quest::Eureka(tech));
    ages::record(world, actor, ages::Moment::Eureka);
    let before = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .tech_progress_precise(tech.index());
    set_science(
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
pub fn boost_civic(world: &mut WorldMut<'_>, actor: PlayerId, civic: CivicKind) -> bool {
    let rules = world.rules();
    let def = rules.civic(civic);
    let Some(p) = world.state().players().get(actor) else {
        return false;
    };
    if p.kind == crate::state::PlayerKind::Barbarian
        || p.has_civic(civic)
        || p.civic_boosts.contains(civic.index())
    {
        return false;
    }
    world.trigger_boost(actor, c6_rules::boosts::Reward::Inspiration(civic));
    if !def.has_boost {
        return true;
    }
    let cost = civic_cost(world.state(), def);
    let extra = crate::modifiers::Evaluation::for_player(world.state(), actor).sum_i32(
        c6_rules::TargetKind::Player,
        c6_rules::Channel::InspirationPercent,
    );
    let percent = rules
        .boosts
        .as_ref()
        .map(|b| b.inspiration_override)
        .filter(|&(k, _)| k == civic)
        .map_or(rules.boost_percent, |(_, percent)| percent);
    let boost = boosts::amount(cost, percent, extra);
    crate::diplomacy::quests::complete(
        world,
        actor,
        crate::state::quests::Quest::Inspiration(civic),
    );
    ages::record(world, actor, ages::Moment::Inspiration);
    let before = world
        .state()
        .players()
        .get(actor)
        .unwrap()
        .civic_progress_precise(civic.index());
    set_culture(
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
pub(crate) fn grant_random_technologies(w: &mut WorldMut<'_>, actor: PlayerId, n: u8) {
    let r = w.rules();
    // XP2 builds one weighted list before the first award.
    let mut choices: Vec<_> = r
        .techs
        .iter()
        .filter(|d| {
            !w.state().players().get(actor).unwrap().has_tech(d.kind)
                && can_research_tech(w.state(), actor, d.kind)
        })
        .collect();
    choices.sort_unstable_by_key(|d| d.collection_index);
    for _ in 0..choices.len().min(usize::from(n)) {
        let i = w.draw_gameplay_index(choices.len());
        let tech = choices.remove(i).kind;
        grant_technology(w, actor, tech);
    }
}

/// OnTechAdded runs the barbarian fallback for every SetTech, including
/// technologies completed with pillaged science between shared grants.
pub(crate) fn technology_added(w: &mut WorldMut<'_>, actor: PlayerId, tech: TechKind) {
    let s = w.state();
    let p = s.players().get(actor).unwrap();
    if p.kind == crate::state::PlayerKind::Barbarian {
        let mut choices: Vec<_> = w
            .rules()
            .techs
            .iter()
            .filter(|d| !p.has_tech(d.kind) && can_research_tech(s, actor, d.kind))
            .collect();
        choices.sort_unstable_by_key(|d| d.collection_index);
        if !choices.is_empty() {
            let next = choices[w.draw_gameplay_index(choices.len())].kind;
            w.set_tech_queue(actor, &[next]);
        }
    }
    w.react(actor, crate::runtime::Signal::TechnologyAdded(tech));
}

/// A free technology keeps any unrelated research selection and overflow.
pub(crate) fn grant_technology(w: &mut WorldMut<'_>, owner: PlayerId, kind: TechKind) {
    if !w.state().players().get(owner).unwrap().has_tech(kind) {
        let cost = technology_cost(w.state(), w.rules().tech(kind));
        set_science(w, owner, kind, i64::from(cost) * CENT, cost);
    }
}

pub(crate) fn grant_civic(w: &mut WorldMut<'_>, owner: PlayerId, kind: CivicKind) {
    if !w.state().players().get(owner).unwrap().has_civic(kind) {
        let cost = civic_cost(w.state(), w.rules().civic(kind));
        set_culture(w, owner, kind, i64::from(cost) * CENT, cost);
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

pub fn credit_science(w: &mut WorldMut<'_>, id: PlayerId, amount: i32) -> Option<TechKind> {
    science(w, id, Income::Opening(Precise::from_hundredths(amount)))
}

pub(crate) fn credit_science_q8(
    w: &mut WorldMut<'_>,
    id: PlayerId,
    ticks: i64,
) -> Option<TechKind> {
    science(w, id, Income::Opening(Q8(ticks).precise()))
}

pub(crate) fn instant_science(w: &mut WorldMut<'_>, id: PlayerId, amount: i32) -> Option<TechKind> {
    science(w, id, Income::Instant(Precise::from_hundredths(amount)))
}

fn science(w: &mut WorldMut<'_>, id: PlayerId, income: Income) -> Option<TechKind> {
    let r = w.rules();
    let p = w.players().get(id)?;
    let bank = p.science_overflow_precise();
    let gain = income.change(bank);
    let chosen = p
        .current_tech
        .filter(|&k| !p.has_tech(k) || r.tech(k).repeatable);
    let Some(tech) = chosen else {
        let remaining = if matches!(income, Income::Opening(_)) {
            0
        } else {
            bank
        };
        w.set_science_overflow_precise(id, remaining.saturating_add(gain));
        return None;
    };
    let progress = p.tech_progress_precise(tech.index()).saturating_add(gain);
    if matches!(income, Income::Opening(_)) {
        w.set_science_overflow(id, 0);
    }

    let cost = technology_cost(w.state(), r.tech(tech));
    if progress > i64::from(cost) * CENT {
        w.set_science_overflow_precise(id, progress - i64::from(cost) * CENT);
    }
    set_science(w, id, tech, progress, cost)
}

fn set_science(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    tech: TechKind,
    progress: i64,
    cost: i32,
) -> Option<TechKind> {
    let rules = world.rules();
    let def = rules.tech(tech);
    world.players().get(actor)?;
    world.set_tech_progress_precise(actor, tech.index(), progress);
    if progress < i64::from(cost) * CENT {
        return None;
    }
    world.record_completed_tech(actor, def);
    // SetTech dispatches OnTechAdded as soon as ownership changes.
    // Sejong's subsequent culture award can itself complete a civic.
    world.research_visibility(actor);
    technology_added(world, actor, tech);
    crate::diplomacy::agendas::Comparison::Research.changed(world, actor);

    crate::movement::technology_updated(world, actor);
    crate::economy::refresh_research_prices(world, actor);
    crate::economy::district_cost::refresh_all(world, actor);
    teammate_boosts(world, actor, c6_rules::boosts::Reward::Eureka(tech));
    for resource in rules
        .resources
        .iter()
        .filter(|res| res.reveal_tech == Some(tech))
    {
        crate::visibility::reveal_resource(world, actor, resource);
    }
    gossip::research(world, actor, def.era, Gossip::Technology(tech));
    ages::record(world, actor, ages::Moment::Technology(def.era));
    share_tech(world, actor, tech, cost);
    crate::traits::researched(world, actor, tech);
    boosts::researched(world, actor, tech);
    world.finish_tech(actor, tech);
    Some(tech)
}

pub fn credit_culture(w: &mut WorldMut<'_>, id: PlayerId, amount: i32) -> Option<CivicKind> {
    culture_income(w, id, Income::Opening(Precise::from_hundredths(amount)))
}

pub(crate) fn credit_culture_q8(
    w: &mut WorldMut<'_>,
    id: PlayerId,
    ticks: i64,
) -> Option<CivicKind> {
    culture_income(w, id, Income::Opening(Q8(ticks).precise()))
}

pub(crate) fn instant_culture(
    w: &mut WorldMut<'_>,
    id: PlayerId,
    amount: i32,
) -> Option<CivicKind> {
    culture_income(w, id, Income::Instant(Precise::from_hundredths(amount)))
}

pub(crate) fn instant_culture_q8(
    w: &mut WorldMut<'_>,
    id: PlayerId,
    ticks: i64,
) -> Option<CivicKind> {
    culture_income(w, id, Income::Instant(Q8(ticks).precise()))
}

fn culture_income(w: &mut WorldMut<'_>, id: PlayerId, income: Income) -> Option<CivicKind> {
    let r = w.rules();
    let p = w.players().get(id)?;
    let bank = p.culture_overflow_precise();
    let gain = income.change(bank);
    let chosen = p
        .current_civic
        .filter(|&k| !p.has_civic(k) || r.civic(k).repeatable);
    let Some(civic) = chosen else {
        let remaining = if matches!(income, Income::Opening(_)) {
            0
        } else {
            bank
        };
        w.set_culture_overflow_precise(id, remaining.saturating_add(gain));
        return None;
    };
    let progress = p.civic_progress_precise(civic.index()).saturating_add(gain);
    if matches!(income, Income::Opening(_)) {
        w.set_culture_overflow(id, 0);
    }

    let cost = civic_cost(w.state(), r.civic(civic));
    if progress > i64::from(cost) * CENT {
        w.set_culture_overflow_precise(id, progress - i64::from(cost) * CENT);
    }
    set_culture(w, id, civic, progress, cost)
}

fn set_culture(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    civic: CivicKind,
    progress: i64,
    cost: i32,
) -> Option<CivicKind> {
    let rules = world.rules();
    let def = rules.civic(civic);
    let progress = progress.min(i64::from(cost) * CENT);
    let p = world.players().get(actor)?;
    let applied = progress.saturating_sub(p.civic_progress_precise(civic.index()));
    let lifetime = p.lifetime_culture_precise();
    world.set_civic_progress_precise(actor, civic.index(), progress);
    if applied > 0 {
        world.set_lifetime_culture_precise(actor, lifetime + applied);
    }
    if progress >= i64::from(cost) * CENT {
        world.record_completed_civic(actor, def);
        crate::diplomacy::agendas::Comparison::Research.changed(world, actor);
    }

    if applied > 0 {
        culture::refresh_departures(world, actor);
    }
    if progress < i64::from(cost) * CENT {
        return None;
    }
    // SetCivic notifies the player before the global civic listeners.
    // Feudalism can finish Stirrups during that later boost (55, 510302).
    world.react(actor, crate::runtime::Signal::CivicCompleted(civic));
    crate::economy::refresh_research_prices(world, actor);
    crate::economy::district_cost::refresh_all(world, actor);
    teammate_boosts(world, actor, c6_rules::boosts::Reward::Inspiration(civic));
    gossip::research(world, actor, def.era, Gossip::Civic(civic));
    ages::record(world, actor, ages::Moment::Civic(def.era));
    share_civic(world, actor, civic, cost);
    archaeology::reveal(world, actor, civic);
    if def.grants_random_agenda {
        crate::diplomacy::agendas::nationalism(world, actor);
    }
    boosts::cultured(world, actor, civic);
    if def.enables_embassies {
        crate::diplomacy::missions::expire(world, actor);
    }
    if def.enforces_borders {
        crate::movement::borders::enforce(world, actor);
    }
    // The last returning discovery determines ConsiderGovernmentChange,
    // even if a nested Inspiration unlocked a government in the meantime.
    let opens = rules
        .governments
        .iter()
        .any(|g| g.prereq_civic == Some(def.kind));
    world.finish_civic(actor, civic, opens);
    Some(civic)
}

/// Unit, class and prerequisite validation for both the view and execution.
pub fn can_promote(
    rules: &CompiledRules,
    unit: &crate::state::Unit,
    promotion: c6_core::PromotionKind,
) -> bool {
    !unit.movement.is_zero()
        && !unit.has_pending_operation()
        && can_promote_when_clear(rules, unit, promotion)
}

/// Tactical evaluates the candidates before clearing the pending operation.
pub fn can_promote_when_clear(
    rules: &CompiledRules,
    unit: &crate::state::Unit,
    promotion: c6_core::PromotionKind,
) -> bool {
    let class = rules.unit(unit.kind).promotion_class;
    unit.can_promote()
        && class != c6_rules::UnitClass::GiantDeathRobot
        && unit
            .promotion_choices
            .is_none_or(|set| set.contains(&promotion))
        && choices::eligible(rules, class, &unit.promotions, promotion)
}

fn share_tech(world: &mut WorldMut<'_>, actor: PlayerId, tech: TechKind, cost: i32) {
    let Some(minors) = catch_up(world, actor, |p| p.has_tech(tech)) else {
        return;
    };
    let target = i64::from(cost - 100) * CENT;
    for id in minors {
        world.set_tech_progress_precise(id, tech.index(), target);
    }
}

fn share_civic(world: &mut WorldMut<'_>, actor: PlayerId, civic: CivicKind, cost: i32) {
    let Some(minors) = catch_up(world, actor, |p| p.has_civic(civic)) else {
        return;
    };
    let target = i64::from(cost - 100) * CENT;
    for id in minors {
        let p = world.players().get(id).unwrap();
        let delta = (target - p.civic_progress_precise(civic.index())).max(0);
        let lifetime = p.lifetime_culture_precise();
        world.set_civic_progress_precise(id, civic.index(), target);
        world.set_lifetime_culture_precise(id, lifetime + delta);
    }
}

fn catch_up(
    w: &WorldMut<'_>,
    actor: PlayerId,
    knows: impl Fn(&crate::state::Player) -> bool,
) -> Option<Vec<PlayerId>> {
    use crate::state::PlayerKind::*;
    let players = w.state().players();
    if !players.get(actor).is_some_and(|p| p.kind == Major) {
        return None;
    }
    let mut living = 0usize;
    let mut completed = 0;
    for (_, p) in players.iter().filter(|(_, p)| p.alive && p.kind == Major) {
        living += 1;
        completed += usize::from(knows(p));
    }
    if completed < living.div_ceil(2).max(1) {
        return None;
    }
    Some(
        players
            .iter()
            .filter_map(|(id, p)| {
                (matches!(p.kind, CityState | FreeCities) && !knows(p)).then_some(id)
            })
            .collect(),
    )
}

/// SetTech and SetCivic refresh district prices and resolve team boosts
/// before the global research signal. Nested completions therefore count
/// for both players when the outer historic moment checks world priority.
fn teammate_boosts(w: &mut WorldMut<'_>, actor: PlayerId, reward: c6_rules::boosts::Reward) {
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::new(i as u32);
        if id != actor
            && w.state().same_team(id, actor)
            && w.state()
                .players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == crate::state::PlayerKind::Major)
        {
            boosts::fire(w, id, reward)
        }
    }
}

#[cfg(test)]
mod duel;
