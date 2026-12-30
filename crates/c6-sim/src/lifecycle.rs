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
use crate::state::{CitizenFocus, City, District, GameState, PlayerKind, Victory, VictoryKind};
use c6_core::{CityId, DistrictId, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, StockIds};

pub const CITY_MIN_RANGE: u32 = 3;

pub(crate) fn settlement_disabled(
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
) -> bool {
    crate::modifiers::has_flag(
        rules,
        state,
        c6_rules::RuleFlag::SettlementDisabled,
        &crate::modifiers::EvalContext::for_player(owner),
    )
}

pub fn can_found_city(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    settler_id: UnitId,
) -> Result<PlotId, &'static str> {
    let unit = state.units().get(settler_id).ok_or("unknown unit")?;
    if unit.owner != actor {
        return Err("unit not owned");
    }
    let def = rules.unit(unit.kind);
    if !def.flags.can_found_city {
        return Err("unit cannot found cities");
    }
    if settlement_disabled(rules, state, actor) {
        return Err("city founding disabled");
    }
    if unit.movement.is_zero() || unit.embarked {
        return Err("settler cannot found here");
    }
    let plot = unit.plot;
    settlement::site(rules, state, actor, plot, false)?;
    Ok(plot)
}

/// City::Placement uses the player's home continent. A temporary
/// replacement capital does not change it.
pub(crate) fn placement_population(
    rules: &CompiledRules,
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
        population += crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Player,
            c6_rules::Channel::OverseasPopulation,
            &crate::modifiers::EvalContext::for_player(actor),
        )
        .max(0) as u16;
    }
    (population, first)
}

pub fn apply_found_city(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    settler_id: UnitId,
    plot: PlotId,
    name: String,
) -> CityId {
    create_city(rules, ids, world, actor, Some(settler_id), plot, name)
}

pub(crate) fn create_city(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    settler_id: Option<UnitId>,
    plot: PlotId,
    name: String,
) -> CityId {
    // FoundCity::Start clears the feature before Cities::Create assigns
    // ownership. The removal observer samples the plot owner immediately.
    let feature = world.state().board().feature(plot);
    let removable = rules.feature_removal.iter().any(|&(f, _)| f == feature);
    let has_settler = settler_id.is_some_and(|id| id.is_some());
    if has_settler && removable {
        world.set_feature(plot, c6_rules::Feature::None);
    }
    let colonization =
        crate::progression::religion::benefits::colonial_religion(rules, world.state(), actor);

    let first_acquisition = !world.state().ever_had_city(actor);
    let is_first_city = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.kind != PlayerKind::FreeCities && p.original_capital.is_none());

    // The capital has a fixed name. XP2 draws once for later automatic
    // names, before founding effects (Standard 58940, bound 55). The
    // simulator does not yet localize the name selected by this draw.
    if has_settler && !is_first_city && name.is_empty() {
        world.gameplay_rng().draw_index(55);
    }

    // Keep the previous working city indexed until its workers are released.
    let previous = world.state().board().city_owner(plot);
    let territory = previous.is_none().then_some(plot).into_iter().collect();
    let (population, first_city_at_founding) =
        placement_population(rules, world.state(), actor, plot);
    let outer = crate::economy::defenses::player_capacity(rules, world.state(), actor);
    // Player::Cities records transfers too, but dispatches the first-settlement
    // signal only for new cities. Capture history is retained after loss.
    let continent = world.state().board().continent(plot);
    let new_continent = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| !p.settled_continents.contains(&continent));
    let city_id = world.insert_city(City {
        ownership_generation: 0,
        siphoned_gold: 0,
        works: Vec::new(),
        venues: Vec::new(),
        id: CityId::NONE,
        owner: actor,
        original_owner: actor,
        owner_before_occupation: None,
        occupied: false,
        occupation_grievances: Vec::new(),
        is_original_capital: is_first_city,
        first_city_at_founding,
        name,
        plot,
        population: 0,
        food_stored: 0,
        food_fraction: 0,
        growth_rounding_q8: 0,
        industry_rounding: Default::default(),
        growth_notices: Default::default(),
        culture_stored: 0,
        culture_fraction: 0,
        culture_border_count: 0,
        next_culture_plot: None,
        plots_acquired: 0,
        loyalty: 100,
        identity: Default::default(),
        ever_generated_power: false,
        last_power_notice: 0,
        pending_power_changes: Default::default(),
        pending_renewables: Vec::new(),
        power_demand: 0,
        terrestrial_lasers: 0,
        orbital_speed: 0,
        construction_rounding: Default::default(),
        project_rounding: Default::default(),
        power_supplied: 0,
        free_power_at_dispatch: 0,
        hp: 200,
        max_hp: 200,
        outer_hp: outer,
        outer_max_hp: outer,
        strikes_remaining: u8::from(outer > 0),
        founded_turn: world.state().turn(),
        territory,
        worked_plots: Vec::new(),
        locked_plots: Vec::new(),
        districts: Vec::new(),
        wonder_districts: Vec::new(),
        zoning: Vec::new(),
        // PlayerCities receives OnCityBuilt. Only building yield effects
        // consult this snapshot. On transfer CopyBuildings then overwrites
        // the new component from a temporary copy with empty yield arrays.
        erased_building_cards: Default::default(),
        erased_building_percent: Vec::new(),
        erased_consulate_faith: 0,
        building_legacies: world.state().players().get(actor).unwrap().gp_bonuses,
        buildings: c6_core::BitMask128::EMPTY,
        pillaged_buildings: c6_core::BitMask128::EMPTY,
        full_cost_repairs: c6_core::BitMask128::EMPTY,
        barrier_repair_credit: None,
        building_eras: Vec::new(),
        building_plots: Vec::new(),
        repair_plots: Vec::new(),
        construction_requests: Vec::new(),
        queue: Vec::new(),
        suspended: Vec::new(),
        production_overflow: 0,
        overflow_fraction: 0,
        previous_production: None,
        production_salvage: 0,
        project_yields_q8: [0; 4],
        used_project_charge: false,
        citizen_focus: CitizenFocus::Balanced,
        weariness_amenities: 0,
        luxury_amenities: 0,
        park_amenities: 0,
        wonder_amenities: 0,
        incoming_trade_bonuses: 0,
        medici_bank: None,
        military_loyalty: 0,
        engineers: Default::default(),
        trading_posts: Default::default(),
        foreign_routes_passing_through: 0,
        faiths: Vec::new(),
        next_religion: Default::default(),
        inherited_religion: Default::default(),
    });

    if let Some(old) = previous {
        world.transfer_territory(city_id, plot);
        economy::reassign_citizens(rules, world, old);
    }
    // Direct City::Placement without a founding unit clears after claim.
    if !has_settler && removable {
        world.set_feature(plot, c6_rules::Feature::None);
    }
    if world.state().board().improvement(plot).is_some() {
        world.set_improvement(plot, c6_core::ImprovementKind::NONE);
        // SetDistrictType destroys the old extractor before completing
        // its replacement, even if the resulting supply is identical.
        economy::site_supply_changed(rules, world, plot);
    }
    crate::combat::air::annexed(rules, world, plot);

    crate::economy::routes::automatic(rules, world, actor, plot);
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
        kind: ids.city_center,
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
    economy::site_supply_changed(rules, world, plot);
    crate::diplomacy::agendas::structure(rules, world, city_id);
    world.edit_city(city_id, |c| c.population = population);
    // Initial population changes the secular follower count from zero.
    crate::progression::religion::benefits::report_followers(world, city_id, None);
    crate::progression::archaeology::district_completed(rules, world, actor, plot);
    crate::progression::boosts::population(rules, world, city_id);
    world.report_city_population(city_id);
    victory::city_acquired(world);
    if new_continent
        && world
            .state()
            .players()
            .get(actor)
            .is_some_and(|p| p.home_continent != Some(continent))
    {
        crate::traits::foreign_settlement(rules, world, actor, city_id, plot);
    }
    economy::borders::founding(rules, world, city_id);
    crate::world::activate_site(rules, world, plot, None);
    crate::world::founding(rules, ids, world, actor, city_id);
    if is_first_city {
        economy::create_building(rules, world, city_id, ids.palace);
    }

    crate::diplomacy::loyalty::refresh_trend(rules, world, city_id);
    economy::district_cost::refresh_all(rules, world, actor);
    if let Some(rel) = colonization {
        crate::progression::religion::benefits::change(rules, world, city_id, |c| {
            let amount = c.pressure_needed_q8(rel).saturating_mul(2);
            c.add_pressure_q8(rel, amount);
        });
    }
    gossip::notify(world, Gossip::Settled(city_id), actor, None);
    if first_acquisition {
        crate::progression::religion::grant_pantheon_unit(rules, world, actor);
    }
    crate::traits::acquired(rules, world, actor, city_id);
    crate::traits::found(rules, world, actor, city_id, is_first_city);
    crate::progression::ages::settlement::founded(rules, world, actor, plot);
    crate::progression::boosts::on_city_founded(rules, ids, world, actor, plot);
    crate::diplomacy::statements::founded(world, actor, plot, is_first_city);
    crate::diplomacy::congress::emergency::hostile::founded(rules, world, actor, city_id);
    economy::reassign_citizens(rules, world, city_id);
    // During conversion the defending clan still occupies the center
    // until ChangeOwner runs immediately after creation.
    if settler_id.is_some() {
        crate::movement::borders::center(rules, world, plot);
    }
    crate::diplomacy::agendas::districts::changed(rules, world, actor);
    crate::diplomacy::neighbors::city_changed(world, actor);
    crate::world::barbarians::deals::city_built(rules, world, actor);
    // Cities::Create dispatches OnCityBuilt synchronously. City grants
    // can share the founder's civilian slot until FoundCity::Start
    // schedules its delayed destruction after creation and conversion.
    if let Some(id) = settler_id.filter(|id| id.is_some()) {
        // DelayedDestroy splits the founder after ownership changes.
        // The new border can already affect the escort's movement.
        crate::movement::change_escort(rules, world, id, None);
        destroy_unit(rules, world, id);
    }
    city_id
}

/// PlayerDefaultDefeat checks the surviving cities before the captor
/// decides whether to keep, raze or liberate the city.
pub(crate) fn survives(rules: &CompiledRules, state: &GameState, p: &crate::state::Player) -> bool {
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

pub fn reconcile_defeats(rules: &CompiledRules, world: &mut WorldMut<'_>) -> Vec<PlayerId> {
    defeats(rules, world, false)
}

pub(crate) fn defeats(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    time: bool,
) -> Vec<PlayerId> {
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
                !survives(rules, world.state(), p)
            })
        {
            eliminate(rules, world, pid);
            defeated.push(pid);
        }
    }
    defeated
}

/// PlayerDefaultDefeat listens to destruction of the founding unit. Run
/// the callbacks before creating any replacement or continuing the move.
/// Raw WorldMut removal is also used during defeat cleanup itself.
pub(crate) fn destroy_unit(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    id: UnitId,
) -> Option<crate::state::Unit> {
    let unit = world.delay_unit_death(id)?;
    check_last_settler(rules, world, &unit);
    Some(unit)
}

pub(crate) fn delete_unit(rules: &CompiledRules, world: &mut WorldMut<'_>, id: UnitId) {
    if let Some(unit) = world.remove_unit(id) {
        check_last_settler(rules, world, &unit);
    }
}

fn check_last_settler(rules: &CompiledRules, world: &mut WorldMut<'_>, unit: &crate::state::Unit) {
    if rules.unit(unit.kind).flags.can_found_city
        && let Some(p) = world.state().players().get(unit.owner)
        && p.alive
        && !survives(rules, world.state(), p)
    {
        lose_seat(rules, world, unit.owner, p.kind == PlayerKind::Major);
    }
}

/// Cities::Destroy marks the outgoing city for delayed death before
/// destroying its components. It still belongs to this seat, but cannot
/// prevent PlayerDefaultDefeat, including during a transfer.
pub(crate) fn losing_city(rules: &CompiledRules, world: &mut WorldMut<'_>, city: CityId) {
    let owner = world.state().cities().get(city).unwrap().owner;
    let p = world.state().players().get(owner).unwrap();
    if p.alive && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState) && p.cities == [city]
    {
        lose_seat(rules, world, owner, p.kind == PlayerKind::Major);
    }
}

fn lose_seat(rules: &CompiledRules, world: &mut WorldMut<'_>, owner: PlayerId, major: bool) {
    eliminate(rules, world, owner);
    // OnPlayerDestroyed runs before a capture creates the new unit or
    // transfers the old city. Only living capital holders count.
    if let Some(v) = victory::action_victory(world.state(), major) {
        world.claim_victory(v);
    }
}

fn eliminate(rules: &CompiledRules, world: &mut WorldMut<'_>, pid: PlayerId) {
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
    // OnPlayerDestroyed clears real tokens. A nonzero withdrawal
    // triggers UpdateSuzerain even for a newly defeated host or donor.
    for i in contested.iter_ones() {
        let minor = PlayerId::from_index(i);
        if world.state().suzerain(minor) == Some(pid)
            && world.state().diplomacy().get(pid, minor).envoys_sent != 0
        {
            world.report_usurpation(pid, minor);
        }
    }
    if let Some(old) = patron
        && world
            .state()
            .players()
            .iter()
            .any(|(sender, _)| world.state().diplomacy().get(sender, pid).envoys_sent != 0)
    {
        world.report_usurpation(old, pid);
    }
    world.mark_defeated(pid);
    if let Some(old) = patron {
        crate::economy::envoys::lost_patronage(rules, world, old, pid);
    }
    crate::diplomacy::opinion::religious_contact_changed(world, pid);
    world.update_player_sight(pid, |p, _, _| {
        p.visible.clear();
        p.detection.clear();
    });
    for i in contested.iter_ones() {
        let minor = PlayerId::from_index(i);
        if let Some(patron) = world.state().suzerain(minor) {
            crate::visibility::grant_map(rules, world, minor, patron);
        }
    }
    // Recall borrowed forces before destroying the defeated player's army.
    crate::diplomacy::levy::recall_for(rules, world, pid);
    crate::diplomacy::statements::destroyed(world, pid);
    crate::diplomacy::congress::emergency::destroyed(rules, world, pid);
    crate::diplomacy::congress::competitions::destroyed(world, pid);
    let p = world.state().players().get(pid).unwrap();
    // Remove all remaining units of the defeated player.
    let units = p.units.clone();
    for uid in units {
        world.delay_unit_death(uid);
    }
    crate::diplomacy::influence::destroyed(world, pid);
    world.edit_quests(|q| q.cancel_for(pid));
    world.forget_army(pid);
    crate::espionage::defeated(rules, world, pid);
    ownership::reset_occupation(world, pid, None);
    // OnPlayerDestroyed resets the war-change turn even for
    // peaceful pairs. A liberated player inherits that truce.
    // This is not a negotiated peace or weariness reduction.
    world.reset_wars_on_defeat(pid);
}

mod victory;
pub use victory::evaluate_victory;
pub(crate) use victory::{action_victory, activation_victory, science, score_leader};
pub(crate) mod score;
pub use score::{ScoreBreakdown, live_score, victory_score};
