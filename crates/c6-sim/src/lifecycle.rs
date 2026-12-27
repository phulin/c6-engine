//! Entity lifecycle transitions: city founding, player defeat, and victory evaluation.

pub(crate) mod free_cities;
pub mod ownership;
pub(crate) mod settlement;
mod structures;
pub use settlement::observed_found_site;
pub(crate) use structures::move_capital;

use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::economy;
use c6_core::{CityId, DistrictId, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{
    CitizenFocus, City, District, GameState, PlayerKind, Victory, VictoryKind, WorldMut,
};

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

pub fn apply_found_city(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    settler_id: UnitId,
    plot: PlotId,
    name: String,
) -> CityId {
    let colonization =
        crate::progression::religion::benefits::colonial_religion(rules, world.state(), actor);
    world.remove_unit(settler_id);

    let first_acquisition = !world.state().ever_had_city(actor);
    let is_first_city = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.kind != PlayerKind::FreeCities && p.original_capital.is_none());

    // Claim center + unowned ring-1 plots.
    let mut territory = Vec::with_capacity(7);
    // Let transfer_territory detach the center's old workers and locks
    // before the board is indexed under the new city.
    let previous = world.state().board().city_owner(plot);
    if previous.is_none() {
        territory.push(plot);
    }
    let adjacent = world.state().board().geometry().neighbors_raw(plot);
    for n in adjacent {
        if let Some(np) = n.into_option()
            && world.state().board().owner(np).is_none()
        {
            territory.push(np);
        }
    }

    let state = world.state();
    let continent = state.board().continent(plot);
    let overseas = state
        .players()
        .get(actor)
        .and_then(|p| state.cities().get(p.capital))
        .is_some_and(|c| {
            let home = state.board().continent(c.plot);
            home != 0 && continent != 0 && home != continent
        });
    let opening = state.start_era().opening();
    let first_city_at_founding = state
        .players()
        .get(actor)
        .is_some_and(|p| p.cities.is_empty());
    let population = opening.settlement(first_city_at_founding).population
        + if overseas {
            crate::modifiers::sum_i32(
                rules,
                state,
                c6_rules::TargetKind::Player,
                c6_rules::Channel::OverseasPopulation,
                &crate::modifiers::EvalContext::for_player(actor),
            )
            .max(0) as u16
        } else {
            0
        };
    let rebuilt: Vec<_> = territory
        .iter()
        .copied()
        .filter(|&p| {
            state.board().improvement(p).is_some()
                && state.board().improvement_owner(p) != Some(actor)
        })
        .collect();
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
        siphoned_gold: 0,
        works: Vec::new(),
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
        population,
        food_stored: 0,
        food_fraction: 0,
        culture_stored: 0,
        culture_border_count: 0,
        next_culture_plot: None,
        plots_acquired: territory.iter().filter(|&&p| p != plot).count() as u32,
        loyalty: 100,
        identity: Default::default(),
        ever_generated_power: false,
        power_demand: 0,
        terrestrial_lasers: 0,
        power_supplied: 0,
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
        buildings: c6_core::BitMask128::EMPTY,
        pillaged_buildings: c6_core::BitMask128::EMPTY,
        building_eras: Vec::new(),
        building_plots: Vec::new(),
        queue: Vec::new(),
        suspended: Vec::new(),
        production_overflow: 0,
        overflow_fraction: 0,
        production_salvage: 0,
        project_yields_q8: [0; 4],
        used_project_charge: false,
        citizen_focus: CitizenFocus::Balanced,
        weariness_amenities: 0,
        luxury_amenities: 0,
        wonder_amenities: 0,
        incoming_trade_bonuses: 0,
        medici_bank: None,
        military_loyalty: 0,
        engineers: Default::default(),
        trading_posts: Default::default(),
        foreign_routes_passing_through: 0,
        faiths: Vec::new(),
    });

    if let Some(old) = previous {
        world.transfer_territory(city_id, plot);
        economy::reassign_citizens(rules, world, old);
    }
    for p in rebuilt {
        crate::progression::constructed_improvement(rules, world, p);
    }
    for claimed in adjacent.into_iter().filter_map(PlotId::into_option) {
        let board = world.state().board();
        if let Some(old) = board.city_owner(claimed)
            && old != city_id
            && board.owner(claimed) == Some(actor)
            && board.district(claimed).is_none()
        {
            crate::climate::coast::claim(rules, world, city_id, claimed);
            economy::reassign_citizens(rules, world, old);
        }
        if world.state().board().city_owner(claimed) == Some(city_id) {
            crate::world::activate_annexed_plot(rules, world, claimed);
        }
    }
    crate::combat::air::annexed(rules, world, plot);

    crate::economy::routes::automatic(rules, world, actor, plot);
    world.insert_district(District {
        construction_cost: 0,
        suspended_progress: 0,
        suspended_fraction: 0,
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
    crate::progression::boosts::population(rules, world, city_id);
    crate::progression::boosts::on_city_founded(rules, ids, world, actor, plot);
    crate::diplomacy::statements::founded(world, actor, plot, is_first_city);
    economy::reassign_citizens(rules, world, city_id);
    crate::movement::borders::center(rules, world, plot);
    city_id
}

/// Capture decisions temporarily defer actual elimination, but XP2 charges
/// the last-city penalty based on whether the prior owner survives the loss.
pub(crate) fn survives(rules: &CompiledRules, state: &GameState, p: &c6_state::Player) -> bool {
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
                .is_some_and(|u| rules.unit(u.kind).flags.can_found_city)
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
            // Recall borrowed forces before destroying the defeated player's army.
            crate::diplomacy::levy::recall_for(rules, world, pid);
            crate::diplomacy::statements::destroyed(world, pid);
            crate::diplomacy::congress::emergency::destroyed(rules, world, pid);
            crate::diplomacy::congress::competitions::destroyed(world, pid);
            let p = world.state().players().get(pid).unwrap();
            // Remove all remaining units of the defeated player.
            let units = p.units.clone();
            for uid in units {
                world.remove_unit(uid);
            }
            if let Some(mut pm) = world.player_mut(pid) {
                pm.set_alive(false);
            }
            crate::diplomacy::influence::destroyed(world, pid);
            world.edit_quests(|q| q.cancel_for(pid));
            world.forget_army(pid);
            ownership::reset_occupation(world, pid, None);
            // OnPlayerDestroyed resets the war-change turn even for
            // peaceful pairs. A liberated player inherits that truce.
            // This is not a negotiated peace or weariness reduction.
            for other in 0..world.state().players().slot_count() {
                let other = PlayerId::from_index(other);
                if other != pid {
                    world.end_war(other, pid, true);
                }
            }
            defeated.push(pid);
        }
    }
    defeated
}

mod victory;
pub(crate) use victory::{action_victory, activation_victory, science, score_leader};
pub use victory::{evaluate_victory, victory_score};
