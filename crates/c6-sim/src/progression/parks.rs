//! Appeal, legal four-tile sites, visitor output and nearby amenities.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{GameState, works::Park};
use c6_core::{CityId, Direction, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{Feature, Terrain};

/// Forestry Management rewards the featured tile and supplies appeal
/// to all its neighbors. A lake is a water-body tag, not an XP2 feature.
pub(crate) fn forestry(state: &GameState, plot: PlotId) -> bool {
    let b = state.board();
    (!matches!(b.feature(plot), Feature::None | Feature::Lake) || b.natural_wonder(plot).is_some())
        && b.improvement(plot).is_none()
        && !b.has_camp(plot)
        && !b.has_goody(plot)
        && b.city_owner(plot)
            .and_then(|id| state.cities().get(id))
            .is_some_and(|c| {
                state.players().get(c.owner).is_some_and(|p| {
                    p.has_established_promotion(
                        c.id,
                        c6_rules::GovernorPromotion::ForestryManagement,
                    )
                })
            })
}

pub fn appeal(state: &GameState, plot: PlotId) -> i32 {
    if state.board().owner(plot).is_none() {
        calculate_appeal(state, plot)
    } else if state.board().appeal_initialized.contains(plot.index()) {
        state.tile(plot).appeal
    } else {
        0
    }
}
pub(crate) fn calculate_appeal(state: &GameState, plot: PlotId) -> i32 {
    let base = base_appeal(state, plot);
    let b = state.board();
    if state.parks().is_empty() || (b.terrain(plot).is_water() && b.natural_wonder(plot).is_none())
    {
        return base;
    }
    let Some(city) = b.city_owner(plot).and_then(|id| state.cities().get(id)) else {
        return base;
    };
    base + crate::modifiers::Evaluation::for_city(state, city.id)
        .sum_i32(c6_rules::TargetKind::City, c6_rules::Channel::Appeal)
}

// CityHasNationalPark tests positive park tourism. Evaluate before adding
// this city's conditional Appeal so the requirement cannot grant itself.
pub(crate) fn has_tourism(state: &GameState, city: CityId) -> bool {
    state
        .parks()
        .iter()
        .filter(|park| park.city == city)
        .map(|park| tourism(state, park, base_appeal))
        .sum::<i32>()
        > 0
}

pub(crate) fn tourism(state: &GameState, park: &Park, score: fn(&GameState, PlotId) -> i32) -> i32 {
    let value = park.plots.iter().map(|&p| score(state, p)).sum::<i32>();
    if value <= 0 {
        return value;
    }
    let bonus = crate::modifiers::Evaluation::for_player(state, park.founder).sum_i32(
        c6_rules::TargetKind::Player,
        c6_rules::Channel::ParkTourismPercent,
    );
    value * ((100 + bonus) / 100)
}

fn base_appeal(state: &GameState, plot: PlotId) -> i32 {
    let rules = state.rules();
    let b = state.board();
    let mut extra = b
        .city_owner(plot)
        .and_then(|id| state.cities().get(id))
        .map_or(0, |c| i32::from(c.engineers.appeal));
    if let Some(owner) = b.owner(plot) {
        let mut ctx = crate::modifiers::Evaluation::for_player(state, owner);
        ctx.plot = Some(plot);
        extra += ctx.sum_i32(c6_rules::TargetKind::Plot, c6_rules::Channel::Appeal);
    }
    if b.natural_wonder(plot).is_some() {
        return extra + 5;
    }
    if b.terrain(plot).is_water() {
        return 0;
    }
    if b.terrain(plot) == Terrain::Mountain {
        return extra + 4;
    }
    let mut total =
        extra + i32::from(b.has_any_river(plot)) - i32::from(b.is_improvement_pillaged(plot));
    if b.district(plot)
        .and_then(|id| state.districts().get(id))
        .is_some_and(|d| d.completed && d.pillaged)
    {
        total -= 1;
    }
    for n in b
        .geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
    {
        // Feature appeal belongs to the city owning the adjacent feature,
        // even when evaluating an unowned plot across the border.
        if matches!(b.feature(n), Feature::Rainforest | Feature::Marsh)
            && let Some(city) = b.city_owner(n).and_then(|id| state.cities().get(id))
        {
            let mut ctx = crate::modifiers::Evaluation::for_city(state, city.id);
            ctx.plot = Some(n);
            total += ctx.sum_i32(c6_rules::TargetKind::City, c6_rules::Channel::FeatureAppeal);
        }
        total += i32::from(forestry(state, n));
        // DISTRICT_WONDER contributes one independently of terrain
        // and features preserved beneath the completed wonder.
        total += i32::from(state.completed_wonder_at(n).is_some());
        if let Some(site) = b.landmark(n) {
            total += i32::from(site.appeal);
        }
        total -= i32::from(b.has_camp(n));
        if matches!(b.terrain(n), Terrain::Mountain | Terrain::Coast) {
            total += 1
        }
        total += match b.feature(n) {
            Feature::Woods | Feature::Oasis => 1,
            f if f.fire_affected() => -1,
            Feature::Rainforest | Feature::Marsh | Feature::Floodplains => -1,
            _ => 0,
        };
        if let Some(k) = b.improvement(n) {
            total += i32::from(rules.improvement(k).appeal);
        }
        total -= i32::from(b.is_improvement_pillaged(n));
        if let Some(d) = b
            .district(n)
            .and_then(|id| state.districts().get(id))
            .filter(|d| d.completed)
        {
            total += i32::from(rules.district(d.kind).appeal) - i32::from(d.pillaged);
        }
    }
    total
}

pub fn site(state: &GameState, north: PlotId) -> Option<[PlotId; 4]> {
    let g = state.board().geometry();
    if north.index() >= g.plot_count() {
        return None;
    }
    let west = g.neighbor(north, Direction::SouthWest)?;
    let east = g.neighbor(north, Direction::SouthEast)?;
    let south = g.neighbor(west, Direction::SouthEast)?;
    (west != east).then_some([north, west, east, south])
}

fn site_score(state: &GameState, actor: PlayerId, city: CityId, tiles: [PlotId; 4]) -> Option<i32> {
    let b = state.board();
    if tiles.iter().all(|&q| b.is_impassable(q)) {
        return None;
    }
    let mut sum = 0;
    for q in tiles {
        if b.city_owner(q) != Some(city)
            || b.owner(q) != Some(actor)
            || state.in_park(q)
            || b.has_structure(q)
            || b.improvement(q).is_some()
            || b.has_camp(q)
            || b.has_goody(q)
        {
            return None;
        }
        let value = appeal(state, q);
        if value < 2 && b.terrain(q) != Terrain::Mountain && b.natural_wonder(q).is_none() {
            return None;
        }
        sum += value;
    }
    Some(sum)
}

// The first ranked site always survives overlap elimination. A defender
// can be released for park duty before it reaches the site.
pub fn has_site(state: &GameState, actor: PlayerId) -> bool {
    state.players().get(actor).is_some_and(|p| {
        p.cities_in_slot_order().any(|id| {
            state.cities().get(id).is_some_and(|c| {
                c.territory.iter().any(|&tip| {
                    site(state, tip)
                        .and_then(|tiles| site_score(state, actor, id, tiles))
                        .is_some()
                })
            })
        })
    })
}

pub fn prepare(state: &GameState, actor: PlayerId, unit: UnitId, north: PlotId) -> Option<Park> {
    let rules = state.rules();
    let u = state.units().get(unit)?;
    if u.owner != actor
        || !rules.unit(u.kind).flags.can_create_park
        || u.charges == 0
        || u.movement.is_zero()
    {
        return None;
    }
    let plots = site(state, north)?;
    let b = state.board();
    if !plots.contains(&u.plot) {
        return None;
    }
    let city = b.city_owner(north)?;
    if state.cities().get(city)?.owner != actor {
        return None;
    }
    // GetPossibleParks scans southern tips in map order. Above 28 sites,
    // even disjoint candidates in another city can reorder equal scores.
    let mut candidates = vec![(site_score(state, actor, city, plots)?, plots)];
    for id in state.players().get(actor)?.cities_in_slot_order() {
        for &tip in &state.cities().get(id)?.territory {
            if tip != north
                && let Some(candidate) = site(state, tip)
                && let Some(value) = site_score(state, actor, id, candidate)
            {
                candidates.push((value, candidate));
            }
        }
    }
    candidates.sort_unstable_by_key(|(_, tiles)| tiles[3]);
    super::ranking::descending(&mut candidates, |row| row.0);
    // Once ranked, only sites in the requested city can block this park.
    let mut taken = Vec::new();
    for (_, candidate) in candidates {
        if candidate[0] == north {
            break;
        }
        if b.city_owner(candidate[0]) != Some(city) || candidate.iter().any(|q| taken.contains(q)) {
            continue;
        }
        if candidate.iter().any(|q| plots.contains(q)) {
            return None;
        }
        taken.extend(candidate);
    }
    Some(Park {
        founder: actor,
        city,
        plots,
    })
}

pub(crate) fn apply(world: &mut WorldMut<'_>, actor: PlayerId, unit: UnitId, park: Park) {
    let rules = world.rules();
    // An older snapshot may have existing parks but no recorded moment.
    let world_first = world.state().parks().is_empty()
        && !world
            .state()
            .players()
            .iter()
            .any(|(_, p)| p.ages.has_created_park);
    world.create_park(park);
    // NationalParks::Create dispatches the base tile. Our array starts at the north tip.
    if world
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.kind == crate::state::PlayerKind::Major)
    {
        gossip::notify(world, Gossip::Park, actor, None);
    }
    super::ages::record(world, actor, super::ages::Moment::Park { world_first });
    if let Some(b) = &rules.boosts {
        super::boost_tech(world, actor, b.park);
    }
    // DesignatePark consumes only civilians on their final park charge.
    let u = world.state().units().get(unit).unwrap();
    if u.charges == 1 && rules.unit(u.kind).formation == c6_rules::FormationClass::Civilian {
        // DelayedDestroy removes the civilian from its formation first.
        // The survivors retain their balances but refresh movement status
        // against their current personal allowances.
        world.spend_unit_charge(unit);
        crate::movement::change_escort(world, unit, None);
        world.delay_unit_death(unit);
    } else {
        world.spend_unit_charge(unit);
        crate::movement::finish_unit_moves(world, unit);
    }
}

/// Project the next grant. The current grant stays in Growth until the
/// owner's resource activation, even after a tile swap or loss of a park.
pub fn amenities(state: &GameState, city: CityId) -> i32 {
    let Some(c) = state.cities().get(city) else {
        return 0;
    };
    awards(state, c.owner)
        .into_iter()
        .find(|&(id, _)| id == city)
        .map_or(0, |(_, n)| i32::from(n))
}

fn awards(state: &GameState, owner: PlayerId) -> Vec<(CityId, u16)> {
    let Some(player) = state.players().get(owner) else {
        return vec![];
    };
    let mut grants: Vec<_> = player.cities_in_slot_order().map(|id| (id, 0)).collect();
    let mut nearby = Vec::new();
    for park in state.parks() {
        let Some(host) = grants.iter_mut().find(|(id, _)| *id == park.city) else {
            continue;
        };
        host.1 += 2;
        // ParkData starts at the southern tip. Each park starts a fresh
        // distance sort from the player's recycled city slots.
        let base = park.plots[3];
        nearby.clear();
        for (index, &(id, _)) in grants.iter().enumerate() {
            if id != park.city {
                let center = state.cities().get(id).unwrap().plot;
                nearby.push((state.board().geometry().distance(base, center), index));
            }
        }
        super::ranking::descending(&mut nearby, |row| std::cmp::Reverse(row.0));
        for &(_, i) in nearby.iter().take(4) {
            grants[i].1 += 1;
        }
    }
    grants
}

pub(crate) fn settle(world: &mut WorldMut<'_>, owner: PlayerId) {
    if world.state().parks().is_empty()
        && world.state().players().get(owner).is_none_or(|p| {
            p.cities
                .iter()
                .all(|&id| world.state().cities().get(id).unwrap().park_amenities == 0)
        })
    {
        return;
    }
    for (city, amount) in awards(world.state(), owner) {
        if world.state().cities().get(city).unwrap().park_amenities != amount {
            world.set_city_park_amenities(city, amount);
        }
    }
}

#[cfg(test)]
mod bull_moose;
