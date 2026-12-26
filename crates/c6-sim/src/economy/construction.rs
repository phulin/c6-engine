//! Production eligibility, pricing, completion and builder improvements.

mod projects;
use super::{queue, reassign_citizens, stockpile};
use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{
    CityId, EntityId, ImprovementKind, MovementPoints, PlayerId, PlotId, UnitId, UnitKind,
};
use c6_rules::{Channel, CompiledRules, Domain, StockIds, TargetKind};
mod cost;
use c6_state::{GameState, ProductionItem, ProductionOrder, StandingOrder, Unit, WorldMut};
pub use cost::*;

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

    if let ProductionItem::Building(b) | ProductionItem::RepairBuilding(b) = item
        && b.index() < rules.buildings.len()
        && super::congress::banned(rules, state, player.id, b)
    {
        return Err("building banned by Congress");
    }
    let leader = rules.leader(player.leader);
    let has_building = |b| {
        city.has_operating_building(b)
            || leader.is_some_and(|l| city.has_operating_building(l.building(b)))
    };
    let district_available = |def: &c6_rules::BuildingDef| {
        city.districts.iter().any(|&id| {
            state.districts().get(id).is_some_and(|d| {
                (d.kind == def.district
                    || leader.is_some_and(|l| l.district(def.district) == d.kind))
                    && d.completed
                    && !d.pillaged
                    && state.fallout(d.plot) == 0
                    && !state.board().is_flooded(d.plot)
                    && !super::wonder_sites::occupied(rules, state, city.owner, d.plot)
            })
        })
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
            if super::wonder_sites::occupied(rules, state, city.owner, d.plot) {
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
            if !district_available(def) {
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
                || def.prereq_building.is_some_and(|b| !has_building(b))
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
            if def.domain == Domain::Sea && !super::placement::can_train_naval(rules, state, city) {
                return Err("naval unit requires coastal city or harbor");
            }
            Ok(())
        }
        ProductionItem::Building(kind) => {
            let def = rules.building(kind);
            if def.requires_adjacent_river && !state.board().has_any_river(city.plot) {
                return Err("city must be adjacent to a river");
            }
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
            if def.excludes.iter().any(|&other| {
                city.has_building(other)
                    || leader.is_some_and(|l| city.has_building(l.building(other)))
            }) {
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
            if !district_available(def) {
                return Err("missing required district");
            }
            Ok(())
        }
        ProductionItem::District { kind, plot } => {
            super::sites::district(rules, state, city, player, kind, Some(plot)).map(|_| ())
        }
        ProductionItem::Wonder { kind, plot } => {
            super::sites::wonder(rules, state, city, player, kind, plot)
        }
        ProductionItem::Project(kind) => {
            let def = rules.project(kind);
            if def.aid_score != 0 && !state.congress().can_send_aid(city.owner) {
                return Err("not participating in aid");
            }
            if let Some((event, _)) = def.competition
                && !state.congress().member(event, city.owner)
            {
                return Err("not participating in this competition");
            }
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
                if let c6_rules::PlantProject::Convert { create, .. } = plant
                    && state
                        .congress()
                        .outcome(c6_state::congress::Target::PowerPlant(create))
                        == Some(true)
                    && player.kind == c6_state::PlayerKind::Major
                {
                    return Err("power plant banned by Congress");
                }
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
                crate::progression::ages::settlement::building(rules, world, city_id, kind);
                crate::progression::boosts::building(rules, world, city_id, kind);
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
                p.set_governor_titles(p.governor_titles.saturating_add(1));
                if rules.government(p.government).tier == bdef.government_tier {
                    p.insert_government_legacy(p.government);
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
            if rules.district(kind).role == c6_rules::DistrictRole::DiplomaticQuarter
                && world
                    .state()
                    .board()
                    .geometry()
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .any(|adjacent| world.state().city_at_plot(adjacent).is_some())
                && let Some(mut p) = world.player_mut(owner)
            {
                p.set_envoys_available(p.envoys_available.saturating_add(1));
            }
            super::routes::automatic(rules, world, owner, plot);
            super::district_cost::refresh_type(rules, world, owner, kind);
            super::culture_bomb::trigger(rules, world, city_id, plot);
            crate::progression::ages::settlement::district(rules, world, owner, kind, plot);
            crate::diplomacy::quests::complete(
                rules,
                world,
                owner,
                c6_state::quests::Quest::ZoneDistrict(kind),
            );
            crate::progression::boosts::district(rules, world, owner, kind, plot);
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
            crate::progression::boosts::wonder(rules, world, owner, rules.wonder(kind).era);
            super::wonders::reward(rules, world, runtime, city_id, kind, plot);
            reassign_citizens(rules, world, city_id);
            crate::progression::ages::record_with_rules(
                rules,
                world,
                owner,
                crate::progression::ages::Moment::Wonder(rules.wonder(kind).era),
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
    grant_at_origin(rules, world, runtime, city_id, kind, None);
}

/// GrantFreeUnitInCity uses the player replacement and a freshly evaluated
/// military spawn point for each unit in a batch.
pub(super) fn grant_in_city(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city_id: CityId,
    kind: UnitKind,
) -> bool {
    let Some(city) = world.state().cities().get(city_id) else {
        return false;
    };
    let owner = city.owner;
    let leader = world
        .state()
        .players()
        .get(owner)
        .and_then(|p| rules.leader(p.leader));
    let kind = leader.map_or(kind, |l| l.unit(kind));
    let def = rules.unit(kind);
    let origin = (def.domain == Domain::Land
        && (def.melee > 0 || def.class == c6_rules::UnitClass::Support))
        .then(|| super::placement::military_origin(rules, world.state(), city, def));
    if grant_at_origin(rules, world, None, city_id, kind, origin).is_none() {
        return false;
    }
    record_training(rules, world, owner, kind);
    true
}

fn grant_at_origin(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: Option<&SimRuntime>,
    city_id: CityId,
    kind: UnitKind,
    origin: Option<PlotId>,
) -> Option<UnitId> {
    let Some(city) = world.state().cities().get(city_id) else {
        return None;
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
        agent.citizen = Some(crate::diplomacy::intelligence::citizen(
            rules, world, owner, false,
        ));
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
        return None;
    }
    let base = if def.domain == Domain::Air {
        let Some(base) = crate::combat::air::production_base(rules, world.state(), city_id) else {
            return None;
        };
        Some(base)
    } else {
        None
    };
    let city_plot = if def.domain == Domain::Sea {
        super::placement::naval_origin(rules, world.state(), city)
    } else {
        city_plot
    };
    let spawn_plot = origin.unwrap_or_else(|| {
        base.map_or_else(
            || {
                super::placement::choose_spawn_plot(
                    rules,
                    world.state(),
                    runtime,
                    owner,
                    kind,
                    city_plot,
                )
            },
            |(_, plot)| plot,
        )
    });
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
    let mut recruit = Unit {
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
    };
    if origin.is_some() && !crate::movement::placement::legal_here(rules, world.state(), &recruit) {
        let Some(free) =
            crate::movement::placement::alternate(rules, world.state(), &recruit, |_| false)
        else {
            return None;
        };
        recruit.plot = free;
        recruit.embarked = world.state().board().terrain(free).is_water()
            && !crate::movement::infrastructure::bridge(rules, world.state(), free);
    }
    let spawn_plot = recruit.plot;
    let unit = world.spawn_unit(recruit);
    let mut training = c6_rules::training::TrainingFlags::default();
    if let Some(c) = world.state().cities().get(city_id) {
        for i in c.buildings.iter_ones() {
            let b = &rules.buildings[i];
            if let Some(t) = b.training
                && c.has_operating_building(b.kind)
            {
                training.train(t, def);
            }
        }
    }
    if training != Default::default() {
        world.edit_unit_grants(unit, |g| g.training.merge(training));
    }
    crate::progression::unit_created(rules, world, unit);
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
        if def.promotion_class == c6_rules::UnitClass::Apostle {
            if world.state().players().get(owner).is_some_and(|p| {
                p.has_established_promotion(city_id, c6_rules::GovernorPromotion::PatronSaint)
            }) {
                world.edit_unit_grants(unit, |g| g.stored_promotions += 1);
            }
            crate::progression::choices::new_unit(rules, world, unit);
        }
        crate::progression::choices::offer(rules, world, unit);
    }
    if let Some((base, _)) = base {
        world.base_aircraft(unit, base);
    }
    Some(unit)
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
    if !capable || idef.tunnel || unit.charges == 0 || unit.movement.is_zero() {
        return Err("unit cannot build improvement");
    }
    if !workable_origin(state, unit.plot) {
        return Err("fallout prevents construction");
    }
    improvement_site(rules, state, actor, unit.plot, kind)
}

// XP2 checks the unit plot even for adjacent construction. Working
// fallout on a stock plot requires a valid owner.
pub(crate) fn workable_origin(state: &GameState, plot: PlotId) -> bool {
    state.fallout(plot) == 0 || state.board().owner(plot).is_some()
}

pub(super) fn friendly_territory(state: &GameState, actor: PlayerId, owner: PlayerId) -> bool {
    actor == owner
        || (state
            .players()
            .get(owner)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::CityState)
            && state.suzerain(owner) == Some(actor))
}

pub(crate) fn improvement_site(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    plot: PlotId,
    kind: ImprovementKind,
) -> Result<PlotId, &'static str> {
    let idef = rules.improvement(kind);
    let player = state.players().get(actor).ok_or("unknown player")?;
    if idef.civilization.is_some_and(|civ| {
        rules
            .leader(player.leader)
            .is_none_or(|l| l.civilization != civ)
    }) {
        return Err("improvement unavailable to this civilization");
    }
    if idef.adjacent_sea_resource {
        super::placement::sea_resource_site(rules, state, player, plot)?;
    }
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
    let valid_territory = if idef.neutral_site {
        b.owner(plot).is_none_or(|owner| owner == actor)
    } else {
        b.owner(plot)
            .is_some_and(|owner| friendly_territory(state, actor, owner))
    };
    if !valid_territory {
        return Err("improvement cannot be built in this territory");
    }
    if idef.engineer_only {
        if b.resource(plot)
            .is_some_and(|k| player.sees_resource(rules.resource(k)))
        {
            return Err("resource obstructs construction");
        }
        // A valid feature is checked before the terrain row. Volcanic
        // soil can host a silo or an airstrip even on a hill.
        match b.feature(plot) {
            c6_rules::Feature::VolcanicSoil if !idef.tunnel => (),
            c6_rules::Feature::None if !(b.is_hills(plot) && (idef.silo || idef.air_slots > 0)) => {
                ()
            }
            _ => return Err("unsuitable engineer site"),
        }
    }
    if state.city_at_plot(plot).is_some()
        || b.has_structure(plot)
        || b.improvement(plot).is_some()
        || b.has_camp(plot)
        || b.has_village(plot)
    {
        return Err("plot already has improvement or district");
    }
    if b.resource(plot)
        .and_then(|k| rules.resource(k).reveal_civic)
        .is_some_and(|k| player.has_civic(k))
    {
        return Err("excavate the site first");
    }
    if idef.requires_fissure != (b.feature(plot) == c6_rules::Feature::GeothermalFissure) {
        return Err("geothermal plants require a fissure and other improvements cannot replace it");
    }
    if idef.renewable_power > 0
        && !idef.requires_fissure
        && (b.is_hills(plot)
            || b.feature(plot) != c6_rules::Feature::None
            || b.resource(plot)
                .is_some_and(|k| player.sees_resource(rules.resource(k))))
    {
        return Err("requires clear flat land");
    }
    if idef.seaside_resort
        && (b.is_hills(plot)
            || !b.is_coastal_land(plot)
            || b.feature(plot) != c6_rules::Feature::None
            || crate::progression::parks::appeal(rules, state, plot) < 4)
    {
        return Err("requires flat breathtaking coast");
    }
    let matching_resource = b.resource(plot).is_some_and(|k| {
        let resource = rules.resource(k);
        player.sees_resource(resource) && resource.improvement_on(b.terrain(plot)) == kind
    });
    if idef.requires_resource && !matching_resource {
        return Err("missing resource");
    }
    if idef.requires_hills && !b.is_hills(plot) && !matching_resource {
        return Err("improvement requires hills");
    }
    let tbit = 1u8 << (b.terrain(plot) as u8);
    if idef.excludes_adjacent_copy
        && b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .any(|p| b.improvement(p) == Some(kind))
    {
        return Err("improvement cannot be adjacent to another of its kind");
    }
    if let Some(hills) = idef.clear_site_hills
        && ((b.is_hills(plot) && hills & tbit == 0)
            || b.feature(plot) != c6_rules::Feature::None
            || b.resource(plot)
                .is_some_and(|k| player.sees_resource(rules.resource(k))))
    {
        return Err("improvement requires clear terrain");
    }
    if (idef.allowed_terrains & tbit) == 0 {
        return Err("invalid terrain for improvement");
    }
    Ok(plot)
}

pub fn apply_build_improvement(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    builder_id: UnitId,
    plot: PlotId,
    kind: ImprovementKind,
) {
    let owner = world.state().units().get(builder_id).map(|u| u.owner);
    world.set_improvement_by(plot, kind, owner);
    if rules.improvement(kind).tunnel
        && let Some(actor) = owner
    {
        super::routes::tunnel(rules, ids, world, actor, plot);
    }
    let turns = rules.improvement(kind).grant_fortification;
    if turns != 0 {
        let targets: Vec<_> = world
            .state()
            .units()
            .iter()
            .filter_map(|(id, u)| {
                (u.plot == plot && rules.unit(u.kind).on_primary_layer()).then_some(id)
            })
            .collect();
        for id in targets {
            world.edit_unit(id, |u| u.fortified_turns = turns);
        }
    }
    if let Some(city) = world.state().board().city_owner(plot) {
        super::culture_bomb::trigger(rules, world, city, plot);
        reassign_citizens(rules, world, city);
    }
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
    let warrior = rules
        .leader(state.players().get(owner).and_then(|p| p.leader))
        .map_or(ids.warrior, |d| d.unit(ids.warrior));
    let item = ProductionItem::Unit(warrior);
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
    let melee =
        def.melee + crate::combat::melee_base_bonus(rules, world.state(), owner, def) as i16;
    if let Some(mut p) = world.player_mut(owner) {
        p.record_training(kind);
        if def.can_form_military_formation() && melee > p.highest_melee_strength {
            p.set_highest_melee_strength(melee);
        }
        if def.can_form_military_formation() && def.ranged > p.highest_ranged_strength {
            p.set_highest_ranged_strength(def.ranged);
        }
    }
}
