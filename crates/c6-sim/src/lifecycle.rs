//! Entity lifecycle transitions: city founding, player defeat, and victory evaluation.

pub mod ownership;

use crate::economy;
use c6_core::{CityId, DistrictId, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, StockIds};
use c6_state::{
    CitizenFocus, City, District, GameState, PlayerKind, Victory, VictoryKind, WorldMut,
};

pub const CITY_MIN_RANGE: u32 = 3;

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
    if unit.movement.is_zero() || unit.embarked {
        return Err("settler cannot found here");
    }
    let plot = unit.plot;
    let b = state.board();
    if !b.is_passable_land(plot) || b.owner(plot).is_some() {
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
    world.remove_unit(settler_id);
    // Clear any tribal village or barbarian camp on the founded plot.
    world.take_village(plot);
    world.remove_camp(plot);

    let is_first_city = world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.original_capital.is_none());

    // Claim center + unowned ring-1 plots.
    let mut territory = Vec::with_capacity(7);
    territory.push(plot);
    for n in world.state().board().geometry().neighbors_raw(plot) {
        if let Some(np) = n.into_option()
            && world.state().board().owner(np).is_none()
        {
            territory.push(np);
        }
    }

    let city_id = world.insert_city(City {
        id: CityId::NONE,
        owner: actor,
        original_owner: actor,
        is_original_capital: is_first_city,
        name,
        plot,
        population: 1,
        food_stored: 0,
        culture_stored: 0,
        culture_border_count: 0,
        loyalty: 100,
        power_demand: 0,
        power_supplied: 0,
        hp: 200,
        max_hp: 200,
        outer_hp: 0,
        outer_max_hp: 0,
        ranged_attack_used: false,
        founded_turn: world.state().turn(),
        territory,
        worked_plots: Vec::new(),
        districts: Vec::new(),
        buildings: c6_core::BitMask128::EMPTY,
        pillaged_buildings: c6_core::BitMask128::EMPTY,
        queue: Vec::new(),
        production_overflow: 0,
        citizen_focus: CitizenFocus::Balanced,
        luxury_amenities: 0,
        religion_pressure: Vec::new(),
    });

    // Install City Center district & Ancient Road under city.
    world.set_route(plot, c6_core::RouteTier::Ancient);
    world.insert_district(District {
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

    if is_first_city {
        world.add_city_building(city_id, ids.palace);
    }

    economy::reassign_citizens(rules, world, city_id);
    city_id
}

/// Eliminate any player with 0 cities and 0 settlers (except Barbarians with live camps/units).
pub fn reconcile_defeats(rules: &CompiledRules, world: &mut WorldMut<'_>) -> Vec<PlayerId> {
    let mut defeated = Vec::new();
    let check_ids: Vec<PlayerId> = world
        .state()
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind != PlayerKind::Barbarian)
        .map(|(id, _)| id)
        .collect();

    for pid in check_ids {
        let Some(p) = world.state().players().get(pid) else {
            continue;
        };
        if !p.cities.is_empty() {
            continue;
        }
        let has_settler = p.units.iter().any(|&uid| {
            world
                .state()
                .units()
                .get(uid)
                .is_some_and(|u| rules.unit(u.kind).flags.can_found_city)
        });
        if !has_settler {
            // Remove all remaining units of the defeated player.
            let units = p.units.clone();
            for uid in units {
                world.remove_unit(uid);
            }
            if let Some(pm) = world.player_mut(pid) {
                pm.alive = false;
            }
            defeated.push(pid);
        }
    }
    defeated
}

/// Evaluate victory conditions (Domination, Science, Score at turn limit, Last Major Standing).
pub fn evaluate_victory(state: &GameState) -> Option<Victory> {
    if let Some(v) = state.victory() {
        return Some(v);
    }
    if state.pending_capture().is_some() {
        return None;
    }
    let turn = state.turn();

    // 1. Living major civilizations check.
    let living_majors: Vec<PlayerId> = state
        .players()
        .iter()
        .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        .map(|(id, _)| id)
        .collect();

    if living_majors.len() == 1 {
        return Some(Victory {
            winner: living_majors[0],
            kind: VictoryKind::Domination,
            turn,
        });
    }

    // 2. Domination Victory: one major player owns ALL original major capitals.
    let original_capitals: Vec<CityId> = state
        .players()
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major && p.original_capital.is_some())
        .map(|(_, p)| p.original_capital)
        .collect();
    if original_capitals.len() >= 2 {
        for &major in &living_majors {
            if original_capitals
                .iter()
                .all(|&cid| state.cities().get(cid).is_some_and(|c| c.owner == major))
            {
                return Some(Victory {
                    winner: major,
                    kind: VictoryKind::Domination,
                    turn,
                });
            }
        }
    }

    // 3. Science Victory: completed all 4 space race milestones.
    for &major in &living_majors {
        if state
            .players()
            .get(major)
            .is_some_and(|p| p.space_stage >= 4)
        {
            return Some(Victory {
                winner: major,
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
    for &major in &living_majors {
        if state
            .players()
            .get(major)
            .is_some_and(|p| p.diplomatic_victory_points >= 20)
        {
            return Some(Victory {
                winner: major,
                kind: VictoryKind::Diplomacy,
                turn,
            });
        }
    }

    // 5. Score Victory at turn limit.
    if state.turn_limit() > 0 && turn >= state.turn_limit() {
        let winner = living_majors
            .into_iter()
            .max_by_key(|&pid| {
                let p = state.players().get(pid).unwrap();
                let pop: u32 = p
                    .cities
                    .iter()
                    .filter_map(|&cid| state.cities().get(cid))
                    .map(|c| c.population as u32)
                    .sum();
                let score = (p.cities.len() as u32) * 5
                    + pop * 2
                    + p.techs.count() * 2
                    + p.civics.count() * 2;
                (score, std::cmp::Reverse(pid))
            });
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
