//! Production eligibility, pricing, completion and builder improvements.

mod improvements;
mod products;
mod projects;
use super::{queue, stockpile};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::modifiers::Evaluation;
use c6_core::{CityId, EntityId, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{Channel, CompiledRules, Domain, TargetKind};
pub use improvements::*;
mod cost;
use crate::WorldMut;
use crate::state::{GameState, ProductionItem, ProductionOrder, Unit, UnitOrders};
pub use cost::*;

pub(super) mod buildings;
pub use buildings::forecast_building;
mod training;
pub use training::trainable_unit_type;

/// Check if `city_id` is legally allowed to produce/queue `item`.
pub fn can_produce(
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
) -> Result<(), &'static str> {
    check_item(state, city_id, item, OrderCheck::New)
}

/// Build::CanStart uses the public CanConstruct overload. The queue
/// checks the actual unlock when the requested building reaches the front.
pub(crate) fn can_request_production(
    state: &GameState,
    id: CityId,
    item: ProductionItem,
) -> Result<(), &'static str> {
    let (kind, repair) = match item {
        ProductionItem::Building(kind) => (kind, false),
        ProductionItem::RepairBuilding(kind) => (kind, true),
        _ => return can_produce(state, id, item),
    };
    let city = state.cities().get(id).ok_or("unknown city")?;
    let player = state.players().get(city.owner).ok_or("unknown owner")?;
    buildings::check(state, city, player, kind, repair, buildings::Check::Request)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum OrderCheck {
    New,
    Front,
    Continuing,
    // FreeCities::Initialize tests training without strategic costs and
    // snapshots every unlocked wall tier without its building prerequisite.
    Independence,
    ProjectBid,
}

pub fn project_bid(s: &GameState, city: CityId, k: c6_core::ProjectKind) -> bool {
    check_item(s, city, ProductionItem::Project(k), OrderCheck::ProjectBid).is_ok()
}
pub(crate) fn inherited_option(state: &GameState, city: CityId, item: ProductionItem) -> bool {
    check_item(state, city, item, OrderCheck::Independence).is_ok()
}

pub(super) fn check_item(
    state: &GameState,
    city_id: CityId,
    item: ProductionItem,
    check: OrderCheck,
) -> Result<(), &'static str> {
    let rules = state.rules();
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
        ProductionItem::District { kind, .. } if !rules.content.district_enabled(kind) => {
            Err("unknown district")
        }
        ProductionItem::Wonder { kind, .. } if kind.index() >= rules.wonders.len() => {
            Err("unknown wonder")
        }
        ProductionItem::Project(kind) if !rules.content.project_enabled(kind) => {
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
                super::zoning::check_existing(state, city, d.kind)?;
            }
            if state.board().is_flooded(d.plot) {
                return Err("district flooded");
            }
            if state.fallout(d.plot) > 0 {
                return Err("contaminated district");
            }
            if check == OrderCheck::Front
                && !rules.district(d.kind).repeatable
                && super::wonder_sites::occupied(state, city.owner, d.plot)
            {
                return Err("district occupied by enemy");
            }
            Ok(())
        }
        ProductionItem::Building(kind) | ProductionItem::RepairBuilding(kind) => buildings::check(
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
            training::check(state, city, player, item, check, has_building)
        }
        ProductionItem::District { kind, plot } => {
            if plot.index() >= state.board().plot_count() {
                return Err("unknown district plot");
            }
            super::sites::district(state, city, player, kind, Some(plot), check).map(|_| ())
        }
        ProductionItem::Wonder { kind, plot } => {
            super::sites::wonder(state, city, player, kind, plot, check)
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
            if def.repair_outer_defenses && check != OrderCheck::ProjectBid {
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
                        .outcome(crate::state::congress::Target::PowerPlant(create))
                        == Some(true)
                    && player.kind == crate::state::PlayerKind::Major
                {
                    return Err("power plant banned by Congress");
                }
                projects::eligible(city, plant)?;
            }
            if let Some((k, product)) = rules.industry.as_ref().and_then(|mode| mode.product(kind))
            {
                products::eligible(state, city, k, product)?;
            }
            if !projects::district_available(
                state,
                city,
                player,
                def.district,
                check == OrderCheck::ProjectBid,
            ) {
                return Err("missing required district for project");
            }
            if kind == c6_core::ProjectKind::CourtFestival
                && player.leader != Some(c6_rules::Leader::Magnificence)
            {
                return Err("requires Magnificence Catherine");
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
            if !stockpile::can_start(state, player, city, item, check) {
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
pub fn complete_item(world: &mut WorldMut<'_>, city_id: CityId, item: ProductionItem) {
    complete_immediate(world, city_id, item, None);
}

/// Only a unit order returns an ID. Units granted by buildings, projects
/// and wonders are independent of the purchased item.
pub(super) fn complete_immediate(
    world: &mut WorldMut<'_>,

    city_id: CityId,
    item: ProductionItem,
    payment: Option<(super::purchases::Currency, i64)>,
) -> Option<UnitId> {
    let rules = world.rules();
    let Some(city) = world.state().cities().get(city_id) else {
        return None;
    };
    let owner = city.owner;
    let Some(player) = world.state().players().get(owner) else {
        return None;
    };
    if !stockpile::can_purchase(world.state(), player, city_id, item) {
        return None;
    }
    // Immediate project grants bypass queue checks. A conversion still
    // needs its source and an allowed target. Climate Accords access can
    // expire independently of the city's production order.
    if let ProductionItem::Project(k) = item
        && rules.projects.get(k.index())?.plant.is_some()
        && can_produce(world.state(), city_id, item).is_err()
    {
        return None;
    }
    if let ProductionItem::Project(k) = item
        && let Some(mission) = rules.project(k).space
        && crate::progression::space::can_launch(player, mission).is_err()
    {
        return None;
    }
    stockpile::spend(world, owner, city_id, item, stockpile::Funding::Immediate);
    // XP2 Purchase::Start takes resources and applies the unit creation
    // modifier. XP1 then debits Gold or Faith and applies the ordinary
    // population cost before CreateUnit. Provision only waives that cost.
    if let Some(kind) = item.unit() {
        super::settlement::unit_creation_population(world, city_id, kind);
    }
    if let Some((currency, cost)) = payment {
        match currency {
            super::purchases::Currency::Faith => world.change_faith(owner, -cost),
            super::purchases::Currency::Gold => world.change_gold(owner, -cost),
        }
    }
    if let ProductionItem::District { kind, plot } = item {
        queue::start_district(world, city_id, kind, plot);
        if payment.is_some() {
            finish_district(world, city_id, kind, plot, true);
            return None;
        }
    }
    if let Some(kind) = item.unit() {
        pay_population(world, city_id, kind);
    }
    finish_funded(world, city_id, item)
}

/// Provision suppresses the payment, leaving CanTrain's minimum intact.
pub(super) fn pay_population(world: &mut WorldMut<'_>, city: CityId, kind: UnitKind) {
    let cost = u16::from(world.rules().unit(kind).population_cost);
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
        crate::progression::religion::benefits::change_population(world, city, population);
    }
}

/// GrantFreeBuildingIgnore requests a refund when CreateBuilding
/// removes a queued order. Suspended work alone does not qualify.
pub(crate) fn grant_building(w: &mut WorldMut<'_>, city: CityId, kind: c6_core::BuildingKind) {
    let c = w.state().cities().get(city).unwrap();
    // Ignoring unlocks does not bypass a district construction ban.
    // A pillaged building can pass CanConstruct, but CreateBuilding
    // does not run the repair step in CheckIfBuildingFinished.
    let Some(item) = buildings::checked_item(w.state(), c, kind, buildings::Check::GreatPerson)
    else {
        return;
    };
    finish_building_grant(w, city, item, true);
}

/// Both building grants remove the matching order before creation.
/// Only GrantFreeBuildingIgnore requests an overflow refund.
pub(super) fn finish_building_grant(
    w: &mut WorldMut<'_>,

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
        let cost = |item| city_production_cost_hundredths(w.state(), c, item);
        order.progress += cost(ProductionItem::Building(kind)) - cost(item);
    }
    // CreateBuilding only resets a queued type. An unqueued account
    // survives PostCreateBuilding, including the fractional balance.
    let changed = queued.is_some() && queue::retain_orders(w, city, |o| o.item != item);
    if let Some(order) = refund.filter(ProductionOrder::has_progress) {
        w.credit_city_order_overflow(city, order.progress, order.fraction);
    }
    if let ProductionItem::RepairBuilding(kind) = item {
        if queued.is_some() {
            w.mark_city_full_cost_repair(city, kind);
        }
        post_create_building(w, city, kind, true);
    } else {
        finish_funded(w, city, item);
    }
    if changed {
        queue::activate_front(w, city);
    }
}

// BuildQueue::PostCreateBuilding aggregates all active percentages
// before applying ScaleByPercentage to the speed-adjusted base cost.
pub(super) fn completion_yields(world: &mut WorldMut<'_>, city: CityId, base: i32, wonder: bool) {
    let s = world.state();
    let owner = s.cities().get(city).unwrap().owner;
    let channel = if wonder {
        Channel::CultureOnWonderPercent
    } else {
        Channel::CultureOnBuildingPercent
    };
    let mut percent = Evaluation::for_city(s, city).sum_i32(TargetKind::City, channel);
    if !wonder && s.has_city_state_bonus(owner, c6_rules::CityState::Ayutthaya) {
        percent += 10;
    }
    let cost = s.game_speed().adjust(base);
    // Citadel of God uses the same pre-placement event as Culture.
    // Its 25% grant is exactly representable in hundredths.
    if !wonder {
        let faith = Evaluation::for_city(s, city)
            .sum_i32(TargetKind::City, Channel::FaithOnBuildingPercent);
        if faith > 0 {
            world.change_faith(owner, i64::from(cost) * i64::from(faith));
        }
    }
    if percent > 0 {
        crate::progression::instant_culture_q8(
            world,
            owner,
            i64::from(cost) * i64::from(percent) * 256 / 100,
        );
    }
}

/// The building-completion grant is based on the nominal production cost,
/// independently of purchase currency, discounts or accumulated progress.
pub(crate) fn create_building(world: &mut WorldMut<'_>, city: CityId, kind: c6_core::BuildingKind) {
    post_create_building(world, city, kind, false);
}

fn post_create_building(
    world: &mut WorldMut<'_>,
    city: CityId,
    kind: c6_core::BuildingKind,
    pillaged_grant: bool,
) {
    let rules = world.rules();
    let changed = buildings::place(world, city, kind);
    let c = world.state().cities().get(city).unwrap();
    let owner = c.owner;
    let d = rules.building(kind);
    let new = !c.has_building(kind);
    let constructed = new || pillaged_grant;
    if constructed && gossip::current(world.state(), owner, d.prereq_tech, d.prereq_civic) {
        gossip::notify(
            world,
            Gossip::Building(city, crate::state::works::Venue::Building(kind)),
            owner,
            None,
        );
    }
    if constructed {
        completion_yields(world, city, d.cost, false);
    }
    if pillaged_grant {
        // PostCreateBuilding stamps the era and clears the construction
        // site. Only CheckIfBuildingFinished would clear pillage.
        let era = world.state().world_era();
        world.regrant_pillaged_building(city, kind);
        world.set_city_building_era(city, kind, (era != c6_rules::Era::Ancient).then_some(era));
    } else {
        commission(world, city, kind);
    }
    // PostCreateBuilding also fires for grants, including the new Palace
    // when a capital falls. Ordinary repairs bypass this signal.
    if constructed {
        world.record_building_construction(owner);
        crate::progression::ages::quests::building(world, owner, d);
        crate::progression::ages::settlement::building(world, city, kind);
    }
    // AddGreatWorkSlots includes extra slots registered before placement.
    if new
        && (d.work_slots > 0 || world.state().cities().get(city).unwrap().medici_bank == Some(kind))
    {
        world.add_city_venue(city, crate::state::works::Venue::Building(kind));
    }
    if changed {
        queue::activate_front(world, city);
    }
    let bdef = rules.building(kind);
    if new
        && bdef.outer_defense_hp > 0
        && super::defenses::urban(world.state(), world.state().cities().get(city).unwrap()) == 0
    {
        // Only the building's own district is restored when gaining
        // walls during an activation. Upgrading intact walls grants no shot.
        let c = world.state().cities().get(city).unwrap();
        let capacity = c.outer_max_hp.saturating_add(bdef.outer_defense_hp as i16);
        if c.outer_hp == 0 && bdef.defense > 0 {
            let count = crate::combat::strikes::allowance(world.state(), city);
            world.set_city_strikes(city, count);
        }
        super::defenses::resize(world, city, capacity);
    }
    // OnBuildingConstructed follows defense restoration even for free
    // buildings such as city-state walls. Repairs only recommission.
    if constructed {
        if let Some(district) = buildings::district(
            world.state(),
            world.state().cities().get(city).unwrap(),
            kind,
        ) && district.kind == c6_core::DistrictKind::Hippodrome
        {
            hippodrome(world, owner, city, district.plot);
        }
        crate::progression::boosts::building(world, city, kind);
        crate::diplomacy::agendas::building(world, city);
    }
}

fn hippodrome(world: &mut WorldMut<'_>, owner: PlayerId, city: CityId, plot: PlotId) {
    if world.state().players().get(owner).unwrap().leader == Some(c6_rules::Leader::BasilII)
        && let Some(unit) = grants::grant_best_unit(world, city, plot, |u| {
            u.promotion_class == c6_rules::UnitClass::HeavyCavalry
        })
    {
        world.set_unit_ignore_resource_maintenance(unit, true);
    }
}

fn commission(world: &mut WorldMut<'_>, city: CityId, kind: c6_core::BuildingKind) {
    let rules = world.rules();
    let building = rules.building(kind);
    // OnBuildingPillageChanged attaches every non-RunOnce link anew on
    // repair. Hangar and Airport grants are permanent and have no stack
    // limit, so each repair adds another slot to the original district.
    if building.air_slots > 0
        && let Some(c) = world.state().cities().get(city)
        && c.pillaged_buildings.contains(kind.index())
        && let Some(d) = buildings::district(world.state(), c, kind)
    {
        world.add_district_repair_air_slots(d.id, i32::from(building.air_slots));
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
        world.set_city_power_consumer_changed(city, kind);
    }
    let repaired = world
        .state()
        .cities()
        .get(city)
        .unwrap()
        .pillaged_buildings
        .contains(kind.index());
    let power = super::power::building_power(world, city);
    world.add_city_building(city, kind);
    super::power::update_building_power(world, city, power);
    if repaired {
        crate::diplomacy::agendas::building(world, city);
    }
}

pub(super) fn finish_funded(
    world: &mut WorldMut<'_>,

    city_id: CityId,
    item: ProductionItem,
) -> Option<UnitId> {
    let rules = world.rules();
    let Some(city) = world.state().cities().get(city_id) else {
        return None;
    };
    let owner = city.owner;

    match item {
        ProductionItem::RepairDistrict(id) => {
            let district = *world.state().districts().get(id)?;
            let plot = district.plot;
            if world.state().fallout(plot) > 0 {
                world.set_fallout(plot, 0);
            }
            world.repair_district(id);
            if district.pillaged {
                district_envoy(world, owner, district.kind, plot);
            }
            world.remove_city_zoning_site(city_id, id);
            super::site_supply_changed(world, plot);
        }
        ProductionItem::RepairBuilding(kind) => commission(world, city_id, kind),
        ProductionItem::Unit(kind) | ProductionItem::Formation { kind, .. } => {
            return grant_formation(world, city_id, kind, item.rank());
        }
        ProductionItem::Building(kind) => {
            let bdef = rules.building(kind);
            let first_build = !city.has_building(kind);
            create_building(world, city_id, kind);
            if first_build && bdef.plant.as_ref().is_some_and(|plant| plant.reactor) {
                projects::register(world, city_id, kind);
            }
            if bdef.blocks_coastal_flooding {
                crate::climate::coast::clear_floods(world, city_id);
            }
            if first_build && let Some(unit) = bdef.free_unit {
                grant_exact_in_city(world, city_id, unit);
            }
            if first_build && bdef.government_tier > 0 {
                world.grant_building_government_legacy(owner, kind, bdef.government_tier);
            }
        }
        ProductionItem::District { kind, plot } => {
            finish_district(world, city_id, kind, plot, false);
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
                    super::wonders::set_damage(world, plot, false);
                }
                return None;
            }
            super::wonder_construction::finish(world, city_id, kind, plot);
            world.record_wonder_construction(owner);
            crate::diplomacy::agendas::Comparison::Wonders.changed(world, owner);
            let def = rules.wonder(kind);
            if gossip::current(world.state(), owner, def.prereq_tech, def.prereq_civic) {
                gossip::notify(
                    world,
                    Gossip::Building(city_id, crate::state::works::Venue::Wonder(kind)),
                    owner,
                    None,
                );
            }
            // GameEffects subscribes to OnBuildingConstructed before the
            // player and boost managers. In particular Oxford draws from
            // the technologies available before the wonder boosts Flight.
            super::wonders::reward(world, city_id, kind, plot);
            // Resources::OnBuildingConstructed connects a visible Antiquity
            // Site too. Its resource change redistributes luxuries after
            // any free garrison has arrived (Windows 64, Kotoku-in).
            if let Some(k) = world.board().resource(plot)
                && rules.resource(k).class == c6_rules::ResourceClass::Artifact
                && world
                    .players()
                    .get(owner)
                    .unwrap()
                    .sees_resource(rules.resource(k))
            {
                super::allocate_luxuries(world, owner);
            }
            crate::progression::boosts::wonder(world, owner, def.era);
            crate::progression::ages::record(
                world,
                owner,
                crate::progression::ages::Moment::Wonder(rules.wonder(kind).era),
            );
            // The new wonder has already entered this city's ownership. It can
            // grant envoys for its own completion as well as later local wonders.
            let envoys: u16 = rules
                .wonders
                .iter()
                .filter(|d| {
                    d.envoys_per_local_wonder != 0
                        && world.state().operating_wonder_city(d.kind) == Some(city_id)
                })
                .map(|d| d.envoys_per_local_wonder)
                .sum();
            if envoys != 0 {
                world.increase_envoys(owner, envoys);
            }
        }
        ProductionItem::Project(kind) => {
            projects::finish(world, city_id, owner, kind);
        }
    }
    None
}

// Completing or restoring the district attaches its influence modifier.
pub(crate) fn district_envoy(
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: c6_core::DistrictKind,
    plot: PlotId,
) {
    if kind == c6_core::DistrictKind::Acropolis
        || world.rules().district(kind).role == c6_rules::DistrictRole::DiplomaticQuarter
            && world
                .state()
                .board()
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|adjacent| world.state().city_at_plot(adjacent).is_some())
    {
        world.increase_envoys(owner, 1);
    }
}

/// Shared PostCreateDistrict effects for production and free connections.
/// The calling build queue owns any zoning progress, while the plot owner
/// receives the district, route, historic moment and construction effects.
pub(super) fn finish_district(
    world: &mut WorldMut<'_>,

    city_id: CityId,
    kind: c6_core::DistrictKind,
    plot: PlotId,
    purchased: bool,
) {
    let rules = world.rules();
    if rules.district(kind).repeatable {
        super::zoning::clear(world, city_id, kind);
    }
    let owner = world.state().cities().get(city_id).unwrap().owner;
    let id = queue::reserve_district(world, city_id, city_id, kind, plot);
    let original = !world.state().districts().get(id).unwrap().completed;
    // The quest listener awards its envoy before district requirements
    // activate. Imported luxuries still rank cities without the new
    // Classical Republic amenity (Windows 73, turn 149).
    crate::diplomacy::quests::complete(
        world,
        owner,
        crate::state::quests::Quest::ZoneDistrict(kind),
    );
    world.complete_district(id);
    super::building_policies::refresh(world, city_id);
    if original {
        crate::progression::archaeology::district_completed(world, owner, plot);
        super::site_supply_changed(world, plot);
        crate::diplomacy::agendas::districts::changed(world, owner);
        crate::diplomacy::agendas::structure(world, city_id);
        if let Some(tech) = rules.district(kind).completion_tech {
            crate::progression::grant_technology(world, owner, tech);
        }
        if !purchased
            && matches!(
                kind,
                c6_core::DistrictKind::Mbanza | c6_core::DistrictKind::TheaterSquare
            )
            && world.state().players().get(owner).unwrap().leader == Some(c6_rules::Leader::Mvemba)
            && world
                .cities()
                .get(city_id)
                .unwrap()
                .majority_religion()
                .is_some()
        {
            grant_exact_in_city(world, city_id, c6_core::UnitKind::Apostle);
        }
        crate::traits::district_completed(world, owner, city_id, kind, plot);
    }
    if (original || purchased) && kind == c6_core::DistrictKind::Hippodrome {
        hippodrome(world, owner, city_id, plot);
    }
    let d = rules.district(kind);
    if d.role != c6_rules::DistrictRole::Center
        && gossip::current(world.state(), owner, d.prereq_tech, d.prereq_civic)
    {
        gossip::notify(world, Gossip::District(city_id, kind), owner, None);
    }
    if rules.district(kind).role == c6_rules::DistrictRole::Government {
        world.grant_plaza_title(owner, None);
    }
    district_envoy(world, owner, kind, plot);
    // Instance::SetComplete dispatches OnDistrictConstructed synchronously.
    // Its boosts and rewards resolve before City::Manager installs the road.
    crate::progression::ages::settlement::district(world, owner, kind, plot);
    crate::progression::boosts::district(world, owner, kind, plot);
    crate::traits::first_district(world, owner, city_id, kind);
    if d.specialty {
        world.record_specialty_district(owner);
        crate::progression::ages::record(
            world,
            owner,
            crate::progression::ages::Moment::SpecialtyDistrict,
        );
    }
    super::routes::automatic(world, owner, plot);
    // BuildQueue::PostCreateDistrict resumes after City::Manager returns.
    if rules.district(kind).role == c6_rules::DistrictRole::Canal {
        world.mark_adjacent_cities_navigable(plot);
    }
    super::culture_bomb::district(world, city_id, plot);
    super::district_cost::refresh_type(world, owner, kind);
    crate::world::starting_buildings(world, city_id, kind);
}

/// PlayerTrainedUnits also sees free units initialized with a city.
pub fn trained_builder_bonus(ctx: &Evaluation) -> i32 {
    [Channel::BuilderCharges, Channel::TrainedBuilderCharges]
        .into_iter()
        .map(|channel| ctx.sum_i32(TargetKind::Player, channel))
        .sum()
}

mod grants;
pub use grants::{ReligiousPurchase, religious_purchase};
pub(crate) use grants::{
    best_unit, grant_at_origin, grant_best_unit, grant_exact_in_city, grant_formation,
    grant_founding, grant_in_city, grant_meteor_unit,
};

pub(crate) fn record_training(world: &mut WorldMut<'_>, owner: c6_core::PlayerId, kind: UnitKind) {
    let def = world.rules().unit(kind);
    // UnitCreated gossip tests Game::Stats == 1 during initialization.
    // Stock training and free grants update only Player::Stats afterward.
    // Those counters drive prices, but cannot qualify a unit for news.
    {
        world.record_training(owner, kind);
    }
    // A purchase or a completed copy raises the live price in every
    // city, including another city's already funded order.
    if def.cost_progression != 0 {
        cost::refresh_unit_prices(world, owner, |k| k == kind);
    }
}
