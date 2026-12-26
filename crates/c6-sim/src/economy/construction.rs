//! Production eligibility, pricing, completion and builder improvements.

mod projects;
use super::{queue, reassign_citizens, stockpile};
use crate::modifiers::{self, EvalContext};
use crate::movement;
use crate::runtime::SimRuntime;
use c6_core::EntityId;
use c6_core::{CityId, ImprovementKind, MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{Channel, CompiledRules, Domain, StockIds, TargetKind};
use c6_state::{GameState, ProductionItem, ProductionOrder, StandingOrder, Unit, WorldMut};

/// Production cost in hundredths for `item` for `player_id`.
pub fn production_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    player_id: PlayerId,
    item: ProductionItem,
) -> i32 {
    let player = state.players().get(player_id);
    match item {
        ProductionItem::RepairDistrict(id) => state.districts().get(id).map_or(0, |d| {
            let cost = super::district_cost::price(rules, state, player_id, d.kind, d.plot);
            super::district_cost::repair(cost)
        }),
        ProductionItem::RepairBuilding(kind) => {
            super::district_cost::repair(rules.building(kind).cost.max(1))
        }
        ProductionItem::Unit(kind) => {
            let def = rules.unit(kind);
            let built = player.map_or(0, |p| p.unit_built_count(kind)) as i32;
            (def.cost + def.cost_progression * built).max(1) * 100
        }
        ProductionItem::Building(kind) => rules.building(kind).cost.max(1) * 100,
        ProductionItem::District { kind, plot } => {
            super::district_cost::price(rules, state, player_id, kind, plot) * 100
        }
        ProductionItem::Wonder { kind, .. } => rules.wonder(kind).cost.max(1) * 100,
        ProductionItem::Project(kind) => {
            let def = rules.project(kind);
            let base = def.cost;
            let cost = if let Some(percent) = def.progress_target_percent {
                let progress = super::actions::progress_percent(rules, state, player_id) as i32;
                super::production::scaled_value(base, percent, progress)
            } else {
                base
            };
            cost.max(1) * 100
        }
    }
}

/// Use the owning city for variable building costs, including flood barriers.
pub fn city_production_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city: &c6_state::City,
    item: ProductionItem,
) -> i32 {
    if let ProductionItem::Project(k) = item
        && rules.project(k).repair_outer_defenses
    {
        return super::defenses::cost(state, city);
    }
    let base = production_cost_hundredths(rules, state, city.owner, item);
    if let ProductionItem::Building(k) = item
        && rules.building(k).blocks_coastal_flooding
    {
        return base * crate::climate::coast::multiplier(state, city);
    }
    base
}

/// Gold purchase cost in hundredths (`4x` production cost, discounted by modifiers).
pub fn gold_purchase_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
) -> Option<i64> {
    match item {
        ProductionItem::Unit(k) if rules.units.get(k.index()).is_none_or(|d| d.flags.spy) => None,
        ProductionItem::Building(k) if rules.buildings.get(k.index())?.blocks_coastal_flooding => {
            None
        }
        ProductionItem::Unit(_) | ProductionItem::Building(_) => {
            let owner = state.cities().get(city_id)?.owner;
            if !stockpile::can_purchase(rules, state, state.players().get(owner)?, city_id, item) {
                return None;
            }
            let prod = production_cost_hundredths(rules, state, owner, item) as i64;
            let mut ctx = EvalContext::for_city(owner, city_id);
            let unit_discount = if let ProductionItem::Unit(k) = item {
                ctx.target_unit_kind = Some(k);
                modifiers::sum_i32(
                    rules,
                    state,
                    TargetKind::City,
                    Channel::UnitPurchaseDiscount,
                    &ctx,
                )
            } else {
                0
            };
            let disc = modifiers::sum_i32(
                rules,
                state,
                TargetKind::City,
                Channel::PurchaseDiscountPercent,
                &ctx,
            )
            .saturating_add(unit_discount) as i64;
            let gold = (prod * 4 * (100 - disc) / 10000).max(1);
            Some((gold - gold % 5) * 100)
        }
        _ => None,
    }
}

/// Check if `city_id` is legally allowed to produce/queue `item`.
pub fn can_produce(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
) -> Result<(), &'static str> {
    check_item(rules, state, city_id, item, OrderCheck::New)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OrderCheck {
    New,
    Front,
    Continuing,
}

pub(super) fn check_item(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
    check: OrderCheck,
) -> Result<(), &'static str> {
    let city = state.cities().get(city_id).ok_or("unknown city")?;
    let player = state.players().get(city.owner).ok_or("unknown owner")?;

    let leader = rules.leader(player.leader);
    let has_building = |b| {
        city.has_operating_building(b)
            || leader.is_some_and(|l| city.has_operating_building(l.building(b)))
    };
    let prerequisites_met = |def: &c6_rules::BuildingDef| {
        def.prereq_building.is_none_or(|b| {
            has_building(b) || def.alternative_prereqs.iter().any(|&k| has_building(k))
        })
    };
    match item {
        ProductionItem::Unit(kind) if kind.index() >= rules.units.len() => Err("unknown unit"),
        ProductionItem::Building(kind) if kind.index() >= rules.buildings.len() => {
            Err("unknown building")
        }
        ProductionItem::District { kind, .. } if kind.index() >= rules.districts.len() => {
            Err("unknown district")
        }
        ProductionItem::Wonder { kind, .. } if kind.index() >= rules.wonders.len() => {
            Err("unknown wonder")
        }
        ProductionItem::Project(kind) if kind.index() >= rules.projects.len() => {
            Err("unknown project")
        }
        ProductionItem::RepairDistrict(id) => {
            let d = state
                .districts()
                .get(id)
                .filter(|d| d.city == city_id && d.pillaged)
                .ok_or("no pillaged district in this city")?;
            if state.board().is_flooded(d.plot) {
                return Err("district flooded");
            }
            if state.fallout(d.plot) > 0 {
                return Err("contaminated district");
            }
            if state
                .units()
                .iter()
                .any(|(_, u)| u.plot == d.plot && state.is_at_war(player.id, u.owner))
            {
                return Err("district occupied by enemy");
            }
            Ok(())
        }
        ProductionItem::RepairBuilding(kind) => {
            let def = rules
                .buildings
                .get(kind.index())
                .ok_or("unknown building")?;
            if !city.pillaged_buildings.contains(kind.index()) {
                return Err("building is not pillaged");
            }
            if !city.districts.iter().any(|&id| {
                state.districts().get(id).is_some_and(|d| {
                    (d.kind == def.district
                        || leader.is_some_and(|l| l.district(def.district) == d.kind))
                        && d.completed
                        && !d.pillaged
                        && state.fallout(d.plot) == 0
                        && !state.board().is_flooded(d.plot)
                })
            }) {
                return Err("repair district first");
            }
            if !prerequisites_met(def) {
                return Err("repair prerequisite first");
            }
            Ok(())
        }
        ProductionItem::Unit(kind) => {
            let def = rules.unit(kind);
            if leader.is_some_and(|l| l.unit(kind) != kind)
                || !def.trainable()
                || (def.flags.major_civ_only && player.kind != c6_state::PlayerKind::Major)
                || !crate::progression::archaeology::can_train(rules, state, city, kind)
                || (def.flags.can_found_city
                    && crate::lifecycle::settlement_disabled(rules, state, city.owner))
                || (def.flags.unique && !player.unique_units.contains(kind.index()))
            {
                return Err("unit cannot be trained via production");
            }
            if let Some(t) = def.prereq_tech
                && !player.has_tech(t)
            {
                return Err("missing prerequisite technology");
            }
            if let Some(c) = def.prereq_civic
                && !player.has_civic(c)
            {
                return Err("missing prerequisite civic");
            }
            if def.flags.spy
                && player.espionage.spies.iter().flatten().count()
                    >= crate::espionage::capacity(rules, state, player)
            {
                return Err("no available spy slot");
            }
            if let Some(obs) = def.obsolete_tech
                && player.has_tech(obs)
            {
                return Err("unit is obsolete");
            }
            if def.population_cost > 0 && city.population <= def.population_cost as u16 {
                return Err("city population too low");
            }
            if !stockpile::can_start(rules, state, player, city, item, check) {
                return Err("insufficient strategic resource");
            }
            if def.domain == Domain::Air
                && crate::combat::air::production_base(rules, state, city_id).is_none()
            {
                return Err("no available aircraft base");
            }
            if def.domain == Domain::Sea {
                let has_coast_or_harbor = state.board().is_coastal_land(city.plot)
                    || city.districts.iter().any(|&did| {
                        state
                            .districts()
                            .get(did)
                            .is_some_and(|d| d.completed && rules.district(d.kind).coastal_only)
                    });
                if !has_coast_or_harbor {
                    return Err("naval unit requires coastal city or harbor");
                }
            }
            Ok(())
        }
        ProductionItem::Building(kind) => {
            let def = rules.building(kind);
            if def.defense > 0 && super::defenses::urban(rules, state, city) > 0 {
                return Err("urban defenses replace walls");
            }
            if def
                .prereq_building
                .is_some_and(|b| rules.building(b).outer_defense_hp > 0)
                && super::defenses::damage(state, city) > 0
            {
                return Err("damaged outer defenses");
            }
            if def.blocks_coastal_flooding
                && !city.territory.iter().any(|&p| {
                    state.board().lowland(p).is_some()
                        && !state.board().is_submerged(p)
                        && state.board().city_owner(p) == Some(city_id)
                })
            {
                return Err("no remaining coastal lowland");
            }
            if def.government_tier > rules.government(player.government).tier {
                return Err("higher government tier required");
            }
            if leader.is_some_and(|l| l.building(kind) != kind) {
                return Err("replaced by civilization unique");
            }
            if def.unique && !player.unique_buildings.contains(kind.index()) {
                return Err("unique building unavailable");
            }
            if def.excludes.iter().any(|&other| city.has_building(other)) {
                return Err("mutually exclusive building");
            }
            if def.worship {
                let worship = city
                    .majority_religion()
                    .and_then(|id| state.religions().get(id))
                    .and_then(|rel| rel.worship)
                    .and_then(|id| rules.belief(id).worship_building);
                if worship != Some(kind)
                    || city
                        .buildings
                        .iter_ones()
                        .any(|i| rules.buildings[i].worship)
                {
                    return Err("worship building unavailable for this religion");
                }
            }
            if def.palace || def.cost <= 0 {
                return Err("building cannot be constructed");
            }
            if def.plant.is_some()
                && city
                    .buildings
                    .iter_ones()
                    .any(|i| rules.buildings[i].plant.is_some())
            {
                return Err("city already has a power plant");
            }
            if city.has_building(kind) {
                return Err("building already constructed");
            }
            if let Some(t) = def.prereq_tech
                && !player.has_tech(t)
            {
                return Err("missing prerequisite technology");
            }
            if let Some(c) = def.prereq_civic
                && !player.has_civic(c)
            {
                return Err("missing prerequisite civic");
            }
            if !prerequisites_met(def) {
                return Err("missing prerequisite building");
            }
            let has_dist = city.districts.iter().any(|&did| {
                state.districts().get(did).is_some_and(|d| {
                    (d.kind == def.district
                        || leader.is_some_and(|l| l.district(def.district) == d.kind))
                        && d.completed
                        && !d.pillaged
                        && state.fallout(d.plot) == 0
                        && !state.board().is_flooded(d.plot)
                })
            });
            if !has_dist {
                return Err("missing required district");
            }
            Ok(())
        }
        ProductionItem::District { kind, plot } => {
            super::sites::district(rules, state, city, player, kind, Some(plot)).map(|_| ())
        }
        ProductionItem::Wonder { kind, plot } => {
            super::sites::wonder(rules, state, city, player, kind, Some(plot)).map(|_| ())
        }
        ProductionItem::Project(kind) => {
            let def = rules.project(kind);
            if def.repair_outer_defenses {
                super::defenses::eligible(state, city)?;
            }
            if def.prereq_civic.is_some_and(|c| !player.has_civic(c)) {
                return Err("missing prerequisite civic");
            }
            if let Some(t) = def.prereq_tech
                && !player.has_tech(t)
            {
                return Err("missing prerequisite technology");
            }
            let has_dist = city.districts.iter().any(|&did| {
                state.districts().get(did).is_some_and(|d| {
                    (d.kind == def.district
                        || leader.is_some_and(|l| l.district(def.district) == d.kind))
                        && d.completed
                        && !d.pillaged
                        && state.fallout(d.plot) == 0
                })
            });
            if let Some(plant) = def.plant {
                projects::eligible(city, plant)?;
            }
            if !has_dist {
                return Err("missing required district for project");
            }
            if def.once_per_player
                && player.cities.iter().any(|&id| {
                    id != city_id
                        && state
                            .cities()
                            .get(id)
                            .and_then(|c| c.active_order())
                            .is_some_and(|o| o.item == item)
                })
            {
                return Err("project already underway in another city");
            }
            if let Some(weapon) = def.weapon {
                use c6_rules::WeaponProject::*;
                match weapon {
                    Unlock(d) if player.arsenal.weapon_programs[d as usize] => {
                        return Err("program already completed");
                    }
                    Produce(d, _) if !player.arsenal.weapon_programs[d as usize] => {
                        return Err("missing weapons program");
                    }
                    _ => {}
                }
            }
            if !stockpile::can_start(rules, state, player, city, item, check) {
                return Err("insufficient strategic resource");
            }
            if let Some(mission) = def.space {
                crate::progression::space::can_launch(player, mission)?;
            }
            Ok(())
        }
    }
}

/// Faith purchase validation & cost for religious units (Missionary, Apostle).
pub fn faith_purchase_cost_hundredths(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    unit_kind: UnitKind,
) -> Result<i64, &'static str> {
    let city = state.cities().get(city_id).ok_or("unknown city")?;
    let def = rules
        .units
        .get(unit_kind.index())
        .ok_or("unknown faith unit")?;
    let p = state.players().get(city.owner).ok_or("unknown player")?;
    if def.prereq_tech.is_some_and(|t| !p.has_tech(t))
        || def.prereq_civic.is_some_and(|c| !p.has_civic(c))
        || (def.flags.unique && !p.unique_units.contains(unit_kind.index()))
    {
        return Err("missing faith purchase prerequisite");
    }
    if def.flags.requires_inquisition && !p.launched_inquisition {
        return Err("requires an inquisition");
    }
    if let Some(required) = def.faith_building
        && !city.buildings.iter_ones().any(|i| {
            !city.pillaged_buildings.contains(i)
                && (rules.buildings[i].kind == required
                    || rules.buildings[i].replaces == Some(required))
        })
    {
        return Err("missing religious building");
    }
    if def.promotion_class == c6_rules::UnitClass::Monk {
        let mut ctx = EvalContext::for_city(city.owner, city_id);
        ctx.target_unit_kind = Some(unit_kind);
        if !modifiers::has_flag(rules, state, c6_rules::RuleFlag::FaithUnit, &ctx) {
            return Err("monastery requires Warrior Monks and a Temple");
        }
    }
    if !stockpile::can_purchase(rules, state, p, city_id, ProductionItem::Unit(unit_kind)) {
        return Err("insufficient strategic resource");
    }
    if def.faith_cost <= 0 {
        let mut ctx = EvalContext::for_city(city.owner, city_id);
        ctx.target_unit_kind = Some(unit_kind);
        if !modifiers::has_flag(rules, state, c6_rules::RuleFlag::FaithUnit, &ctx) {
            return Err("unit cannot be purchased with faith");
        }
        can_produce(rules, state, city_id, ProductionItem::Unit(unit_kind))?;
    }
    if def.religious_strength > 0 {
        let has_holy_site = city.districts.iter().any(|&did| {
            state.districts().get(did).is_some_and(|d| {
                d.completed
                    && !d.pillaged
                    && rules.district(d.kind).role == c6_rules::DistrictRole::HolySite
            })
        });
        if !has_holy_site {
            return Err("requires completed Holy Site");
        }
        if city.majority_religion().is_none() {
            return Err("city has no majority religion");
        }
    }
    let discount = if def.religious_strength > 0 {
        modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::FaithPurchaseDiscount,
            &EvalContext::for_city(city.owner, city_id),
        )
        .clamp(0, 100)
    } else {
        0
    };
    let mut ctx = EvalContext::for_city(city.owner, city_id);
    ctx.target_unit_kind = Some(unit_kind);
    let discount = discount
        + modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::UnitPurchaseDiscount,
            &ctx,
        );
    let production = i64::from(def.cost)
        + i64::from(p.unit_built_count(unit_kind)) * i64::from(def.cost_progression);
    let faith = (2 * production * i64::from(100 - discount) / 100).max(1);
    Ok((faith - faith % 5) * 100)
}

/// Complete an immediate purchase or project outside a production queue.
pub fn complete_item(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    item: ProductionItem,
) {
    let Some(city) = world.state().cities().get(city_id) else {
        return;
    };
    let owner = city.owner;
    let Some(player) = world.state().players().get(owner) else {
        return;
    };
    if !stockpile::can_purchase(rules, world.state(), player, city_id, item) {
        return;
    }
    if let ProductionItem::Project(k) = item
        && let Some(mission) = rules.project(k).space
        && crate::progression::space::can_launch(player, mission).is_err()
    {
        return;
    }
    stockpile::spend(rules, world, owner, city_id, item);
    finish_funded(rules, world, runtime, city_id, item);
}

pub(super) fn finish_funded(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    item: ProductionItem,
) {
    let Some(city) = world.state().cities().get(city_id) else {
        return;
    };
    let owner = city.owner;

    match item {
        ProductionItem::RepairDistrict(id) => world.edit_district(id, |d| d.pillaged = false),
        ProductionItem::RepairBuilding(kind) => world.add_city_building(city_id, kind),
        ProductionItem::Unit(kind) => {
            let def = rules.unit(kind);
            if def.population_cost > 0 {
                crate::progression::religion::benefits::change(rules, world, city_id, |c| {
                    c.population = c
                        .population
                        .saturating_sub(def.population_cost as u16)
                        .max(1);
                });
            }
            grant_unit(rules, world, Some(runtime), city_id, kind);
            record_training(rules, world, owner, kind);
        }
        ProductionItem::Building(kind) => {
            let bdef = rules.building(kind);
            let first_build = !city.has_building(kind);
            world.add_city_building(city_id, kind);
            if first_build {
                if bdef.plant.as_ref().is_some_and(|plant| plant.reactor) {
                    projects::register(rules, world, city_id, kind);
                }
                crate::progression::ages::quests::building(rules, world, owner, bdef);
                if let Some(d) = rules.archaeology.filter(|d| d.museum == kind) {
                    crate::progression::boost_civic(rules, world, owner, d.history);
                }
            }
            if bdef.blocks_coastal_flooding {
                crate::climate::coast::clear_floods(world, city_id);
            }
            if first_build && let Some(unit) = bdef.free_unit {
                grant_unit(rules, world, Some(runtime), city_id, unit);
            }
            if bdef.government_tier > 0
                && let Some(mut p) = world.player_mut(owner)
            {
                p.governor_titles = p.governor_titles.saturating_add(1);
                if rules.government(p.government).tier == bdef.government_tier {
                    let index = p.government.index();
                    p.government_legacies.insert(index);
                }
            }
            if bdef.outer_defense_hp > 0 {
                world.edit_city(city_id, |c| {
                    let add = bdef.outer_defense_hp as i16;
                    c.outer_max_hp = c.outer_max_hp.saturating_add(add);
                    c.outer_hp = c.outer_hp.saturating_add(add);
                });
            }
        }
        ProductionItem::District { kind, plot } => {
            let id = queue::reserve_district(rules, world, city_id, kind, plot);
            world.edit_district(id, |d| {
                d.completed = true;
                d.suspended_progress = 0;
                d.suspended_fraction = 0;
            });
            super::district_cost::refresh_type(rules, world, owner, kind);
            super::culture_bomb::trigger(rules, world, city_id, plot);
            if rules.district(kind).specialty {
                crate::progression::ages::record_with_rules(
                    rules,
                    world,
                    owner,
                    crate::progression::ages::Moment::SpecialtyDistrict,
                );
            }
        }
        ProductionItem::Wonder { kind, plot } => {
            super::wonder_construction::finish(rules, world, city_id, kind, plot);
            super::wonders::reward(rules, world, city_id, kind);
            reassign_citizens(rules, world, city_id);
            crate::progression::ages::record_with_rules(
                rules,
                world,
                owner,
                crate::progression::ages::Moment::Wonder,
            );
        }
        ProductionItem::Project(kind) => {
            projects::finish(rules, world, runtime, city_id, owner, kind);
        }
    }
}

/// Spawn a unit without charging population, resources or production.
pub(crate) fn grant_unit(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: Option<&SimRuntime>,
    city_id: CityId,
    kind: UnitKind,
) {
    let Some(city) = world.state().cities().get(city_id) else {
        return;
    };
    let (owner, city_plot) = (city.owner, city.plot);
    let def = rules.unit(kind);
    let promotion = world
        .state()
        .diplomacy()
        .ally_at_level(owner, c6_rules::Alliance::Military, 3)
        .is_some();
    if def.flags.spy {
        let mut agent = c6_state::espionage::Spy::default();
        let mut ctx = EvalContext::for_player(owner);
        ctx.target_unit_kind = Some(kind);
        if promotion
            || modifiers::has_flag(
                rules,
                world.state(),
                c6_rules::RuleFlag::FreePromotion,
                &ctx,
            )
        {
            agent.choices = crate::progression::choices::spy(rules, world, owner, kind);
        }
        world.edit_spies(owner, |spies| {
            if let Some(slot) = spies.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(agent);
            } else {
                spies.push(Some(agent));
            }
        });
        return;
    }
    let base = if def.domain == Domain::Air {
        let Some(base) = crate::combat::air::production_base(rules, world.state(), city_id) else {
            return;
        };
        Some(base)
    } else {
        None
    };
    let spawn_plot = base.map_or_else(
        || choose_spawn_plot(rules, world.state(), runtime, owner, kind, city_plot),
        |(_, plot)| plot,
    );
    let extra_charges = if def.flags.can_improve {
        let ctx = EvalContext::for_city(owner, city_id);
        modifiers::sum_i32(
            rules,
            world.state(),
            TargetKind::Player,
            Channel::BuilderCharges,
            &ctx,
        )
        .max(0) as u8
    } else if def.flags.can_spread_religion || def.flags.requires_inquisition {
        let mut ctx = EvalContext::for_city(owner, city_id);
        ctx.target_unit_kind = Some(kind);
        modifiers::sum_i32(
            rules,
            world.state(),
            TargetKind::Player,
            Channel::SpreadCharges,
            &ctx,
        )
        .max(0) as u8
    } else {
        0
    };
    let max_mp = MovementPoints::from_whole(def.base_movement as u32);
    let unit_religion = if def.religious_strength > 0 {
        world
            .state()
            .cities()
            .get(city_id)
            .and_then(|c| c.majority_religion())
    } else {
        None
    };
    let unit = world.spawn_unit(Unit {
        id: UnitId::NONE,
        tribe: None,
        owner,
        kind,
        plot: spawn_plot,
        hp: Unit::MAX_HP,
        movement: max_mp,
        movement_start: max_mp,
        has_moved: false,
        attacks_remaining: u8::from(def.is_combat() || def.flags.theological_attack),
        charges: def.charges.saturating_add(extra_charges),
        xp: 0,
        level: 0,
        promotions: Default::default(),
        promotion_choices: None,
        formation: Default::default(),
        exit_cost: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        standing_order: StandingOrder::None,
        acted_this_turn: false,
        religion: unit_religion,
    });
    crate::traits::grant_researched_promotions(rules, world, unit);
    crate::progression::archaeology::assign(rules, world, city_id, kind, unit);
    crate::world::activate_site(rules, world, spawn_plot, Some(unit));
    if promotion && def.is_combat() && def.promotion_class != c6_rules::UnitClass::GiantDeathRobot {
        world.edit_unit(unit, |u| u.xp = u.xp_for_next_level());
    }
    if def.melee > 0 {
        world.observe_armies(owner, &[unit], false);
    }
    if matches!(
        def.promotion_class,
        c6_rules::UnitClass::RockBand | c6_rules::UnitClass::Apostle
    ) {
        crate::progression::choices::offer(rules, world, unit);
    }
    if let Some((base, _)) = base {
        world.base_aircraft(unit, base);
    }
}

fn choose_spawn_plot(
    rules: &CompiledRules,
    state: &GameState,
    runtime: Option<&SimRuntime>,
    owner: PlayerId,
    kind: UnitKind,
    city_plot: PlotId,
) -> PlotId {
    let def = rules.unit(kind);
    let can_stand = |p: PlotId| -> bool {
        let terrain_ok = match def.domain {
            Domain::Land => state.board().is_passable_land(p),
            Domain::Sea => state.board().is_navigable_water(p) || p == city_plot,
            Domain::Air => true,
        };
        terrain_ok
            && !match runtime {
                Some(index) => movement::has_friendly_formation_conflict(
                    rules, state, index, owner, def, p, None,
                ),
                // A chain of rewards can spawn several units before the spatial sync.
                None => state.players().get(owner).is_some_and(|player| {
                    player
                        .units
                        .iter()
                        .filter_map(|&id| state.units().get(id))
                        .any(|u| u.plot == p && rules.unit(u.kind).stack_bit() == def.stack_bit())
                }),
            }
    };
    if can_stand(city_plot) {
        return city_plot;
    }
    for n in state.board().geometry().neighbors_raw(city_plot) {
        if let Some(p) = n.into_option()
            && can_stand(p)
        {
            return p;
        }
    }
    city_plot
}

/// Check if a builder can build `improvement` on its current plot.
pub fn can_build_improvement(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    builder_id: UnitId,
    kind: ImprovementKind,
) -> Result<PlotId, &'static str> {
    let unit = state.units().get(builder_id).ok_or("unknown unit")?;
    if unit.owner != actor {
        return Err("unit not owned");
    }
    let udef = rules.unit(unit.kind);
    let idef = rules
        .improvements
        .get(kind.index())
        .ok_or("unknown improvement")?;
    let capable = if idef.engineer_only {
        udef.flags.engineer
    } else {
        udef.flags.can_improve
    };
    if !capable || unit.charges == 0 || unit.movement.is_zero() {
        return Err("unit cannot build improvement");
    }
    improvement_site(rules, state, actor, unit.plot, kind)
}
pub(super) fn improvement_site(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    plot: PlotId,
    kind: ImprovementKind,
) -> Result<PlotId, &'static str> {
    let idef = rules.improvement(kind);
    let player = state.players().get(actor).ok_or("unknown player")?;
    if let Some(t) = idef.prereq_tech
        && !player.has_tech(t)
    {
        return Err("missing prerequisite technology");
    }
    if let Some(c) = idef.prereq_civic
        && !player.has_civic(c)
    {
        return Err("missing prerequisite civic");
    }
    let b = state.board();
    if b.natural_wonder(plot).is_some() {
        return Err("natural wonder");
    }
    if b.is_flooded(plot) || b.feature(plot) == c6_rules::Feature::Ice {
        return Err("flooded or frozen plot");
    }
    if idef.drought_vulnerable && state.climate().disasters.drought_at(plot) {
        return Err("improvement blocked by drought");
    }
    if state.in_park(plot) {
        return Err("protected national park");
    }
    if idef.air_slots > 0 {
        crate::combat::air::validate_strip(rules, state, actor, plot)?;
    } else if b.owner(plot) != Some(actor) {
        return Err("plot must be inside own territory");
    }
    if b.has_structure(plot) || b.improvement(plot).is_some() {
        return Err("plot already has improvement or district");
    }
    if b.resource(plot)
        .and_then(|k| rules.resource(k).reveal_civic)
        .is_some_and(|k| player.has_civic(k))
    {
        return Err("excavate the site first");
    }
    if idef.seaside_resort
        && (b.is_hills(plot)
            || !b.is_coastal_land(plot)
            || b.feature(plot) != c6_rules::Feature::None
            || crate::progression::parks::appeal(rules, state, plot) < 4)
    {
        return Err("requires flat breathtaking coast");
    }
    if idef.requires_resource
        && !b
            .resource(plot)
            .is_some_and(|r| rules.resource(r).improvement == kind)
    {
        return Err("missing resource");
    }
    if idef.requires_hills && !b.is_hills(plot) {
        // Mines can also be built on flat tiles if the tile has a mine resource (iron/diamonds).
        let res_ok = b
            .resource(plot)
            .is_some_and(|rk| rules.resource(rk).improvement == kind);
        if !res_ok {
            return Err("improvement requires hills");
        }
    }
    let tbit = 1u8 << (b.terrain(plot) as u8);
    if (idef.allowed_terrains & tbit) == 0 {
        return Err("invalid terrain for improvement");
    }
    Ok(plot)
}

pub fn apply_build_improvement(
    world: &mut WorldMut<'_>,
    builder_id: UnitId,
    plot: PlotId,
    kind: ImprovementKind,
) {
    let owner = world.state().units().get(builder_id).map(|u| u.owner);
    world.set_improvement_by(plot, kind, owner);
    consume_builder_charge(world, builder_id);
}

pub fn consume_builder_charge(world: &mut WorldMut<'_>, builder_id: UnitId) {
    let mut remove = false;
    world.edit_unit(builder_id, |u| {
        u.charges = u.charges.saturating_sub(1);
        u.movement = MovementPoints::ZERO;
        u.acted_this_turn = true;
        if u.charges == 0 {
            remove = true;
        }
    });
    if remove {
        world.remove_unit(builder_id);
    }
}

/// Set default production order for a newly founded city (helper for initial setup).
pub fn default_opening_order(
    rules: &CompiledRules,
    state: &GameState,
    city_id: CityId,
    ids: StockIds,
) -> ProductionOrder {
    let owner = state.cities().get(city_id).unwrap().owner;
    let item = ProductionItem::Unit(ids.warrior);
    let cost = production_cost_hundredths(rules, state, owner, item);
    ProductionOrder {
        item,
        progress: 0,
        fraction: 0,
        cost,
    }
}

pub(crate) fn record_training(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    owner: c6_core::PlayerId,
    kind: UnitKind,
) {
    let def = rules.unit(kind);
    if let Some(mut p) = world.player_mut(owner) {
        if let Some(slot) = p.unit_counts.get_mut(kind.index()) {
            *slot = slot.saturating_add(1);
        }
        if def.can_form_military_formation() && def.melee > p.highest_melee_strength {
            p.highest_melee_strength = def.melee;
        }
        if def.can_form_military_formation() && def.ranged > p.highest_ranged_strength {
            p.highest_ranged_strength = def.ranged;
        }
    }
}
