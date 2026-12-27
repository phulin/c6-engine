//! Production eligibility, pricing, completion and builder improvements.

mod improvements;
mod projects;
use super::{queue, reassign_citizens, stockpile};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{CityId, EntityId, MovementPoints, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{Channel, CompiledRules, Domain, StockIds, TargetKind};
pub use improvements::*;
mod cost;
use c6_state::{GameState, ProductionItem, ProductionOrder, StandingOrder, Unit, WorldMut};
pub use cost::*;

mod training;
pub use training::trainable_unit_type;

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
        ProductionItem::Unit(kind) | ProductionItem::Formation { kind, .. }
            if kind.index() >= rules.units.len() =>
        {
            Err("unknown unit")
        }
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
        ProductionItem::Unit(_) | ProductionItem::Formation { .. } => {
            training::check(rules, state, city, player, item, check, has_building)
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
            if def.government_tier
                > rules
                    .governments
                    .get(player.government.index())
                    .map_or(0, |g| g.tier)
            {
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
            if plot.index() >= state.board().plot_count() {
                return Err("unknown district plot");
            }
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
                if let Some(required) = def.prerequisite
                    && let Some(Unlock(program)) = rules.project(required).weapon
                    && !player.arsenal.weapon_programs[program as usize]
                {
                    return Err("missing prerequisite project");
                }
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

/// The building-completion grant is based on the nominal production cost,
/// independently of purchase currency, discounts or accumulated progress.
pub(crate) fn create_building(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::BuildingKind,
) {
    let c = world.state().cities().get(city).unwrap();
    let owner = c.owner;
    let d = rules.building(kind);
    let new = !c.has_building(kind);
    if new && gossip::current(rules, world.state(), owner, d.prereq_tech, d.prereq_civic) {
        gossip::notify(
            world,
            Gossip::Building(city, c6_state::works::Venue::Building(kind)),
            owner,
            None,
        );
    }
    if new
        && world
            .state()
            .has_city_state_bonus(owner, c6_rules::CityState::Ayutthaya)
    {
        let cost = world.state().game_speed().adjust(rules.building(kind).cost);
        crate::progression::credit_culture(rules, world, owner, cost * 10);
    }
    world.add_city_building(city, kind);
    let bdef = rules.building(kind);
    if bdef.outer_defense_hp > 0 {
        world.edit_city(city, |c| {
            let add = bdef.outer_defense_hp as i16;
            c.outer_max_hp = c.outer_max_hp.saturating_add(add);
            c.outer_hp = c.outer_hp.saturating_add(add);
        });
    }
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
        ProductionItem::Unit(kind) | ProductionItem::Formation { kind, .. } => {
            let def = rules.unit(kind);
            if def.population_cost > 0 {
                crate::progression::religion::benefits::change(rules, world, city_id, |c| {
                    c.population = c
                        .population
                        .saturating_sub(def.population_cost as u16)
                        .max(1);
                });
            }
            grant_formation(rules, world, Some(runtime), city_id, kind, item.rank());
            record_training(rules, world, owner, kind);
        }
        ProductionItem::Building(kind) => {
            let bdef = rules.building(kind);
            let first_build = !city.has_building(kind);
            create_building(rules, world, city_id, kind);
            if first_build {
                let faith = modifiers::sum_i32(
                    rules,
                    world.state(),
                    TargetKind::City,
                    Channel::FaithOnBuildingPercent,
                    &EvalContext::for_city(owner, city_id),
                );
                if faith > 0 {
                    let cost = world.state().game_speed().adjust(bdef.cost);
                    *world.player_mut(owner).unwrap().faith_mut() +=
                        i64::from(cost) * i64::from(faith);
                }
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
            if first_build
                && bdef.government_tier > 0
                && let Some(mut p) = world.player_mut(owner)
            {
                p.grant_plaza_title(Some(kind));
                if p.government.is_some()
                    && rules.government(p.government).tier == bdef.government_tier
                {
                    p.insert_government_legacy(p.government);
                }
            }
        }
        ProductionItem::District { kind, plot } => {
            let id = queue::reserve_district(rules, world, city_id, kind, plot);
            world.edit_district(id, |d| {
                d.completed = true;
                d.suspended_progress = 0;
                d.suspended_fraction = 0;
            });
            let d = rules.district(kind);
            if d.role != c6_rules::DistrictRole::Center
                && gossip::current(rules, world.state(), owner, d.prereq_tech, d.prereq_civic)
            {
                gossip::notify(world, Gossip::District(city_id, kind), owner, None);
            }
            if rules.district(kind).role == c6_rules::DistrictRole::Government
                && let Some(mut p) = world.player_mut(owner)
            {
                p.grant_plaza_title(None);
            }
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
            crate::world::starting_buildings(rules, world, city_id, kind);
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
            crate::traits::first_district(rules, world, runtime, owner, city_id, kind);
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
            let def = rules.wonder(kind);
            if gossip::current(
                rules,
                world.state(),
                owner,
                def.prereq_tech,
                def.prereq_civic,
            ) {
                gossip::notify(
                    world,
                    Gossip::Building(city_id, c6_state::works::Venue::Wonder(kind)),
                    owner,
                    None,
                );
            }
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

mod grants;
pub(crate) use grants::{grant_formation, grant_founding, grant_in_city, grant_unit};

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
    // XP2 counts the first construction globally, not the first per player.
    if gossip::current(
        rules,
        world.state(),
        owner,
        def.prereq_tech,
        def.prereq_civic,
    ) && !world
        .state()
        .players()
        .iter()
        .any(|(_, p)| p.unit_built_count(kind) != 0)
    {
        gossip::notify(world, Gossip::Trained(kind), owner, None);
    }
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
