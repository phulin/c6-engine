//! Appeal, legal four-tile sites, visitor output and nearby amenities.
use c6_core::{CityId, Direction, EntityId, PlayerId, PlotId, UnitId};
use c6_rules::{CompiledRules, DistrictRole, Feature, Terrain};
use c6_state::{GameState, WorldMut, works::Park};

pub fn appeal(rules: &CompiledRules, state: &GameState, plot: PlotId) -> i32 {
    let b = state.board();
    let extra = b
        .city_owner(plot)
        .and_then(|id| state.cities().get(id))
        .map_or(0, |c| i32::from(c.engineers.appeal));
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
            let mut ctx = crate::modifiers::EvalContext::for_city(city.owner, city.id);
            ctx.plot = Some(n);
            total += crate::modifiers::sum_i32(
                rules,
                state,
                c6_rules::TargetKind::City,
                c6_rules::Channel::FeatureAppeal,
                &ctx,
            );
        }
        if b.natural_wonder(n).is_some() || b.wonder(n).is_some() {
            total += b.landmark(n).map_or(2, |site| i32::from(site.appeal));
            continue;
        }
        if matches!(b.terrain(n), Terrain::Mountain | Terrain::Coast) {
            total += 1
        }
        total += match b.feature(n) {
            Feature::Woods | Feature::Oasis => 1,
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
            total += match rules.district(d.kind).role {
                DistrictRole::TheaterSquare | DistrictRole::HolySite => 1,
                DistrictRole::IndustrialZone
                | DistrictRole::Encampment
                | DistrictRole::Aerodrome => -1,
                _ => 0,
            };
        }
    }
    if let Some(owner) = b.owner(plot) {
        let mut ctx = crate::modifiers::EvalContext::for_player(owner);
        ctx.plot = Some(plot);
        total += crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::Plot,
            c6_rules::Channel::Appeal,
            &ctx,
        );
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

pub fn prepare(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    unit: UnitId,
    north: PlotId,
) -> Option<Park> {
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
    let city = b.city_owner(north)?;
    if !plots.contains(&u.plot)
        || plots.iter().any(|&p| {
            b.city_owner(p) != Some(city)
                || b.owner(p) != Some(actor)
                || state.in_park(p)
                || b.has_structure(p)
                || b.improvement(p).is_some()
                || state.fallout(p) > 0
                || (b.terrain(p).is_water() && b.natural_wonder(p).is_none())
                || appeal(rules, state, p) < 2
        })
    {
        return None;
    }
    Some(Park { city, plots })
}

pub(crate) fn apply(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    unit: UnitId,
    park: Park,
) {
    // An older snapshot may have existing parks but no recorded moment.
    let world_first = world.state().parks().is_empty()
        && !world
            .state()
            .players()
            .iter()
            .any(|(_, p)| p.ages.has_created_park);
    super::ages::record_with_rules(
        rules,
        world,
        actor,
        super::ages::Moment::Park { world_first },
    );
    world.create_park(park);
    if let Some(b) = &rules.boosts {
        super::boost_tech(rules, world, actor, b.park);
    }
    crate::economy::consume_builder_charge(world, unit);
}

pub fn amenities(state: &GameState, city: CityId) -> i32 {
    if state.parks().is_empty() {
        return 0;
    }
    let Some(c) = state.cities().get(city) else {
        return 0;
    };
    let g = state.board().geometry();
    let mut sum = 0;
    for park in state.parks() {
        if park.city == city {
            sum += 2;
            continue;
        }
        let Some(host) = state.cities().get(park.city).filter(|h| h.owner == c.owner) else {
            continue;
        };
        let base = park.plots[3];
        let key = (g.distance(base, c.plot), city);
        let closer = state
            .cities()
            .iter()
            .filter(|(id, other)| {
                *id != host.id
                    && other.owner == c.owner
                    && (g.distance(base, other.plot), *id) < key
            })
            .take(4)
            .count();
        if closer < 4 {
            sum += 1
        }
    }
    sum
}
