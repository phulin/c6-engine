//! Unit upgrades (gold + strategic resource inside friendly territory) and tile/district pillaging.

use crate::WorldMut;
use crate::climate::{Usage, consume};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{GameState, Unit};
use c6_core::{MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{CompiledRules, PlunderKind};

#[derive(Clone, Copy, Debug)]
pub struct UpgradePlan {
    pub unit: UnitId,
    pub next_kind: UnitKind,
    pub gold_cost_hundredths: i64,
    pub resource: Option<(c6_core::ResourceKind, i32)>,
}

fn upgrade_discount(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    channel: c6_rules::Channel,
) -> i32 {
    crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        channel,
        &crate::modifiers::EvalContext::for_player(actor),
    )
    .clamp(0, 100)
}

/// Price a future upgrade to the standard replacement, ignoring unit-level
/// discounts and formation multipliers. No ownership or research checks.
pub fn base_upgrade_price(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    old: UnitKind,
) -> Option<i64> {
    let target = rules.units.get(old.index())?.upgrade_to?;
    Some(upgrade_cost(rules, state, actor, old, target, 1, false).0)
}

fn upgrade_cost(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    old: UnitKind,
    next_kind: UnitKind,
    size: i32,
    levied: bool,
) -> (i64, i32) {
    let cost = |kind| super::construction::current_unit_cost(rules, state, actor, kind);
    let diff = (cost(next_kind) - cost(old)).max(0);
    let speed = state.game_speed();
    // Upgrade costs use different rounding and discount order for gold and resources.
    let discount = |channel| upgrade_discount(rules, state, actor, channel);
    let base_q8 = (speed.adjust_q8(10 * 256) + 2 * diff * 256) * size;
    // Rules::Units::GetUpgradeCost applies the levy multiplier after
    // the normal gold minimum, before truncating to PURCHASE_DIVISOR.
    let levy_rate = if levied {
        256 - discount(c6_rules::Channel::LeviedUpgradeDiscount) * 256 / 100
    } else {
        256
    };
    let rate = discount(c6_rules::Channel::UpgradeGoldDiscount) * 256 / 100;
    // Compare against the unscaled threshold. Only the replacement is scaled.
    let mut gold_q8 = base_q8 - base_q8 * rate / 256;
    if gold_q8 < 15 * 256 {
        gold_q8 = speed.adjust(15) * 256;
    }
    gold_q8 -= gold_q8 * (256 - levy_rate) / 256;
    let raw_gold = gold_q8 / 256;
    let gold_whole = raw_gold - (raw_gold % 5);
    let gold_cost = (gold_whole as i64) * 100;
    (gold_cost, levy_rate)
}

/// Compute upgrade cost from the production difference and formation size.
pub fn prepare_upgrade(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit_id: UnitId,
) -> Result<UpgradePlan, &'static str> {
    let plan = upgrade_terms(rules, state, actor, unit_id)?;
    if state.units().get(unit_id).unwrap().movement.is_zero() {
        return Err("unit has no movement to upgrade");
    }
    Ok(plan)
}

/// Upgrade manager before the command adds its remaining movement test.
pub fn upgrade_terms(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit_id: UnitId,
) -> Result<UpgradePlan, &'static str> {
    let unit = state.units().get(unit_id).ok_or("unknown unit")?;
    if unit.owner != actor {
        return Err("unit not owned");
    }
    if !state.board().owner(unit.plot).is_some_and(|host| {
        host == actor
            || state.diplomacy().get(actor, host).alliance
            || (state
                .players()
                .get(host)
                .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
                && state.suzerain(host) == Some(actor))
    }) {
        return Err("unit must be inside friendly territory to upgrade");
    }
    let old_def = rules.unit(unit.kind);
    let player = state.players().get(actor).ok_or("unknown player")?;
    if player.kind == crate::state::PlayerKind::Barbarian {
        return Err("barbarians cannot upgrade units");
    }
    let next_kind = super::successors::available_upgrade(rules, player, unit.kind)
        .ok_or("upgrade unavailable")?;
    let new_def = rules.unit(next_kind);
    let (gold_cost, levy_rate) = upgrade_cost(
        rules,
        state,
        actor,
        unit.kind,
        next_kind,
        unit.formation.resource_multiplier(),
        state.diplomacy().is_levied(unit_id),
    );
    if player.gold < gold_cost {
        return Err("insufficient gold to upgrade");
    }
    let resource = if let Some(rk) = new_def.prereq_resource
        && player.kind != crate::state::PlayerKind::CityState
    {
        // Unit::Upgrade truncates the discounted levy amount first.
        // A levy can reduce it to zero. Only positive amounts are then
        // subject to the ordinary discount and minimum of one.
        // Even a same-resource upgrade compares its zero cost against
        // signed availability. A negative balance fails that comparison.
        let cost = if old_def.prereq_resource == Some(rk) {
            0
        } else {
            super::stockpile::unit_resource_cost(state, new_def)
                * unit.formation.resource_multiplier()
                * levy_rate
                / 256
        };
        let need = cost
            - cost
                * (upgrade_discount(
                    rules,
                    state,
                    actor,
                    c6_rules::Channel::UpgradeResourceDiscount,
                ) * 256
                    / 100)
                / 256;
        let need = if cost > 0 { need.max(1) } else { 0 };
        if super::stockpile::available(player, rk) < need {
            return Err("insufficient strategic resource to upgrade");
        }
        (need > 0 && player.kind == crate::state::PlayerKind::Major).then_some((rk, need))
    } else {
        None
    };

    Ok(UpgradePlan {
        unit: unit_id,
        next_kind,
        gold_cost_hundredths: gold_cost,
        resource,
    })
}

pub fn apply_upgrade(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    plan: UpgradePlan,
) -> UnitId {
    let new_def = rules.unit(plan.next_kind);
    // XP2 destroys the old unit and creates its successor. Preserve the
    // military rank and permanent grants, but discard movement orders and
    // escort membership. XP2 restores both the air parent and intercept activity.
    let training = world
        .state()
        .unit_grants(plan.unit)
        .training
        .upgraded(new_def);
    // XP2 feeds the whole part of the old multiplier to a percent
    // adjustment on the fresh unit. Permanent abilities reapply separately.
    let source = world.state().units().get(plan.unit).unwrap();
    let experience_percent =
        crate::progression::experience::multiplier_q8(rules, world.state(), source, false) / 256;
    let name = world.state().unit_name(plan.unit).map(str::to_owned);
    let flight = world.state().flight(plan.unit).copied();
    let original = world.state().captured_from(plan.unit);
    let old = world
        .remove_for_replacement(plan.unit)
        .expect("validated upgrade");
    let id = crate::world::spawn_unit(rules, world, actor, plan.next_kind, old.plot, None);
    // Upgrade initializes a standard unit before the gold debit. Unlike
    // ChangeOwner, it restores levy status only after setting the rank.
    crate::progression::unit_created(rules, world, id);
    crate::movement::placement::finish_placement(rules, world, id);
    world
        .player_mut(actor)
        .unwrap()
        .change_gold(-plan.gold_cost_hundredths);
    if let Some(name) = name {
        world.name_veteran(id, name);
    }
    world.edit_unit(id, |u| {
        u.embarked = old.embarked;
        u.hp = old.hp;
    });
    crate::combat::formations::set_rank(rules, world, id, old.formation);
    world.edit_unit(id, |u| {
        u.xp = old.xp;
        u.level = old.level;
        u.promotion_choices = old.promotion_choices;
        use crate::state::StandingOrder as Order;
        u.standing_order = match old.standing_order {
            Order::AlertSentry | Order::Sentry => Order::Sentry,
            Order::Fortify if old.is_waiting() => Order::Sentry,
            Order::Sleep => Order::Sleep,
            _ if old.is_waiting() => Order::Skip,
            _ => Order::None,
        };
    });
    for i in old.promotions.iter_ones() {
        crate::progression::choices::set(rules, world, id, c6_core::PromotionKind::new(i as u16));
    }
    world.edit_unit_grants(id, |g| {
        g.training.merge(training);
        g.experience_percent = experience_percent;
    });
    crate::combat::history::trained(rules, world, id);
    world.replace_levied_unit(plan.unit, id);
    if let Some(player) = original {
        world.record_capture(id, player);
    }
    if let Some(f) = flight {
        world.base_aircraft(id, f.base);
        if f.patrol.is_some() {
            world.patrol(id, f.patrol);
        }
    }
    crate::movement::finish_unit_moves(world, id);
    // XP2 debits after restoring the successor. Even a zero debit for
    // the same strategic resource calls ChangeResourceAmount, which
    // redistributes luxuries. The quote only reports positive costs.
    if let Some(resource) = new_def.prereq_resource
        && world.state().players().get(actor).unwrap().kind == crate::state::PlayerKind::Major
    {
        let amount = plan.resource.map_or(0, |(_, amount)| amount);
        if amount > 0 {
            world.player_mut(actor).unwrap().strategic_stock_mut()[resource.index()] -= amount;
        }
        super::allocate_luxuries(rules, world, actor);
        consume(rules, world, actor, resource, amount, Usage::Unit);
    }
    id
}

#[derive(Clone, Copy, Debug)]
pub enum PillageTarget {
    Improvement,
    District(c6_core::DistrictId),
    Building(c6_core::CityId, c6_core::BuildingKind),
}

#[derive(Clone, Copy, Debug)]
pub struct PillagePlan {
    pub target: PillageTarget,
    pub unit: UnitId,
    pub plot: PlotId,
    pub cost: MovementPoints,
    pub plunder: PlunderKind,
    /// Whole yields or hit points after game-progress scaling and policies.
    pub amount: i32,
    pub additional: Option<(PlunderKind, i32)>,
    pub bonus_faith: i32,
}

/// Spies and military pillaging both select the most expensive operating
/// building first. The first in definition order wins a tie.
pub(crate) fn pillageable_building(
    rules: &CompiledRules,
    city: &crate::state::City,
    d: &crate::state::District,
) -> Option<c6_core::BuildingKind> {
    let def = rules.district(d.kind);
    if d.max_hp > 0 || def.role == c6_rules::DistrictRole::Center {
        return None;
    }
    // GetFirstPillagableBuilding scans GetBuildingsAtLocation in definition
    // order. The first maximum survives ties, even across replacements.
    city.building_plots
        .iter()
        .filter(|&&(kind, plot)| plot == d.plot && city.has_operating_building(kind))
        .map(|&(kind, _)| rules.building(kind))
        .max_by_key(|b| (b.cost, std::cmp::Reverse(b.collection_index)))
        .map(|b| b.kind)
}

pub fn prepare_pillage(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit_id: UnitId,
) -> Result<PillagePlan, &'static str> {
    let (plot, cost) = pillage_cost(rules, state, actor, unit_id)?;
    prepare_plunder(rules, state, actor, unit_id, plot, cost)
}

pub(super) fn pillage_cost(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit_id: UnitId,
) -> Result<(PlotId, MovementPoints), &'static str> {
    use crate::modifiers;
    use c6_rules::{Domain, RuleFlag};
    let unit = state.units().get(unit_id).ok_or("unknown unit")?;
    if unit.owner != actor {
        return Err("unit not owned");
    }
    let def = rules.unit(unit.kind);
    if !def.is_combat()
        || def.domain == Domain::Air
        || (unit.embarked && !def.flags.fights_embarked)
        || unit.movement.is_zero()
    {
        return Err("unit cannot pillage");
    }
    let plot = unit.plot;
    let b = state.board();
    if let Some(tribe) = unit.tribe.and_then(|id| state.tribes().get(id.index()))
        && b.owner(plot)
            .is_some_and(|owner| tribe.protection(owner) > 0)
    {
        return Err("clan is bribed");
    }
    if b.owner(plot)
        .is_some_and(|owner| !state.is_at_war(actor, owner))
    {
        return Err("must be at war with plot owner to pillage");
    }
    let advanced = def.flags.advanced_pillaging
        || modifiers::has_ability(rules, state, unit, RuleFlag::AdvancedPillaging);
    let cost = MovementPoints::from_whole(if advanced { 1 } else { 3 });
    if unit.movement < cost
        && unit.movement < crate::movement::allowance(rules, state, unit, unit.plot, unit.embarked)
    {
        return Err("insufficient movement to pillage");
    }

    Ok((plot, cost))
}

pub(super) fn prepare_plunder(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit_id: UnitId,
    plot: PlotId,
    cost: MovementPoints,
) -> Result<PillagePlan, &'static str> {
    use crate::modifiers::{self, EvalContext};
    use c6_rules::{Channel, TargetKind};
    let b = state.board();
    if b.is_impassable(plot) {
        return Err("impassable pillage target");
    }
    // XP2 Pillage::CanStart tests an improvement first. An asset with
    // NO_PLUNDER can still be disabled.
    let (target, plunder, base) = if let Some(imp) = b.improvement(plot) {
        if b.is_improvement_pillaged(plot) {
            return Err("improvement already pillaged");
        }
        let imp = rules.improvement(imp);
        (PillageTarget::Improvement, imp.plunder, imp.plunder_amount)
    } else {
        let id = b.district(plot).ok_or("nothing pillageable on plot")?;
        let d = state.districts().get(id).ok_or("unknown district")?;
        let def = rules.district(d.kind);
        if !d.completed || d.pillaged {
            return Err("district cannot be pillaged");
        }
        let city = state.cities().get(d.city).ok_or("unknown city")?;
        let target = pillageable_building(rules, city, d)
            .map_or(PillageTarget::District(id), |kind| {
                PillageTarget::Building(d.city, kind)
            });
        (target, def.plunder, def.plunder_amount)
    };
    // Standard speed. Apply the policy after truncating the progress bonus.
    let progress = progress_percent(rules, state, actor);
    let bonus = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        Channel::PillageYieldPercent,
        &EvalContext::for_player(actor),
    );
    let scale = |kind, base: i32| {
        let mut amount = i64::from(base);
        if kind != PlunderKind::Heal {
            amount += amount * 9 * progress / 100;
            amount = i64::from(state.game_speed().adjust(amount as i32));
        }
        (amount * (100 + i64::from(bonus.max(0))) / 100) as i32
    };
    // Harald's XP2 improvement rewards are each escalated and rounded
    // separately, using the improvement before the pillage flag is set.
    let ctx = EvalContext::for_unit(actor, unit_id, plot);
    let additional = [
        (Channel::PlunderCulture, PlunderKind::Culture),
        (Channel::PlunderScience, PlunderKind::Science),
    ]
    .into_iter()
    .find_map(|(channel, kind)| {
        let base = modifiers::sum_i32(rules, state, TargetKind::Player, channel, &ctx);
        (base > 0).then(|| (kind, scale(kind, base)))
    });
    // Combat::Manager pays the Chapel once for each distinct positive
    // plunder type, after scaling. The Chapel amount itself stays flat.
    let amount = scale(plunder, i32::from(base));
    let count = i32::from(amount > 0)
        + i32::from(
            additional.is_some_and(|(other, n)| n > 0 && (other != plunder || amount == 0)),
        );
    let faith_channel = if matches!(target, PillageTarget::Improvement) {
        Channel::FaithOnImprovementPlunder
    } else {
        Channel::FaithOnDistrictPlunder
    };
    let bonus_faith =
        count * modifiers::sum_i32(rules, state, TargetKind::Unit, faith_channel, &ctx);
    Ok(PillagePlan {
        target,
        unit: unit_id,
        plot,
        cost,
        plunder,
        amount,
        bonus_faith,
        additional,
    })
}

pub(crate) fn disable_target(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    plot: PlotId,
    target: PillageTarget,
) {
    match target {
        PillageTarget::Improvement => world.damage_improvement_with_rules(rules, plot),
        PillageTarget::Building(city, kind) => {
            crate::progression::government::pillage_building(rules, world, city, kind)
        }
        PillageTarget::District(id) => world.damage_district(rules, id),
    }
}

pub(crate) fn unit_pillage(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    unit: UnitId,
    plot: PlotId,
    target: PillageTarget,
) {
    use crate::state::intelligence::Pillaged;
    let s = world.state();
    let unit = s.units().get(unit).unwrap();
    let (actor, kind) = (unit.owner, unit.kind);
    let payload = match target {
        PillageTarget::Improvement => Pillaged::Improvement(s.board().improvement(plot).unwrap()),
        PillageTarget::District(id) => Pillaged::District(s.districts().get(id).unwrap().kind),
        PillageTarget::Building(_, kind) => Pillaged::Building(kind),
    };
    let tribe = unit.tribe;
    disable_target(rules, world, plot, target);
    // Combat::Manager dispatches the same pillage signal for an air
    // strike even when it awards no plunder.
    if let Some(id) = tribe
        && world
            .state()
            .players()
            .get(actor)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::Barbarian)
    {
        world.edit_tribe(id, |t| t.raid_score += 5);
    }
    gossip::notify(world, Gossip::Pillage(kind, payload), actor, None);
}

pub fn apply_pillage(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    plan: PillagePlan,
) -> Option<crate::GameEvent> {
    unit_pillage(rules, world, plan.unit, plan.plot, plan.target);
    crate::movement::spend_unit_moves(rules, world, plan.unit, plan.cost);
    if plan.plunder == PlunderKind::Heal {
        world.edit_unit(plan.unit, |u| {
            u.hp = (u.hp + plan.amount as i16).min(Unit::MAX_HP);
        });
    }
    if plan.bonus_faith > 0 {
        world
            .player_mut(actor)
            .unwrap()
            .change_faith(i64::from(plan.bonus_faith) * 100);
    }
    let event = award(rules, world, actor, plan.plunder, plan.amount);
    if let Some((kind, n)) = plan.additional {
        return award(rules, world, actor, kind, n).or(event);
    }
    event
}

fn award(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    kind: PlunderKind,
    n: i32,
) -> Option<crate::GameEvent> {
    let gain = n * 100;
    match kind {
        PlunderKind::Gold => world.player_mut(actor)?.change_gold(i64::from(gain)),
        PlunderKind::Faith => world.player_mut(actor)?.change_faith(i64::from(gain)),
        PlunderKind::Science => {
            return crate::progression::instant_science(rules, world, actor, gain).map(|tech| {
                crate::GameEvent::TechCompleted {
                    player: actor,
                    tech,
                }
            });
        }
        PlunderKind::Culture => {
            return crate::progression::instant_culture(rules, world, actor, gain).map(|civic| {
                crate::GameEvent::CivicCompleted {
                    player: actor,
                    civic,
                }
            });
        }
        PlunderKind::Heal | PlunderKind::None => {}
    }
    None
}

pub fn progress_percent(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> i64 {
    let Some(p) = state.players().get(actor) else {
        return 0;
    };
    let tech = p.techs.count() as i64 * 100 / rules.techs.len().max(1) as i64;
    let civic = p.civics.count() as i64 * 100 / rules.civics.len().max(1) as i64;
    tech.max(civic).min(100)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BuilderAction {
    CleanFallout,
    RemoveFeature,
    HarvestResource,
    RepairImprovement,
    RemoveImprovement,
    PlantForest,
}

#[derive(Clone, Copy, Debug)]
pub struct BuilderPlan {
    pub builder: UnitId,
    pub city: c6_core::CityId,
    pub plot: PlotId,
    pub action: BuilderAction,
    pub yields: c6_core::Yields,
}

pub(super) fn resource_harvest_allowed(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
) -> bool {
    !crate::modifiers::has_flag(
        rules,
        state,
        c6_rules::RuleFlag::PreventResourceHarvest,
        &crate::modifiers::EvalContext::for_player(actor),
    )
}

pub(super) fn available_builder<'a>(
    rules: &CompiledRules,
    state: &'a GameState,
    actor: PlayerId,
    id: UnitId,
) -> Option<&'a Unit> {
    charged_worker(rules, state, actor, id).filter(|u| !rules.unit(u.kind).great_person)
}

fn charged_worker<'a>(
    rules: &CompiledRules,
    state: &'a GameState,
    actor: PlayerId,
    id: UnitId,
) -> Option<&'a Unit> {
    state
        .units()
        .get(id)
        .filter(|u| u.owner == actor && u.build_charges(rules) > 0 && !u.movement.is_zero())
}

/// Validate the site and technology independently of the unit's current position.
pub fn harvest_at(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    plot: PlotId,
    action: BuilderAction,
) -> Result<c6_rules::HarvestDef, &'static str> {
    let b = state.board();
    if !matches!(
        action,
        BuilderAction::RemoveFeature | BuilderAction::HarvestResource
    ) || b.owner(plot) != Some(actor)
        || b.improvement(plot).is_some()
        || b.has_goody(plot)
        || b.has_camp(plot)
    {
        return Err("requires a clear owned site");
    }
    if state.in_park(plot) {
        return Err("protected national park");
    }
    if b.city_owner(plot).is_none() || state.city_at_plot(plot).is_some() {
        return Err("requires a city-owned plot outside the city center");
    }
    if action == BuilderAction::RemoveFeature && b.has_structure(plot) {
        return Err("district or wonder blocks removal");
    }
    if action == BuilderAction::HarvestResource && !resource_harvest_allowed(rules, state, actor) {
        return Err("resource harvest prohibited");
    }
    let chop = crate::diplomacy::congress::major_effects(state, actor)
        .and_then(|c| c.outcome(crate::state::congress::Target::Feature(b.feature(plot))));
    let harvest = if action == BuilderAction::RemoveFeature {
        if chop == Some(true) {
            return Err("feature removal prohibited by Congress");
        }
        rules
            .feature_removal
            .iter()
            .find(|(f, _)| *f == b.feature(plot))
            .map(|(_, h)| *h)
    } else {
        b.resource(plot).and_then(|k| rules.resource(k).harvest)
    }
    .ok_or("nothing harvestable")?;
    if !state
        .players()
        .get(actor)
        .is_some_and(|p| p.has_tech(harvest.tech))
    {
        return Err("missing harvest technology");
    }
    Ok(harvest)
}

pub(crate) fn can_plant_woods(
    rules: &c6_rules::CompiledRules,
    player: &crate::state::Player,
) -> bool {
    rules.forest_planting.is_some_and(|c| player.has_civic(c))
        || rules
            .leader(player.leader)
            .and_then(|l| l.forest_planting_unlock)
            .is_some_and(|c| player.has_civic(c))
}

pub fn prepare_builder_action(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    builder: UnitId,
    action: BuilderAction,
) -> Result<BuilderPlan, &'static str> {
    // XP2 Repair accepts a Great Person with build charges. Removal,
    // decontamination, route repair and production contributions exclude them.
    let u = if action == BuilderAction::RepairImprovement {
        charged_worker(rules, state, actor, builder)
    } else {
        available_builder(rules, state, actor, builder)
    }
    .ok_or("builder unavailable")?;
    let b = state.board();
    let plot = u.plot;
    let mut plan = BuilderPlan {
        builder,
        city: b.city_owner(plot).unwrap_or(c6_core::CityId::NONE),
        plot,
        action,
        yields: c6_core::Yields::ZERO,
    };
    if action == BuilderAction::CleanFallout {
        if state.fallout(plot) == 0 {
            return Err("no fallout");
        }
        return Ok(plan);
    }
    if matches!(
        action,
        BuilderAction::RepairImprovement | BuilderAction::RemoveImprovement
    ) {
        let kind = b.improvement(plot).ok_or("no improvement")?;
        if b.is_flooded(plot) {
            return Err("improvement flooded");
        }
        let friendly = b
            .owner(plot)
            .is_some_and(|owner| super::construction::friendly_territory(state, actor, owner));
        if action == BuilderAction::RemoveImprovement {
            if !rules.improvement(kind).removable
                || state.fallout(plot) > 0
                || (!friendly && b.improvement_owner(plot) != Some(actor))
            {
                return Err("cannot remove improvement");
            }
        } else {
            if !b.is_improvement_pillaged(plot) || (!friendly && b.owner(plot).is_some()) {
                return Err("cannot repair improvement");
            }
            if state.climate().disasters.drought_at(plot)
                && rules.improvement(kind).drought_vulnerable
            {
                return Err("improvement blocked by drought");
            }
        }
        return Ok(plan);
    }
    let def = rules.unit(u.kind);
    if b.owner(plot) != Some(actor) {
        return Err("requires a builder on an owned plot");
    }
    if action != BuilderAction::RemoveFeature && def.formation != c6_rules::FormationClass::Civilian
    {
        return Err("requires a civilian builder");
    }
    if b.improvement(plot).is_some() || b.has_goody(plot) || b.has_camp(plot) {
        return Err("remove improvement first");
    }
    if action == BuilderAction::PlantForest {
        if b.is_flooded(plot)
            || b.has_structure(plot)
            || b.natural_wonder(plot).is_some()
            || b.feature(plot) != c6_rules::Feature::None
            || !matches!(
                b.terrain(plot),
                c6_rules::Terrain::Grassland
                    | c6_rules::Terrain::Plains
                    | c6_rules::Terrain::Tundra
            )
        {
            return Err("cannot plant woods here");
        }
        let player = state.players().get(actor).ok_or("unknown owner")?;
        if b.resource(plot)
            .is_some_and(|k| state.sees_resource(player, rules.resource(k)))
        {
            return Err("visible resource");
        }
        if !can_plant_woods(rules, player) {
            return Err("missing planting civic");
        }
        return Ok(plan);
    }
    let harvest = harvest_at(rules, state, actor, plot, action)?;
    let chop = crate::diplomacy::congress::major_effects(state, actor)
        .and_then(|c| c.outcome(crate::state::congress::Target::Feature(b.feature(plot))));
    if action == BuilderAction::RemoveFeature && b.has_feature_been_added(plot) {
        return Ok(plan);
    }
    let scale = |v| harvest_amount(rules, state, actor, plan.city, v);
    plan.yields.food = scale(harvest.yields.food);
    plan.yields.production = scale(harvest.yields.production);
    plan.yields.gold = scale(harvest.yields.gold);
    harvest_rewards(
        rules,
        state,
        actor,
        action == BuilderAction::RemoveFeature && chop == Some(false),
        &mut plan.yields,
    );
    Ok(plan)
}

fn harvest_amount(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    city: c6_core::CityId,
    value: i32,
) -> i32 {
    if value == 0 {
        return 0;
    }
    let factor = 100 + 9 * progress_percent(rules, state, actor) as i32;
    // XP2 truncates the progression amount, applies game speed, then
    // rounds down again after applying the local harvest bonus.
    let bonus = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::City,
        c6_rules::Channel::HarvestPercent,
        &crate::modifiers::EvalContext::for_city(actor, city),
    );
    state.game_speed().adjust(value * factor / 10_000) * (100 + bonus) / 100 * 100
}

fn harvest_rewards(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    extra_gold: bool,
    yields: &mut c6_core::Yields,
) {
    let pct = crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::Player,
        c6_rules::Channel::HarvestFaith,
        &crate::modifiers::EvalContext::for_player(actor),
    );
    let harvested = yields.food + yields.production + yields.gold;
    yields.faith = harvested * pct / 100;
    if extra_gold {
        yields.gold += harvested;
    }
}

pub fn apply_builder_action(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,

    actor: PlayerId,
    mut plan: BuilderPlan,
) -> Option<crate::state::ProductionItem> {
    use super::construction::{LastCharge, spend_charge};
    let feature = world.state().board().feature(plan.plot);
    match plan.action {
        BuilderAction::CleanFallout => {
            world.set_fallout(plan.plot, 0);
            let u = world.state().units().get(plan.builder).unwrap();
            // ClearContamination keeps movement on a combat unit's last charge.
            let last = if rules.unit(u.kind).is_combat() {
                LastCharge::KeepMoves
            } else {
                LastCharge::Retire
            };
            spend_charge(rules, world, plan.builder, last);
            if !plan.city.is_none() {
                super::reassign_citizens(rules, world, plan.city);
            }
            return None;
        }
        BuilderAction::RepairImprovement => {
            world.set_improvement_pillaged(plan.plot, false);
            super::site_supply_changed(rules, world, plan.plot);
            if world
                .state()
                .board()
                .improvement(plan.plot)
                .is_some_and(|k| rules.improvement(k).renewable_power > 0)
            {
                super::power::free_source_changed(rules, world, plan.city);
            }
            crate::progression::boosts::improvement(rules, world, plan.plot, false);
        }
        BuilderAction::RemoveImprovement => {
            world.remove_improvement(rules, plan.plot);
            super::site_supply_changed(rules, world, plan.plot);
            // Disabled aircraft bases are resolved at the owner’s next activation.
        }
        BuilderAction::PlantForest => world.plant_forest(plan.plot),
        BuilderAction::RemoveFeature => world.chop_feature(plan.plot),
        BuilderAction::HarvestResource => {
            world.set_resource(plan.plot, c6_core::ResourceKind::NONE)
        }
    }
    // Only building a new improvement requests a full citizen reallocation.
    // A harvest that grows the city assigns the new citizen through AddGrowth.
    if matches!(
        plan.action,
        BuilderAction::RepairImprovement | BuilderAction::RemoveImprovement
    ) {
        crate::movement::finish_unit_moves(world, plan.builder);
        return None;
    }
    // Both XP2 RemoveFeature and HarvestResource settle yields before
    // spending the charge. A completed wonder can change the acting unit's
    // live charges. The rainforest production row precedes its food row.
    let finished = if plan.yields.production > 0 {
        super::credit_production(rules, world, plan.city, plan.yields.production)
    } else {
        None
    };
    // RemoveFeature::ObtainYield computes each row at the time of credit.
    // Production can finish research via a district Eureka before Food.
    if finished.is_some() && plan.action == BuilderAction::RemoveFeature && plan.yields.food > 0 {
        let (_, harvest) = rules
            .feature_removal
            .iter()
            .find(|(f, _)| *f == feature)
            .unwrap();
        plan.yields.food =
            harvest_amount(rules, world.state(), actor, plan.city, harvest.yields.food);
        let extra_gold = crate::diplomacy::congress::major_effects(world.state(), actor)
            .and_then(|c| c.outcome(crate::state::congress::Target::Feature(feature)))
            == Some(false);
        plan.yields.gold = 0;
        harvest_rewards(rules, world.state(), actor, extra_gold, &mut plan.yields);
    }
    if plan.yields.food > 0 {
        super::settlement::credit_food_with_rules(rules, world, plan.city, plan.yields.food);
    }
    if let Some(mut p) = world.player_mut(actor) {
        p.change_gold(i64::from(plan.yields.gold));
        p.change_faith(i64::from(plan.yields.faith));
    }
    let u = world.state().units().get(plan.builder).unwrap();
    // XP2 RemoveFeature checks combat status even while embarked.
    let last = if plan.action == BuilderAction::RemoveFeature && rules.unit(u.kind).is_combat() {
        LastCharge::FinishMoves
    } else {
        LastCharge::Retire
    };
    spend_charge(rules, world, plan.builder, last);
    finished
}
