//! Production eligibility, pricing, completion and builder improvements.

mod improvements;
mod products;
mod projects;
use super::{production::CityTurn, queue, stockpile};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::modifiers::{self, EvalContext};
use crate::runtime::SimRuntime;
use c6_core::{CityId, EntityId, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{Channel, CompiledRules, Domain, StockIds, TargetKind};
pub use improvements::*;
mod cost;
use c6_state::{GameState, ProductionItem, ProductionOrder, StandingOrder, Unit, WorldMut};
pub use cost::*;

pub(super) mod buildings;
pub use buildings::forecast_building;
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
    // FreeCities::Initialize tests training without strategic costs and
    // snapshots every unlocked wall tier without its building prerequisite.
    Independence,
}

pub(crate) fn inherited_option(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    item: ProductionItem,
) -> bool {
    check_item(rules, state, city, item, OrderCheck::Independence).is_ok()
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
    match item {
        ProductionItem::Unit(kind) | ProductionItem::Formation { kind, .. }
            if kind.index() >= rules.units.len() =>
        {
            Err("unknown unit")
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
            if state.board().district(d.plot) != Some(id)
                || state.board().city_owner(d.plot) != Some(city_id)
                || state.board().owner(d.plot) != Some(city.owner)
            {
                return Err("district no longer belongs to this city");
            }
            // XP2 Build::Start calls public CanZone even for existing
            // districts. Capturing a site doesn't grant its unlock.
            if check == OrderCheck::New {
                if rules.district(d.kind).role != c6_rules::DistrictRole::Center {
                    super::sites::unlocked(rules, player, d.kind)?;
                }
                super::zoning::check_existing(rules, state, city, d.kind)?;
            }
            if state.board().is_flooded(d.plot) {
                return Err("district flooded");
            }
            if state.fallout(d.plot) > 0 {
                return Err("contaminated district");
            }
            if check == OrderCheck::Front
                && !rules.district(d.kind).repeatable
                && super::wonder_sites::occupied(rules, state, city.owner, d.plot)
            {
                return Err("district occupied by enemy");
            }
            Ok(())
        }
        ProductionItem::Building(kind) | ProductionItem::RepairBuilding(kind) => buildings::check(
            rules,
            state,
            city,
            player,
            kind,
            matches!(item, ProductionItem::RepairBuilding(_)),
            if check == OrderCheck::Independence {
                buildings::Check::Independence
            } else {
                buildings::Check::Order
            },
        ),
        ProductionItem::Unit(_) | ProductionItem::Formation { .. } => {
            training::check(rules, state, city, player, item, check, has_building)
        }
        ProductionItem::District { kind, plot } => {
            if plot.index() >= state.board().plot_count() {
                return Err("unknown district plot");
            }
            super::sites::district(rules, state, city, player, kind, Some(plot), check).map(|_| ())
        }
        ProductionItem::Wonder { kind, plot } => {
            super::sites::wonder(rules, state, city, player, kind, plot, check)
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
            if let Some((k, product)) = rules.industry.as_ref().and_then(|mode| mode.product(kind))
            {
                products::eligible(rules, state, city, k, product)?;
            } else if !projects::district_available(rules, state, city, player, def.district) {
                return Err("missing required district for project");
            }
            let moves_capital = leader.and_then(|l| l.move_capital_project) == Some(kind);
            if moves_capital {
                if player.capital == city_id || city.original_owner != city.owner {
                    return Err("capital destination must be another founded city");
                }
                if !state
                    .cities()
                    .get(player.original_capital)
                    .is_some_and(|origin| {
                        origin.owner == city.owner
                            && origin.is_original_capital
                            && origin.original_owner == city.owner
                    })
                {
                    return Err("must still own the original capital");
                }
            }
            // Move Capital has a simultaneous limit but no lifetime limit.
            if def.once_per_player && player.project_completions(kind) > 0 {
                return Err("project already completed");
            }
            if (def.once_per_player || moves_capital)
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
    complete_immediate(rules, world, runtime, city_id, item, |_| {});
}

/// Only a unit order returns an ID. Units granted by buildings, projects
/// and wonders are independent of the purchased item.
pub(super) fn complete_immediate(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    item: ProductionItem,
    pay: impl FnOnce(&mut WorldMut<'_>),
) -> Option<UnitId> {
    let Some(city) = world.state().cities().get(city_id) else {
        return None;
    };
    let owner = city.owner;
    let Some(player) = world.state().players().get(owner) else {
        return None;
    };
    if !stockpile::can_purchase(rules, world.state(), player, city_id, item) {
        return None;
    }
    // Immediate project grants bypass queue checks. A conversion still
    // needs its source and an allowed target. Climate Accords access can
    // expire independently of the city's production order.
    if let ProductionItem::Project(k) = item
        && rules.projects.get(k.index())?.plant.is_some()
        && can_produce(rules, world.state(), city_id, item).is_err()
    {
        return None;
    }
    if let ProductionItem::Project(k) = item
        && let Some(mission) = rules.project(k).space
        && crate::progression::space::can_launch(player, mission).is_err()
    {
        return None;
    }
    stockpile::spend(
        rules,
        world,
        owner,
        city_id,
        item,
        stockpile::Funding::Immediate,
    );
    // XP2 Purchase::Start takes resources and applies the unit creation
    // modifier. XP1 then debits Gold or Faith and applies the ordinary
    // population cost before CreateUnit. Provision only waives that cost.
    if let Some(kind) = item.unit() {
        super::settlement::unit_creation_population(rules, world, city_id, kind);
    }
    pay(world);
    if let ProductionItem::District { kind, plot } = item {
        queue::start_district(rules, world, city_id, kind, plot);
    }
    if let Some(kind) = item.unit() {
        pay_population(rules, world, city_id, kind);
    }
    finish_funded(rules, world, runtime, city_id, item)
}

/// Provision suppresses the payment, leaving CanTrain's minimum intact.
pub(super) fn pay_population(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: UnitKind,
) {
    let cost = u16::from(rules.unit(kind).population_cost);
    if cost == 0 {
        return;
    }
    let Some(c) = world.state().cities().get(city) else {
        return;
    };
    if !world
        .state()
        .players()
        .get(c.owner)
        .is_some_and(|p| p.has_established_promotion(city, c6_rules::GovernorPromotion::Provision))
    {
        let population = c.population.saturating_sub(cost).max(1);
        crate::progression::religion::benefits::change_population(rules, world, city, population);
    }
}

/// GrantFreeBuildingIgnore requests a refund when CreateBuilding
/// removes a queued order. Suspended work alone does not qualify.
pub(crate) fn grant_building(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    city: CityId,
    kind: c6_core::BuildingKind,
) {
    let c = w.state().cities().get(city).unwrap();
    // Ignoring unlocks does not bypass a district construction ban.
    // A pillaged building can pass CanConstruct, but CreateBuilding
    // does not run the repair step in CheckIfBuildingFinished.
    let Some(item) =
        buildings::checked_item(rules, w.state(), c, kind, buildings::Check::GreatPerson)
    else {
        return;
    };
    finish_building_grant(rules, w, rt, city, item, true);
}

/// Both building grants remove the matching order before creation.
/// Only GrantFreeBuildingIgnore requests an overflow refund.
pub(super) fn finish_building_grant(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &SimRuntime,
    city: CityId,
    item: ProductionItem,
    refund_existing: bool,
) {
    let c = w.state().cities().get(city).unwrap();
    let queued = c.queue.iter().find(|o| o.item == item).copied();
    // SetPillaged seeds the building account with 75% of its full cost.
    // Our repair orders store only subsequent investment. JustRemoveBuilding
    // clears both parts, even when a queued repair has not yet started.
    let mut refund = queued.filter(|_| refund_existing);
    if let (Some(order), ProductionItem::RepairBuilding(kind)) = (&mut refund, item) {
        let cost = |item| city_production_cost_hundredths(rules, w.state(), c, item);
        order.progress += cost(ProductionItem::Building(kind)) - cost(item);
    }
    // CreateBuilding only resets a queued type. An unqueued account
    // survives PostCreateBuilding, including the fractional balance.
    let changed = queued.is_some() && queue::retain_orders(w, city, |o| o.item != item);
    if let Some(order) = refund.filter(ProductionOrder::has_progress) {
        w.edit_city(city, |c| {
            let fraction = c.overflow_fraction + order.fraction;
            c.production_overflow = c
                .production_overflow
                .saturating_add(order.progress)
                .saturating_add(i32::from(fraction / 64));
            c.overflow_fraction = fraction % 64;
        });
    }
    if let ProductionItem::RepairBuilding(kind) = item {
        if queued.is_some() {
            w.edit_city(city, |c| {
                c.full_cost_repairs.insert(kind.index());
            });
        }
        post_create_building(rules, w, city, kind, true);
    } else {
        finish_funded(rules, w, rt, city, item);
    }
    if changed {
        queue::activate_front(rules, w, city);
    }
}

// BuildQueue::PostCreateBuilding aggregates all active percentages
// before applying ScaleByPercentage to the speed-adjusted base cost.
pub(super) fn completion_yields(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    base: i32,
    wonder: bool,
) {
    let s = world.state();
    let owner = s.cities().get(city).unwrap().owner;
    let channel = if wonder {
        Channel::CultureOnWonderPercent
    } else {
        Channel::CultureOnBuildingPercent
    };
    let mut percent = modifiers::sum_i32(
        rules,
        s,
        TargetKind::City,
        channel,
        &EvalContext::for_city(owner, city),
    );
    if !wonder && s.has_city_state_bonus(owner, c6_rules::CityState::Ayutthaya) {
        percent += 10;
    }
    let cost = s.game_speed().adjust(base);
    // Citadel of God uses the same pre-placement event as Culture.
    // Its 25% grant is exactly representable in hundredths.
    if !wonder {
        let faith = modifiers::sum_i32(
            rules,
            s,
            TargetKind::City,
            Channel::FaithOnBuildingPercent,
            &EvalContext::for_city(owner, city),
        );
        if faith > 0 {
            world
                .player_mut(owner)
                .unwrap()
                .change_faith(i64::from(cost) * i64::from(faith));
        }
    }
    if percent > 0 {
        crate::progression::instant_culture_q8(
            rules,
            world,
            owner,
            i64::from(cost) * i64::from(percent) * 256 / 100,
        );
    }
}

/// The building-completion grant is based on the nominal production cost,
/// independently of purchase currency, discounts or accumulated progress.
pub(crate) fn create_building(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::BuildingKind,
) {
    post_create_building(rules, world, city, kind, false);
}

fn post_create_building(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::BuildingKind,
    pillaged_grant: bool,
) {
    let changed = buildings::place(rules, world, city, kind);
    let c = world.state().cities().get(city).unwrap();
    let owner = c.owner;
    let d = rules.building(kind);
    let new = !c.has_building(kind);
    let constructed = new || pillaged_grant;
    if constructed && gossip::current(rules, world.state(), owner, d.prereq_tech, d.prereq_civic) {
        gossip::notify(
            world,
            Gossip::Building(city, c6_state::works::Venue::Building(kind)),
            owner,
            None,
        );
    }
    if constructed {
        completion_yields(rules, world, city, d.cost, false);
    }
    if pillaged_grant {
        // PostCreateBuilding stamps the era and clears the construction
        // site. Only CheckIfBuildingFinished would clear pillage.
        let era = world.state().world_era();
        world.edit_city(city, |c| {
            c.repair_plots.retain(|&(k, _)| k != kind);
            c.building_eras.retain(|&(k, _)| k != kind);
            if era != c6_rules::Era::Ancient {
                c.building_eras.push((kind, era));
            }
        });
    } else {
        commission(rules, world, city, kind);
    }
    // PostCreateBuilding also fires for grants, including the new Palace
    // when a capital falls. Ordinary repairs bypass this signal.
    if constructed {
        world
            .player_mut(owner)
            .unwrap()
            .record_building_construction();
        crate::progression::ages::quests::building(rules, world, owner, d);
        crate::progression::ages::settlement::building(rules, world, city, kind);
    }
    // AddGreatWorkSlots includes extra slots registered before placement.
    if new
        && (d.work_slots > 0 || world.state().cities().get(city).unwrap().medici_bank == Some(kind))
    {
        world.edit_city(city, |c| {
            c.venues.push(c6_state::works::Venue::Building(kind))
        });
    }
    if changed {
        queue::activate_front(rules, world, city);
    }
    let bdef = rules.building(kind);
    if new
        && bdef.outer_defense_hp > 0
        && super::defenses::urban(
            rules,
            world.state(),
            world.state().cities().get(city).unwrap(),
        ) == 0
    {
        // Only the building's own district is restored when gaining
        // walls during an activation. Upgrading intact walls grants no shot.
        let c = world.state().cities().get(city).unwrap();
        let capacity = c.outer_max_hp.saturating_add(bdef.outer_defense_hp as i16);
        if c.outer_hp == 0 && bdef.defense > 0 {
            let count = crate::combat::strikes::allowance(world.state(), city);
            world.edit_city(city, |c| c.strikes_remaining = count);
        }
        super::defenses::resize(rules, world, city, capacity);
    }
    // OnBuildingConstructed follows defense restoration even for free
    // buildings such as city-state walls. Repairs only recommission.
    if constructed {
        crate::progression::boosts::building(rules, world, city, kind);
        crate::diplomacy::agendas::structure(rules, world, city);
    }
}

fn commission(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::BuildingKind,
) {
    let building = rules.building(kind);
    // OnBuildingPillageChanged attaches every non-RunOnce link anew on
    // repair. Hangar and Airport grants are permanent and have no stack
    // limit, so each repair adds another slot to the original district.
    if building.air_slots > 0
        && let Some(c) = world.state().cities().get(city)
        && c.pillaged_buildings.contains(kind.index())
        && let Some(d) = buildings::district(rules, world.state(), c, kind)
    {
        world.edit_district(d.id, |d| {
            d.repair_air_slots += i32::from(building.air_slots)
        });
    }
    // Commissioning changes yields immediately, but does not itself
    // trigger Power::RecalculatePower.
    if building.power_demand > 0
        && !world
            .state()
            .cities()
            .get(city)
            .unwrap()
            .has_operating_building(kind)
    {
        world.edit_city(city, |c| c.power_consumer_changed(kind));
    }
    let repaired = world
        .state()
        .cities()
        .get(city)
        .unwrap()
        .pillaged_buildings
        .contains(kind.index());
    super::power::building_change(rules, world, city, |w| w.add_city_building(city, kind));
    if repaired {
        crate::diplomacy::agendas::structure(rules, world, city);
    }
}

pub(super) fn finish_funded(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    item: ProductionItem,
) -> Option<UnitId> {
    finish_order(rules, world, runtime, city_id, item, CityTurn::Live)
}

pub(super) fn finish_order(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    item: ProductionItem,
    turn: CityTurn,
) -> Option<UnitId> {
    let Some(city) = world.state().cities().get(city_id) else {
        return None;
    };
    let owner = city.owner;

    match item {
        ProductionItem::RepairDistrict(id) => {
            let plot = world.state().districts().get(id)?.plot;
            if world.state().fallout(plot) > 0 {
                world.set_fallout(plot, 0);
            }
            world.edit_district(id, |d| {
                d.pillaged = false;
                d.suspended_progress = 0;
                d.suspended_fraction = 0;
            });
            world.edit_city(city_id, |c| c.zoning.retain(|&site| site != id));
            super::site_supply_changed(rules, world, plot);
        }
        ProductionItem::RepairBuilding(kind) => commission(rules, world, city_id, kind),
        ProductionItem::Unit(kind) | ProductionItem::Formation { kind, .. } => {
            return grant_formation(rules, world, city_id, kind, item.rank());
        }
        ProductionItem::Building(kind) => {
            let bdef = rules.building(kind);
            let first_build = !city.has_building(kind);
            create_building(rules, world, city_id, kind);
            if first_build && bdef.plant.as_ref().is_some_and(|plant| plant.reactor) {
                projects::register(rules, world, city_id, kind);
            }
            if bdef.blocks_coastal_flooding {
                crate::climate::coast::clear_floods(world, city_id);
            }
            if first_build && let Some(unit) = bdef.free_unit {
                grant_exact_in_city(rules, world, city_id, unit);
            }
            if first_build
                && bdef.government_tier > 0
                && let Some(mut p) = world.player_mut(owner)
            {
                p.grant_plaza_title(Some(kind));
                crate::progression::government::unlock_legacy(rules, &mut p, bdef.government_tier);
            }
        }
        ProductionItem::District { kind, plot } => {
            if rules.district(kind).repeatable {
                super::zoning::clear(world, city_id, kind);
            }
            finish_district(rules, world, runtime, city_id, kind, plot);
        }
        ProductionItem::Wonder { kind, plot } => {
            // Only the first construction can annex tiles, consume draws or
            // run rewards. A stale immediate completion may outlive a transfer.
            if world.state().wonder_ever_built(kind) {
                if world.state().wonder_city(kind) == Some(city_id)
                    && world.state().board().wonder_pillaged(kind)
                    && plot.index() < world.state().board().plot_count()
                    && world.state().board().wonder(plot) == Some(kind)
                {
                    super::wonders::set_damage(rules, world, plot, false);
                }
                return None;
            }
            super::wonder_construction::finish(rules, world, runtime, city_id, kind, plot, turn);
            world
                .player_mut(owner)
                .unwrap()
                .record_wonder_construction();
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
            // GameEffects subscribes to OnBuildingConstructed before the
            // player and boost managers. In particular Oxford draws from
            // the technologies available before the wonder boosts Flight.
            super::wonders::reward(rules, world, runtime, city_id, kind, plot);
            match turn {
                CityTurn::Live => crate::progression::boosts::wonder(rules, world, owner, def.era),
                CityTurn::Forecast { .. } => {
                    crate::progression::boosts::wonder_triggers(rules, world, owner, def.era)
                }
            }
            crate::progression::ages::record_with_rules(
                rules,
                world,
                owner,
                crate::progression::ages::Moment::Wonder(rules.wonder(kind).era),
            );
        }
        ProductionItem::Project(kind) => {
            projects::finish(rules, world, runtime, city_id, owner, kind, turn);
        }
    }
    None
}

/// Shared PostCreateDistrict effects for production and free connections.
/// The calling build queue owns any zoning progress, while the plot owner
/// receives the district, route, historic moment and construction effects.
pub(super) fn finish_district(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
    kind: c6_core::DistrictKind,
    plot: PlotId,
) {
    let owner = world.state().cities().get(city_id).unwrap().owner;
    let id = queue::reserve_district(rules, world, city_id, kind, plot);
    let original = !world.state().districts().get(id).unwrap().completed;
    world.edit_district(id, |d| {
        d.completed = true;
        d.suspended_progress = 0;
        d.suspended_fraction = 0;
    });
    super::building_policies::refresh(rules, world, city_id);
    if original {
        crate::progression::archaeology::district_completed(rules, world, owner, plot);
        super::site_supply_changed(rules, world, plot);
        crate::diplomacy::agendas::districts::changed(rules, world, owner);
        crate::diplomacy::agendas::structure(rules, world, city_id);
        if let Some(tech) = rules.district(kind).completion_tech {
            crate::progression::grant_technology(rules, world, owner, tech);
        }
        crate::traits::district_completed(rules, world, owner, city_id, kind, plot);
    }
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
    // Instance::SetComplete dispatches OnDistrictConstructed synchronously.
    // Its boosts and rewards resolve before City::Manager installs the road.
    crate::progression::ages::settlement::district(rules, world, owner, kind, plot);
    crate::progression::boosts::district(rules, world, owner, kind, plot);
    crate::traits::first_district(rules, world, runtime, owner, city_id, kind);
    if d.specialty {
        world.player_mut(owner).unwrap().record_specialty_district();
        crate::progression::ages::record_with_rules(
            rules,
            world,
            owner,
            crate::progression::ages::Moment::SpecialtyDistrict,
        );
    }
    super::routes::automatic(rules, world, owner, plot);
    // BuildQueue::PostCreateDistrict resumes after City::Manager returns.
    if rules.district(kind).role == c6_rules::DistrictRole::Canal {
        world.mark_adjacent_cities_navigable(plot);
    }
    super::culture_bomb::district(rules, world, city_id, plot);
    super::district_cost::refresh_type(rules, world, owner, kind);
    crate::world::starting_buildings(rules, world, city_id, kind);
}

/// PlayerTrainedUnits also sees free units initialized with a city.
pub fn trained_builder_bonus(r: &CompiledRules, s: &GameState, ctx: &EvalContext) -> i32 {
    [Channel::BuilderCharges, Channel::TrainedBuilderCharges]
        .into_iter()
        .map(|channel| modifiers::sum_i32(r, s, TargetKind::Player, channel, ctx))
        .sum()
}

mod grants;
pub use grants::{ReligiousPurchase, religious_purchase};
pub(crate) use grants::{
    grant_at_origin, grant_best_unit, grant_exact_in_city, grant_formation, grant_founding,
    grant_in_city, grant_meteor_unit,
};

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
    // UnitCreated gossip tests Game::Stats == 1 during initialization.
    // Stock training and free grants update only Player::Stats afterward.
    // Those counters drive prices, but cannot qualify a unit for news.
    if let Some(mut p) = world.player_mut(owner) {
        p.record_training(kind);
    }
    // A purchase or a completed copy raises the live price in every
    // city, including another city's already funded order.
    if def.cost_progression != 0 {
        cost::refresh_unit_prices(rules, world, owner, |k| k == kind);
    }
}
