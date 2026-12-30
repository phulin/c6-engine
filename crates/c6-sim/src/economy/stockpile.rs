//! XP2 stores reservations per player and resource. Project activation,
//! first credit and removal each adjust the same amount independently.
use super::construction::OrderCheck;
use crate::WorldMut;
use crate::climate::{Usage, consume};
use crate::modifiers::{self, EvalContext};
use c6_core::{CityId, EntityId, PlayerId, ResourceKind};
use c6_rules::{Channel, CompiledRules, ResourceClass, SpaceProject, TargetKind, WeaponProject};
use crate::state::{City, GameState, Player, PlayerKind, ProductionItem};

pub(super) fn unit_resource_cost(state: &GameState, unit: &c6_rules::UnitDef) -> i32 {
    let base = i32::from(unit.resource_cost);
    state.game_speed().adjust(base).max(i32::from(base > 0))
}

fn cost(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    city: CityId,
    item: ProductionItem,
) -> Option<(ResourceKind, i32)> {
    match item {
        ProductionItem::Unit(k) | ProductionItem::Formation { kind: k, .. } => {
            let unit = rules.units.get(k.index())?;
            let resource = unit.prereq_resource?;
            let mut amount = super::construction::formation_price(
                rules,
                state,
                state.cities().get(city)?,
                item,
                unit_resource_cost(state, unit),
            );
            // BuildQueue::GetUnitResourceCost rounds the Q8 discount
            // before subtracting it, then clamps the charge to one.
            if player.has_established_promotion(city, c6_rules::GovernorPromotion::BlackMarketeer) {
                amount -= (amount * (80 * 256 / 100) + 128) / 256;
            }
            Some((resource, amount.max(1)))
        }
        ProductionItem::Project(k) => {
            let project = rules.projects.get(k.index())?;
            if let Some(WeaponProject::Produce(device, resource)) = project.weapon {
                Some((resource, state.game_speed().adjust(device.cost())))
            } else if let Some(SpaceProject::LagrangeLaser(resource)) = project.space {
                Some((
                    resource,
                    state.game_speed().adjust(SpaceProject::LASER_ALUMINUM),
                ))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// OnNewFrontUnit exempts invested work. OnNewFrontProject reserves the
/// start cost on every activation, including a resumed project.
pub(super) fn reserve_front(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
) -> bool {
    let state = w.state();
    let Some(c) = state.cities().get(city) else {
        return false;
    };
    let Some(p) = state.players().get(c.owner) else {
        return false;
    };
    let Some((resource, n)) = cost(rules, state, p, city, item) else {
        return true;
    };
    if available(p, resource) < n {
        return false;
    }
    let owner = p.id;
    w.player_mut(owner)
        .unwrap()
        .change_reserved_resource(resource, n);
    true
}

/// OnRemoveFrontEntry only removes a major player's hold if the type
/// has no investment. CheckIfProjectFinished resets progress before pop.
pub(crate) fn remove_front(rules: &CompiledRules, w: &mut WorldMut<'_>, city: CityId) {
    let Some(order) = w
        .state()
        .cities()
        .get(city)
        .and_then(City::active_order)
        .copied()
    else {
        return;
    };
    if !order.has_progress() {
        release(rules, w, city, order.item);
    }
}

pub(super) fn release(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
) {
    let s = w.state();
    let Some(owner) = s.cities().get(city).map(|c| c.owner) else {
        return;
    };
    if let Some(p) = s.players().get(owner)
        && p.kind == PlayerKind::Major
        && let Some((resource, amount)) = cost(rules, s, p, city, item)
    {
        w.player_mut(owner)
            .unwrap()
            .change_reserved_resource(resource, -amount);
    }
}

/// Spendable stock may be negative after a non-major purchase.
pub fn available(player: &Player, resource: ResourceKind) -> i32 {
    player.strategic_amount(resource)
        - player
            .strategic_reservations
            .iter()
            .find(|(k, _)| *k == resource)
            .map_or(0, |(_, n)| *n)
}

pub(super) fn reserved(player: &Player) -> [i32; 64] {
    let mut amounts = [0; 64];
    for &(r, n) in &player.strategic_reservations {
        amounts[r.index()] = n;
    }
    amounts
}

pub(super) fn can_start(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    city: &City,
    item: ProductionItem,
    check: OrderCheck,
) -> bool {
    // CanAdvance and CanTrain ignore start costs during front checks and
    // progress. The separate reservation step checks spendable stock.
    if check != OrderCheck::New {
        return true;
    }
    let Some((resource, amount)) = cost(rules, state, player, city.id, item) else {
        return true;
    };
    if item.unit().is_some()
        && (player.kind != PlayerKind::Major
            || city
                .queue
                .iter()
                .chain(&city.suspended)
                .any(|o| o.item.shares_progress(item) && o.has_progress()))
    {
        return true;
    }
    available(player, resource) >= amount
}

pub(super) fn can_purchase(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    city: CityId,
    item: ProductionItem,
) -> bool {
    player.kind != PlayerKind::Major
        || cost(rules, state, player, city, item).is_none_or(|(r, n)| available(player, r) >= n)
}

/// XP2 Purchase::Start charges even a non-major purchaser. Queued
/// production and direct grants never charge a non-major for a unit.
pub(super) fn spend_minor_purchase(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    item: ProductionItem,
) {
    if item.unit().is_none() {
        return;
    }
    let state = w.state();
    let Some(p) = state
        .cities()
        .get(city)
        .and_then(|c| state.players().get(c.owner))
    else {
        return;
    };
    if p.kind != PlayerKind::Major
        && let Some((resource, n)) = cost(rules, state, p, city, item)
    {
        let owner = p.id;
        let remaining = (p.strategic_amount(resource) - n).max(0);
        w.player_mut(owner).unwrap().strategic_stock_mut()[resource.index()] = remaining;
        consume(rules, w, owner, resource, n, Usage::Unit);
    }
}

pub(super) enum Funding {
    Immediate,
    FirstCredit,
}

pub(super) fn spend(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
    item: ProductionItem,
    source: Funding,
) {
    let Some(player) = world.state().players().get(owner) else {
        return;
    };
    if let Some((resource, amount)) = cost(rules, world.state(), player, city, item) {
        let Some(mut player) = world.player_mut(owner) else {
            return;
        };
        if player.kind != PlayerKind::Major && item.unit().is_some() {
            return;
        }
        if matches!(source, Funding::FirstCredit) {
            player.change_reserved_resource(resource, -amount);
        }
        let stock = &mut player.strategic_stock_mut()[resource.index()];
        *stock = (*stock - amount).max(0);
        let usage = if item.unit().is_some() {
            Usage::Unit
        } else {
            Usage::Project
        };
        consume(rules, world, owner, resource, amount, usage);
        super::allocate_luxuries(rules, world, owner);
    }
}

// All seven XP2 accumulable resources have the same standard-speed base.
const BASE_CAP: i32 = 50;

pub fn capacity(rules: &CompiledRules, state: &GameState, player: &Player) -> i32 {
    state.game_speed().adjust(BASE_CAP)
        + player
            .cities
            .iter()
            .map(|&id| {
                modifiers::sum_i32(
                    rules,
                    state,
                    TargetKind::City,
                    Channel::StockpileCapacity,
                    &EvalContext::for_city(player.id, id),
                )
            })
            .sum::<i32>()
}

/// XP2 trims excess only at deactivation and excludes reserved amounts.
pub(crate) fn trim(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    let Some(p) = w.state().players().get(actor) else {
        return;
    };
    let base_cap = w.state().game_speed().adjust(BASE_CAP);
    if p.strategic_stock.iter().all(|&n| n <= base_cap) {
        return;
    }
    let cap = capacity(rules, w.state(), p);
    let held = reserved(p);
    if p.strategic_stock
        .iter()
        .zip(held)
        .all(|(&amount, reserved)| amount <= cap + reserved)
    {
        return;
    }
    if let Some(mut player) = w.player_mut(actor) {
        for (amount, reserved) in player.strategic_stock_mut().iter_mut().zip(held) {
            *amount = (*amount).min(cap + reserved);
        }
    }
    super::allocate_luxuries(rules, w, actor);
}

/// Activate resource collection, including the subsequent luxury allocation.
/// Each connected deposit supplies its owner even when no citizen is assigned.
pub fn collect_strategic_resources(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    collect(rules, world, actor);
}

/// Dispatch breaks ties with what was actually extracted at the opening.
/// Later production and ownership changes cannot alter that counter.
pub(crate) fn collect(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) -> [i32; 64] {
    let extracted = increment(rules, world, actor);
    if let Some(mut p) = world.player_mut(actor) {
        record_rates(p.extracted_resources_mut(), &extracted);
    }
    // XP2 Resources::DoTurnActivate allocates even on a turn with no
    // strategic gains. New cities can still lack their share at tax time.
    super::allocate_luxuries(rules, world, actor);
    extracted
}

pub(super) fn record_rates(rows: &mut Vec<(ResourceKind, i32)>, rates: &[i32; 64]) {
    rows.clear();
    for (i, &amount) in rates.iter().enumerate() {
        if amount != 0 {
            rows.push((ResourceKind::new(i as u16), amount));
        }
    }
}

fn increment(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId) -> [i32; 64] {
    let state = world.state();
    let Some(player) = state.players().get(actor) else {
        return [0; 64];
    };
    let extracted = extraction(rules, state, player);
    let gains = with_grants(rules, state, player, extracted);
    if gains.iter().any(|&n| n > 0) {
        credit(rules, world, actor, gains);
    }
    extracted
}

/// RevealResourceOnVisibleTiles credits the plot quantity once, before the
/// discovery signal. Unlike activation, a district must already be complete.
/// XP2 deposits have one copy, independent of their improved extraction rate.
pub(crate) fn discover(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    plot: c6_core::PlotId,
    resource: ResourceKind,
) {
    let state = world.state();
    if !super::luxuries::extracted(rules, state, plot, resource)
        && state.board().wonder(plot).is_none()
    {
        return;
    }
    let mut gains = [0; 64];
    gains[resource.index()] = 1;
    credit(rules, world, actor, gains);
    super::allocate_luxuries(rules, world, actor);
}

/// OnPlayerResourcesChanged forwards positive stock changes, including
/// discovery, without transferring old inventory or changing anyone's rate.
fn credit(rules: &CompiledRules, world: &mut WorldMut<'_>, actor: PlayerId, gains: [i32; 64]) {
    let state = world.state();
    let Some(player) = state.players().get(actor) else {
        return;
    };
    let mut recipients = c6_core::BitMask64::EMPTY;
    let mut destination = actor;
    if player.kind == PlayerKind::CityState {
        // XP2 redirects positive changes when the minor collects them.
        // Foreign Investor grants an independent copy even to the suzerain.
        destination = state.suzerain(actor).unwrap_or(actor);
        for (id, p) in state.players().iter() {
            if super::luxuries::copies_from(
                state,
                p,
                player,
                c6_rules::GovernorPromotion::ForeignInvestor,
            ) {
                recipients.insert(id.index());
            }
        }
    }
    for id in std::iter::once(destination).chain(recipients.iter_ones().map(PlayerId::from_index)) {
        if let Some(mut player) = world.player_mut(id) {
            for (amount, gain) in player.strategic_stock_mut().iter_mut().zip(gains) {
                *amount += gain;
            }
        }
        if id != actor {
            super::allocate_luxuries(rules, world, id);
        }
    }
}

/// Resources::CheckNotifications runs after all power conversions. The
/// advisor excludes direct grants, city-state transfers and existing stock.
pub(crate) fn check_notifications(
    rules: &CompiledRules,
    player: &Player,
    events: &mut Vec<crate::GameEvent>,
) {
    for &resource in &rules.resource_order {
        if rules.resource(resource).class == ResourceClass::Strategic
            && player.resource_rate(resource).net() < 0
        {
            events.push(crate::GameEvent::NegativeResourceRate {
                player: player.id,
                resource,
            });
        }
    }
}

/// One entry in the XP2 player resource cache. The balances, grants and
/// suzerain relationships are live. Each player's rates are sampled on its
/// own activation, even if a resource has changed hands in the meantime.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StrategicBalance {
    pub resource: ResourceKind,
    pub capacity: i32,
    /// Unreserved stock capped for display. Purchases can use the excess.
    pub displayed: i32,
    pub reserved: i32,
    pub rate: crate::state::entities::ResourceRate,
    pub bonus: i32,
    pub city_states: i32,
}

pub fn balances(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
) -> Vec<StrategicBalance> {
    let cap = capacity(rules, state, player);
    let held = reserved(player);
    let bonus = with_grants(rules, state, player, [0; 64]);
    let mut imports = [0; 64];
    for (id, minor) in state.players().iter() {
        // GetCityStateResourcesPerTurn only lists copies from subjects.
        // Collection itself also pays a non-suzerain Foreign Investor.
        if minor.kind != PlayerKind::CityState
            || !minor.alive
            || state.suzerain(id) != Some(player.id)
        {
            continue;
        }
        let copies = 1 + i32::from(super::luxuries::copies_from(
            state,
            player,
            minor,
            c6_rules::GovernorPromotion::ForeignInvestor,
        ));
        for def in &rules.resources {
            if def.class == ResourceClass::Strategic {
                imports[def.kind.index()] += minor.resource_rate(def.kind).extracted * copies;
            }
        }
    }
    rules
        .resource_order
        .iter()
        .copied()
        .filter(|&k| rules.resource(k).class == ResourceClass::Strategic)
        .map(|resource| {
            let i = resource.index();
            StrategicBalance {
                resource,
                capacity: cap,
                displayed: (player.strategic_amount(resource) - held[i]).min(cap),
                reserved: held[i],
                rate: player.resource_rate(resource),
                bonus: bonus[i],
                city_states: imports[i],
            }
        })
        .collect()
}

pub fn accumulation(rules: &CompiledRules, state: &GameState, player: &Player) -> [i32; 64] {
    with_grants(rules, state, player, extraction(rules, state, player))
}

fn with_grants(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    mut gains: [i32; 64],
) -> [i32; 64] {
    let actor = player.id;
    if state.has_city_state_bonus(actor, c6_rules::CityState::Hattusa) {
        // Districts can extract stock, but Hattusa checks intact improvements
        // on visible local resources. Existing stock and imports do not count.
        let mut improved = c6_core::BitMask64::EMPTY;
        for &city in &player.cities {
            improved.0 |= modifiers::improved_types(
                rules,
                state,
                &EvalContext::for_city(actor, city),
                Some(ResourceClass::Strategic),
            )
            .0;
        }
        for res in &rules.resources {
            if res.class == ResourceClass::Strategic
                && state.sees_resource(player, res)
                && !improved.contains(res.kind.index())
            {
                gains[res.kind.index()] += 2;
            }
        }
    }
    for m in modifiers::matching_modifiers(
        rules,
        state,
        TargetKind::Player,
        Channel::FreeResource,
        &EvalContext::for_player(actor),
    ) {
        if let c6_rules::ModifierOp::ResourceGrant(res, n) = m.def.op {
            gains[res.index()] += n;
        }
    }
    for &cid in &player.cities {
        let ctx = EvalContext::for_city(actor, cid);
        for m in modifiers::matching_modifiers(
            rules,
            state,
            TargetKind::City,
            Channel::FreeResource,
            &ctx,
        ) {
            if let c6_rules::ModifierOp::ResourceGrant(res, n) = m.def.op {
                gains[res.index()] += n;
            }
        }
    }
    gains
}

/// Only extracted resources enter XP2's per-turn accumulation counters.
/// Direct grants contribute to stock without breaking dispatch ties.
pub(super) fn extraction(rules: &CompiledRules, state: &GameState, player: &Player) -> [i32; 64] {
    let actor = player.id;
    let b = state.board();
    let mut gains = [0i32; 64];
    for &cid in &player.cities {
        let Some(c) = state.cities().get(cid) else {
            continue;
        };
        // Each extracting plot receives the city's entire accumulation
        // modifier, including Defense Logistics and strategic diversity.
        let local = modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::ResourceExtraction,
            &EvalContext::for_city(actor, cid),
        )
        .max(0);
        for &plot in &c.territory {
            let Some(res) = b.resource(plot) else {
                continue;
            };
            let def = rules.resource(res);
            if def.class != ResourceClass::Strategic || !state.sees_resource(player, def) {
                continue;
            }
            let improved = b.improvement(plot) == Some(def.improvement_on(b.terrain(plot)))
                && !b.is_improvement_pillaged(plot);
            let district = b
                .district(plot)
                .and_then(|id| state.districts().get(id))
                .is_some_and(|d| d.city == cid && !d.pillaged);
            // Accumulation checks GetDistrictAt without filtering
            // internal districts or requiring a finished building.
            if improved
                || district
                || b.wonder(plot).is_some()
                || b.wonder_site(plot).is_some_and(|site| site.city == cid)
            {
                let mut ctx = EvalContext::for_city(actor, cid);
                ctx.plot.id = Some(plot);
                let bonus = modifiers::sum_i32(
                    rules,
                    state,
                    TargetKind::Plot,
                    Channel::ResourceExtraction,
                    &ctx,
                );
                let rewards = player.competition_rewards;
                let prize = if rewards.university_accumulation + rewards.lab_accumulation > 0 {
                    c.buildings
                        .iter_ones()
                        .filter(|&i| !c.pillaged_buildings.contains(i))
                        .map(|i| {
                            let building = &rules.buildings[i];
                            let base = building.replaces.map_or(building, |k| rules.building(k));
                            base.physics_prize_yield(
                                rewards.university_accumulation,
                                rewards.lab_accumulation,
                            )
                        })
                        .sum()
                } else {
                    0
                };
                gains[res.index()] += def.extraction + bonus.max(0) + local + prize;
            }
        }
    }
    gains
}
