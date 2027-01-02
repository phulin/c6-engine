//! Entity lifecycle transitions: city founding, player defeat, and victory evaluation.

pub(crate) mod free_cities;
pub mod ownership;
pub(crate) mod settlement;
mod structures;
pub use settlement::observed_found_site;
pub(crate) use structures::move_capital;

use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::economy;
use crate::state::{City, District, GameState, PlayerKind, Victory, VictoryKind};
use c6_core::{CityId, DistrictId, EntityId, PlayerId, PlotId, UnitId};

pub const CITY_MIN_RANGE: u32 = 3;

pub(crate) fn settlement_disabled(state: &GameState, owner: PlayerId) -> bool {
    crate::modifiers::Evaluation::for_player(state, owner)
        .has_flag(c6_rules::RuleFlag::SettlementDisabled)
}

pub fn can_found_city(
    state: &GameState,
    actor: PlayerId,
    settler_id: UnitId,
) -> Result<PlotId, &'static str> {
    let rules = state.rules();
    let unit = state.units().get(settler_id).ok_or("unknown unit")?;
    if unit.owner != actor {
        return Err("unit not owned");
    }
    let def = rules.unit(unit.kind);
    if !def.flags.can_found_city {
        return Err("unit cannot found cities");
    }
    if settlement_disabled(state, actor) {
        return Err("city founding disabled");
    }
    if unit.movement.is_zero() || unit.embarked {
        return Err("settler cannot found here");
    }
    let plot = unit.plot;
    settlement::site(state, actor, plot, false)?;
    Ok(plot)
}

/// City::Placement uses the player's home continent. A temporary
/// replacement capital does not change it.
pub(crate) fn placement_population(
    state: &GameState,
    actor: PlayerId,
    plot: PlotId,
) -> (u16, bool) {
    let player = state.players().get(actor).unwrap();
    let first = player.cities.is_empty();
    let continent = state.board().continent(plot);
    let mut population = state.start_era().opening().settlement(first).population;
    if continent != 0
        && player
            .home_continent
            .is_some_and(|home| home != 0 && home != continent)
    {
        population += crate::modifiers::Evaluation::for_player(state, actor)
            .sum_i32(
                c6_rules::TargetKind::Player,
                c6_rules::Channel::OverseasPopulation,
            )
            .max(0) as u16;
    }
    (population, first)
}

pub fn apply_found_city(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    settler_id: UnitId,
    plot: PlotId,
    name: String,
) -> CityId {
    create_city(world, actor, Some(settler_id), plot, name)
}

pub(crate) fn create_city(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    settler_id: Option<UnitId>,
    plot: PlotId,
    name: String,
) -> CityId {
    let rules = world.rules();
    // FoundCity::Start clears the feature before Cities::Create assigns
    // ownership. The removal observer samples the plot owner immediately.
    let feature = world.state().board().feature(plot);
    let removable = rules.feature_removal.iter().any(|&(f, _)| f == feature);
    let has_settler = settler_id.is_some_and(|id| id.is_some());
    if has_settler && removable {
        world.set_feature(plot, c6_rules::Feature::None);
    }
    let colonization = has_settler
        .then(|| crate::progression::religion::benefits::colonial_religion(world.state(), actor))
        .flatten();

    let first_acquisition = !world.state().ever_had_city(actor);
    let is_first_city = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.kind != PlayerKind::FreeCities && p.original_capital.is_none());

    let name = world.founding_name(actor, name);

    // Keep the previous working city indexed until its workers are released.
    let previous = world.state().board().city_owner(plot);
    let territory = previous.is_none().then_some(plot).into_iter().collect();
    let (population, first_city_at_founding) = placement_population(world.state(), actor, plot);
    let outer = crate::economy::defenses::player_capacity(world.state(), actor);
    // Player::Cities records transfers too, but dispatches the first-settlement
    // signal only for new cities. Capture history is retained after loss.
    let continent = world.state().board().continent(plot);
    let new_continent = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| !p.settled_continents.contains(&continent));
    let player = world.state().players().get(actor).unwrap();
    let mut city_legacies = c6_core::BitMask64::EMPTY;
    for &(bonus, source) in &player.city_legacy_sources {
        if source.is_none()
            || world.state().districts().get(source).is_some_and(|d| {
                world
                    .state()
                    .cities()
                    .get(d.city)
                    .is_some_and(|c| c.owner == actor)
            })
        {
            city_legacies.insert(bonus as usize);
        }
    }
    let city_id = world.insert_city(City {
        is_original_capital: is_first_city,
        first_city_at_founding,
        name,
        outer_hp: outer,
        outer_max_hp: outer,
        strikes_remaining: u8::from(outer > 0),
        territory,
        city_legacies,
        ..City::new(actor, plot, world.state().turn())
    });

    if let Some(old) = previous {
        world.transfer_territory(city_id, plot);
        economy::reassign_citizens(world, old);
    }
    // Direct City::Placement without a founding unit clears after claim.
    if !has_settler && removable {
        world.set_feature(plot, c6_rules::Feature::None);
    }
    if world.state().board().improvement(plot).is_some() {
        world.set_improvement(plot, c6_core::ImprovementKind::NONE);
        // SetDistrictType destroys the old extractor before completing
        // its replacement, even if the resulting supply is identical.
        economy::site_supply_changed(world, plot);
    }
    crate::combat::air::annexed(world, plot);

    crate::economy::routes::automatic(world, actor, plot);
    world.insert_district(District {
        construction_cost: 0,
        suspended_progress: 0,
        suspended_fraction: 0,
        repair_air_slots: 0,
        extra_regional_range: 0,
        extra_regional_production: 0,
        extra_regional_entertainment: 0,
        strikes_remaining: 0,
        last_damage_turn: None,
        id: DistrictId::NONE,
        city: city_id,
        kind: c6_core::DistrictKind::CityCenter,
        plot,
        completed: true,
        pillaged: false,
        hp: 200,
        max_hp: 200,
        outer_hp: 0,
        outer_max_hp: 0,
    });

    // Placement::Set completes the City Center before ChangePopulation.
    // OnDistrictConstructed can connect even a bonus resource and rank
    // this city for luxury allocation while demand is still zero.
    economy::site_supply_changed(world, plot);
    crate::diplomacy::agendas::structure(world, city_id);
    world.set_city_population(city_id, population);
    // Initial population changes the secular follower count from zero.
    crate::progression::religion::benefits::report_followers(world, city_id, None);
    crate::progression::archaeology::district_completed(world, actor, plot);
    crate::progression::boosts::population(world, city_id);
    victory::city_acquired(world);
    economy::borders::founding(world, city_id);
    crate::world::activate_site(world, plot, None);
    crate::world::founding(world, actor, city_id);
    gossip::notify(world, Gossip::Settled(city_id), actor, None);
    if first_acquisition {
        crate::progression::religion::grant_pantheon_unit(world, actor);
    }
    crate::traits::acquired(world, actor, city_id);
    crate::traits::found(world, actor, city_id, is_first_city);
    if is_first_city {
        crate::traits::capital_assigned(world, actor, city_id);
    }
    crate::progression::ages::settlement::founded(world, actor, plot);
    crate::progression::boosts::on_city_founded(world, actor, plot);
    crate::diplomacy::statements::founded(world, actor, plot, is_first_city);
    crate::diplomacy::congress::emergency::hostile::founded(world, actor, city_id);
    crate::diplomacy::agendas::districts::changed(world, actor);
    crate::diplomacy::neighbors::city_changed(world, actor);
    crate::diplomacy::agendas::walls_changed(world, actor);
    crate::diplomacy::agendas::population_changed(world);
    crate::world::barbarians::deals::city_built(world, actor);
    if new_continent
        && world
            .state()
            .players()
            .get(actor)
            .is_some_and(|p| p.home_continent != Some(continent))
    {
        crate::traits::foreign_settlement(world, actor, city_id, plot);
    }
    if first_city_at_founding
        && world.state().players().get(actor).unwrap().kind != PlayerKind::FreeCities
    {
        economy::create_building(world, city_id, c6_core::BuildingKind::Palace);
    }

    crate::diplomacy::loyalty::refresh_trend(world, city_id);
    economy::district_cost::refresh_all(world, actor);
    if let Some(rel) = colonization {
        let amount = world
            .cities()
            .get(city_id)
            .unwrap()
            .pressure_needed_q8(rel)
            .saturating_mul(2);
        crate::progression::religion::benefits::add_pressure(world, city_id, None, rel, amount);
    }
    economy::citizens::founding_assignment(world, city_id);
    // During conversion the defending clan still occupies the center
    // until ChangeOwner runs immediately after creation.
    if settler_id.is_some() {
        crate::movement::borders::center(world, plot);
    }
    // Cities::Create dispatches OnCityBuilt synchronously. City grants
    // can share the founder's civilian slot until FoundCity::Start
    // schedules its delayed destruction after creation and conversion.
    if let Some(id) = settler_id.filter(|id| id.is_some()) {
        // DelayedDestroy splits the founder after ownership changes.
        // The new border can already affect the escort's movement.
        crate::movement::change_escort(world, id, None);
        destroy_unit(world, id);
    }
    city_id
}

/// PlayerDefaultDefeat checks the surviving cities before the captor
/// decides whether to keep, raze or liberate the city.
pub(crate) fn survives(state: &GameState, p: &crate::state::Player) -> bool {
    let rules = state.rules();
    if !p.alive {
        return false;
    }
    if matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities) {
        return true;
    }
    // XP2 PlayerDefaultDefeat checks peak city count first. Even a
    // surviving Settler cannot rescue an established civilization.
    if state.ever_had_city(p.id) {
        return !p.cities.is_empty();
    }
    !state.ever_had_unit(p.id)
        || p.units.iter().any(|&id| {
            state
                .units()
                .get(id)
                .is_some_and(|u| u.hp > 0 && rules.unit(u.kind).flags.can_found_city)
        })
}

pub fn reconcile_defeats(world: &mut WorldMut<'_>) -> Vec<PlayerId> {
    defeats(world, false)
}

pub(crate) fn defeats(world: &mut WorldMut<'_>, time: bool) -> Vec<PlayerId> {
    let mut defeated = Vec::new();
    for slot in 0..world.state().players().slot_count() {
        let pid = PlayerId::from_index(slot);
        let Some(p) = world.state().players().get(pid) else {
            continue;
        };
        if p.alive
            && (if time {
                p.kind == PlayerKind::Major
            } else {
                !survives(world.state(), p)
            })
        {
            eliminate(world, pid);
            defeated.push(pid);
        }
    }
    defeated
}

/// PlayerDefaultDefeat listens to destruction of the founding unit. Run
/// the callbacks before creating any replacement or continuing the move.
/// Raw WorldMut removal is also used during defeat cleanup itself.
pub(crate) fn destroy_unit(world: &mut WorldMut<'_>, id: UnitId) -> Option<crate::state::Unit> {
    let unit = world.delay_unit_death(id)?;
    check_last_settler(world, &unit);
    Some(unit)
}

pub(crate) fn delete_unit(world: &mut WorldMut<'_>, id: UnitId) {
    if let Some(unit) = world.remove_unit(id) {
        check_last_settler(world, &unit);
    }
}

fn check_last_settler(world: &mut WorldMut<'_>, unit: &crate::state::Unit) {
    let rules = world.rules();
    if rules.unit(unit.kind).flags.can_found_city
        && let Some(p) = world.state().players().get(unit.owner)
        && p.alive
        && !survives(world.state(), p)
    {
        lose_seat(world, unit.owner, p.kind == PlayerKind::Major);
    }
}

/// Cities::Destroy marks the outgoing city for delayed death before
/// destroying its components. It still belongs to this seat, but cannot
/// prevent PlayerDefaultDefeat, including during a transfer.
pub(crate) fn losing_city(world: &mut WorldMut<'_>, city: CityId) {
    let owner = world.state().cities().get(city).unwrap().owner;
    let p = world.state().players().get(owner).unwrap();
    let major = p.kind == PlayerKind::Major;
    let last = p.alive && (major || p.kind == PlayerKind::CityState) && p.cities == [city];
    // Cities::Destroy removes visiting governors in living major order.
    // Each departure can change the patron while the city still owns its
    // territory. Defeat itself resets wars without expelling the conqueror.
    if p.kind == PlayerKind::CityState {
        for i in 0..world.state().players().slot_count() {
            let id = PlayerId::from_index(i);
            if world.state().players().get(id).is_some_and(|p| {
                p.alive && p.kind == PlayerKind::Major && p.governor_at(city).is_some()
            }) {
                let before =
                    crate::diplomacy::influence::Influence::before(world.state(), owner, id);
                world.unassign_governor(id, city);
                before.resolve(world, id);
            }
        }
    }
    if last {
        lose_seat(world, owner, major);
    }
}

fn lose_seat(world: &mut WorldMut<'_>, owner: PlayerId, major: bool) {
    eliminate(world, owner);
    // OnPlayerDestroyed runs before a capture creates the new unit or
    // transfers the old city. Only living capital holders count.
    if let Some(v) = victory::action_victory(world.state(), major) {
        world.claim_victory(v);
    }
}

fn eliminate(world: &mut WorldMut<'_>, pid: PlayerId) {
    // A defeated major can break an envoy tie or leave a new incumbent.
    // Count the old patron before removing the seat from suzerain eligibility.
    let mut contested = c6_core::BitMask64::EMPTY;
    if world
        .state()
        .players()
        .get(pid)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        for (id, p) in world.state().players().iter() {
            if p.alive
                && p.kind == PlayerKind::CityState
                && world.state().effective_envoys(pid, id) >= 3
                && world.state().suzerain(id).is_none_or(|owner| owner == pid)
            {
                contested.insert(id.index());
            }
        }
    }
    let patron = world.state().suzerain(pid);
    world.mark_defeated(pid);
    if let Some(old) = patron {
        crate::economy::envoys::lost_patronage(world, old, pid);
    }
    crate::diplomacy::opinion::major_status_changed(world, pid);
    world.clear_visible(pid);
    world.clear_detection(pid);
    world.reconcile_post_reports(pid, false);
    for i in contested.iter_ones() {
        let minor = PlayerId::from_index(i);
        if let Some(patron) = world.state().suzerain(minor) {
            crate::visibility::grant_map(world, minor, patron);
        }
    }
    crate::diplomacy::statements::destroyed(world, pid);
    crate::diplomacy::congress::emergency::destroyed(world, pid);
    crate::diplomacy::congress::competitions::destroyed(world, pid);
    let p = world.state().players().get(pid).unwrap();
    // Remove all remaining units of the defeated player.
    let units = p.units.clone();
    for uid in units {
        world.delay_unit_death(uid);
    }
    // ReturnLeviedMilitary skips delayed deaths, including the defeated
    // commander's borrowed units. A fallen provider still loses its cohort.
    crate::diplomacy::levy::recall_for(world, pid);
    crate::diplomacy::influence::destroyed(world, pid);
    world.cancel_quests_for(pid);
    world.forget_army(pid);
    crate::espionage::defeated(world, pid);
    ownership::reset_occupation(world, pid, None);
    // OnPlayerDestroyed resets the war-change turn even for
    // peaceful pairs. A liberated player inherits that truce.
    // This is not a negotiated peace or weariness reduction.
    world.reset_wars_on_defeat(pid);
}

mod victory;
pub use victory::evaluate_victory;
pub(crate) use victory::{action_victory, activation_victory, science};
pub(crate) mod score;
pub use score::{ScoreBreakdown, live_score, victory_score};
