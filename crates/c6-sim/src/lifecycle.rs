//! Entity lifecycle transitions: city founding, player defeat, and victory evaluation.

pub mod ownership;
mod structures;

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
    let b = state.board();
    if !b.is_passable_land(plot) || b.natural_wonder(plot).is_some() || b.owner(plot).is_some() {
        return Err("invalid plot for city founding");
    }
    let geom = b.geometry();
    for (_, city) in state.cities().iter() {
        let dist = geom.distance(city.plot, plot);
        let same_continent = b.continent(city.plot) == b.continent(plot);
        let min_dist = if same_continent {
            CITY_MIN_RANGE + 1
        } else {
            CITY_MIN_RANGE
        };
        if dist < min_dist {
            return Err("too close to an existing city");
        }
    }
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

    let is_first_city = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.kind != PlayerKind::FreeCities && p.original_capital.is_none());

    // Claim center + unowned ring-1 plots.
    let mut territory = Vec::with_capacity(7);
    territory.push(plot);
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
    let population = if overseas {
        1 + crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Player,
            c6_rules::Channel::OverseasPopulation,
            &crate::modifiers::EvalContext::for_player(actor),
        )
        .max(0) as u16
    } else {
        1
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
        name,
        plot,
        population,
        food_stored: 0,
        culture_stored: 0,
        culture_border_count: 0,
        loyalty: 100,
        identity: Default::default(),
        power_demand: 0,
        terrestrial_lasers: 0,
        power_supplied: 0,
        hp: 200,
        max_hp: 200,
        outer_hp: outer,
        outer_max_hp: outer,
        ranged_attack_used: false,
        founded_turn: world.state().turn(),
        territory,
        worked_plots: Vec::new(),
        locked_plots: Vec::new(),
        districts: Vec::new(),
        buildings: c6_core::BitMask128::EMPTY,
        pillaged_buildings: c6_core::BitMask128::EMPTY,
        building_eras: Vec::new(),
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
        faiths: Vec::new(),
    });

    for p in rebuilt {
        crate::progression::constructed_improvement(rules, world, p);
    }
    for claimed in adjacent.into_iter().filter_map(PlotId::into_option) {
        if world.state().board().city_owner(claimed) == Some(city_id) {
            crate::world::activate_annexed_plot(rules, world, claimed);
        }
    }
    crate::world::activate_annexed_plot(rules, world, plot);

    crate::economy::routes::automatic(rules, world, actor, plot);
    world.insert_district(District {
        construction_cost: 0,
        suspended_progress: 0,
        suspended_fraction: 0,
        extra_regional_range: 0,
        extra_regional_production: 0,
        extra_regional_entertainment: 0,
        last_strike_turn: None,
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

    crate::world::founding(rules, ids, world, actor, city_id);
    if is_first_city {
        world.add_city_building(city_id, ids.palace);
    }

    economy::district_cost::refresh_all(rules, world, actor);
    if let Some(rel) = colonization {
        crate::progression::religion::benefits::change(rules, world, city_id, |c| {
            let amount = c.pressure_needed_q8(rel).saturating_mul(2);
            c.add_pressure_q8(rel, amount);
        });
    }
    crate::traits::acquired(rules, world, actor, city_id);
    crate::traits::found(rules, world, actor, city_id, is_first_city);
    crate::progression::ages::settlement::founded(rules, world, actor, plot);
    crate::progression::boosts::population(rules, world, city_id);
    crate::progression::boosts::on_city_founded(rules, ids, world, actor, plot);
    crate::diplomacy::statements::founded(world, actor, plot, is_first_city);
    economy::reassign_citizens(rules, world, city_id);
    city_id
}

/// Capture decisions temporarily defer actual elimination, but XP2 charges
/// the last-city penalty based on whether the prior owner survives the loss.
pub(crate) fn survives(rules: &CompiledRules, state: &GameState, p: &c6_state::Player) -> bool {
    p.alive
        && (p.kind == PlayerKind::Barbarian
            || !p.cities.is_empty()
            || p.units.iter().any(|&id| {
                state
                    .units()
                    .get(id)
                    .is_some_and(|u| rules.unit(u.kind).flags.can_found_city)
            }))
}

/// Eliminate any player with 0 cities and 0 settlers (except Barbarians with live camps/units).
pub fn reconcile_defeats(rules: &CompiledRules, world: &mut WorldMut<'_>) -> Vec<PlayerId> {
    let mut defeated = Vec::new();
    for slot in 0..world.state().players().slot_count() {
        let pid = PlayerId::from_index(slot);
        let Some(p) = world.state().players().get(pid) else {
            continue;
        };
        if p.alive && !survives(rules, world.state(), p) {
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
            world.edit_quests(|q| q.cancel_for(pid));
            world.forget_army(pid);
            ownership::reset_occupation(world, pid, None);
            for other in world.state().diplomacy().war_mask(pid).iter_ones() {
                world.end_war(pid, PlayerId::from_index(other), false);
            }
            defeated.push(pid);
        }
    }
    defeated
}

/// Evaluate victory conditions (Domination, Science, Score at turn limit, Last Major Standing).
pub fn evaluate_victory(state: &GameState) -> Option<Victory> {
    evaluate_victory_with_rules(c6_rules::stock_rules().0, state)
}

pub(crate) fn evaluate_victory_with_rules(
    rules: &CompiledRules,
    state: &GameState,
) -> Option<Victory> {
    if let Some(v) = state.victory() {
        return Some(v);
    }
    if state.pending_capture().is_some() {
        return None;
    }
    let turn = state.turn();

    // 1. Living major civilizations check.
    let mut living_majors = c6_core::BitMask64::EMPTY;
    let mut capitals = 0;
    let mut sole_owner = None;
    let mut first_team = None;
    let mut split = false;
    let mut unfounded = false;
    for (id, p) in state
        .players()
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
    {
        if p.alive {
            living_majors.insert(id.index());
            split |= *first_team.get_or_insert(p.team) != p.team;
            unfounded |= p.original_capital.is_none();
        }
        if p.original_capital.is_some() {
            let owner = state
                .cities()
                .get(p.original_capital)
                .and_then(|c| state.team_of(c.owner));
            if capitals == 0 {
                sole_owner = owner;
            } else if owner != sole_owner {
                sole_owner = None;
            }
            capitals += 1;
        }
    }
    let majors = || living_majors.iter_ones().map(PlayerId::from_index);

    // 2. Last major standing or sole owner of all original capitals.
    if let Some(winner) = if !split {
        majors().next()
    } else {
        majors().find(|&id| !unfounded && capitals >= 2 && state.team_of(id) == sole_owner)
    } {
        return Some(Victory {
            winner,
            kind: VictoryKind::Domination,
            turn,
        });
    }

    // 3. The expedition must reach its destination.
    for major in majors() {
        if state.players().get(major).is_some_and(|p| {
            p.space.space_stage >= 4
                && p.space.expedition_distance
                    >= c6_rules::SpaceProject::distance(state.game_speed())
        }) {
            return Some(Victory {
                winner: state.team_representative(major)?,
                kind: VictoryKind::Science,
                turn,
            });
        }
    }

    // 4. Religious Victory.
    if let Some(v) = crate::progression::religion::evaluate_religious_victory(state) {
        return Some(v);
    }

    // 5. Culture Victory.
    if let Some(v) = crate::progression::culture::evaluate_culture_victory(state) {
        return Some(v);
    }

    // 6. Diplomatic Victory: >= 20 Diplomatic Victory Points.
    for major in majors() {
        if state
            .players()
            .get(major)
            .is_some_and(|p| p.diplomatic_victory_points >= 20)
        {
            return Some(Victory {
                winner: state.team_representative(major)?,
                kind: VictoryKind::Diplomacy,
                turn,
            });
        }
    }

    // 5. Score Victory at turn limit.
    if state.turn_limit() > 0 && turn >= state.turn_limit() {
        let winner = score_leader(rules, state);
        if let Some(winner) = winner {
            return Some(Victory {
                winner,
                kind: VictoryKind::Score,
                turn,
            });
        }
    }

    None
}

/// XP2 ScoringLineItems and Player::Scoring. Each major freezes its score
/// on first activation before research and production. Yet-to-act players
/// contribute their live score.
pub fn victory_score(r: &CompiledRules, s: &GameState, id: PlayerId) -> i32 {
    let Some(p) = s.players().get(id) else {
        return 0;
    };
    if p.score_turn == Some(s.turn()) {
        return p.score;
    }
    let mut total = p.ages.era_score
        + 2 * (p.techs.count() + p.repeated_techs)
        + 3 * (p.civics.count() + p.repeated_civics);
    for c in p.cities.iter().filter_map(|&cid| s.cities().get(cid)) {
        total += 5 + u32::from(c.population) + c.buildings.count();
        for d in c
            .districts
            .iter()
            .filter_map(|&did| s.districts().get(did))
            .filter(|d| d.completed)
        {
            let def = r.district(d.kind);
            if def.specialty {
                total += 2
            }
            // Stats counts matching unique districts again under the class
            // that this player builds as their unique replacement.
            if p.unique_districts.contains(d.kind.index())
                && def.replaces.is_some_and(|base| r.district(base).specialty)
            {
                total += 2
            }
        }
    }
    // A wonder is also a completed building in the stock building table.
    total += 16
        * r.wonders
            .iter()
            .filter(|w| {
                s.wonder_city(w.kind)
                    .and_then(|cid| s.cities().get(cid))
                    .is_some_and(|c| c.owner == id)
            })
            .count() as u32;
    total += 5 * s
        .great_people()
        .past
        .iter()
        .filter(|entry| entry.recipient.is_some_and(|(owner, _)| owner == id))
        .count() as u32;
    if let Some(faith) = p.religion
        && let Some(rel) = s.religions().get(faith)
    {
        total += 5 * (2 + u32::from(rel.worship.is_some()) + u32::from(rel.enhancer.is_some()));
        total += 2 * s
            .cities()
            .iter()
            .filter(|(_, c)| c.owner != id && c.majority_religion() == Some(faith))
            .count() as u32;
    }
    total as i32
}

/// TeamHasHighestScore tests every tied row against the querying team's
/// own raw line items. The rows stay tied, so the lowest team ID wins.
pub(crate) fn score_leader(r: &CompiledRules, s: &GameState) -> Option<PlayerId> {
    s.players()
        .iter()
        .filter(|(id, p)| {
            p.alive && p.kind == PlayerKind::Major && s.team_representative(*id) == Some(*id)
        })
        .max_by_key(|(_, leader)| {
            let total: i64 = s
                .players()
                .iter()
                .filter(|(_, p)| p.alive && p.team == leader.team)
                .map(|(id, _)| i64::from(victory_score(r, s, id)))
                .sum();
            (total, std::cmp::Reverse(leader.team))
        })
        .map(|(id, _)| id)
}
