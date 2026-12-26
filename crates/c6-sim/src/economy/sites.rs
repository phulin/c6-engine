//! Production sites. Evaluate city-wide rules once before testing plots
//! in territory order. An unfinished district can resume even at the cap.
use super::CITY_WORK_RADIUS;
use crate::modifiers::{self, EvalContext};
use c6_core::{DistrictKind, EntityId, PlotId, WonderKind};
use c6_rules::{Channel, CompiledRules, TargetKind, Terrain};
use c6_state::{City, GameState, Player, ProductionItem};

type SiteResult = Result<PlotId, &'static str>;

fn select(
    city: &City,
    requested: Option<PlotId>,
    check: impl Fn(PlotId) -> Result<(), &'static str>,
) -> SiteResult {
    if let Some(plot) = requested {
        check(plot)?;
        return Ok(plot);
    }
    city.territory
        .iter()
        .copied()
        .find(|&plot| check(plot).is_ok())
        .ok_or("no valid site")
}

pub(super) fn unlocked(
    rules: &CompiledRules,
    player: &Player,
    kind: DistrictKind,
) -> Result<(), &'static str> {
    let leader = rules.leader(player.leader);
    let def = rules.district(kind);
    if leader.is_some_and(|l| l.district(kind) != kind) {
        return Err("replaced by civilization unique");
    }
    if def.unique && !player.unique_districts.contains(kind.index()) {
        return Err("unique district unavailable");
    }
    if def.cost == 0 {
        return Err("cannot construct city center");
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

    Ok(())
}

pub(super) fn district(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    kind: DistrictKind,
    requested: Option<PlotId>,
) -> SiteResult {
    let city_id = city.id;
    let def = rules.district(kind);
    if requested.is_some_and(|p| state.in_park(p)) {
        return Err("protected national park");
    }
    unlocked(rules, player, kind)?;
    let existing = city
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .find(|d| d.kind == kind);
    if let Some(d) = existing {
        if !d.completed
            && !d.pillaged
            && d.city == city_id
            && state.board().district(d.plot) == Some(d.id)
            && requested.map_or_else(
                || city.territory.contains(&d.plot) && !state.in_park(d.plot),
                |p| p == d.plot,
            )
        {
            return Ok(d.plot);
        }
        return Err("district already exists in city");
    }
    if def.specialty {
        let extra = modifiers::sum_i32(
            rules,
            state,
            TargetKind::City,
            Channel::DistrictCapacity,
            &EvalContext::for_city(city.owner, city_id),
        );
        let cap = 1 + (city.population.saturating_sub(1) as usize) / 3 + extra.max(0) as usize;
        let existing = city
            .districts
            .iter()
            .filter(|&&did| {
                state
                    .districts()
                    .get(did)
                    .is_some_and(|d| rules.district(d.kind).specialty)
            })
            .count();
        if existing >= cap {
            return Err("city at specialty district capacity");
        }
    }

    select(city, requested, |plot| {
        if requested.is_none() && state.in_park(plot) {
            return Err("protected national park");
        }
        if (requested.is_some() && !city.territory.contains(&plot))
            || state.board().geometry().distance(city.plot, plot) > CITY_WORK_RADIUS
        {
            return Err("plot outside city workable range");
        }
        if plot == city.plot
            || state.board().district(plot).is_some()
            || state.board().wonder(plot).is_some()
        {
            return Err("plot already occupied");
        }
        if state.board().natural_wonder(plot).is_some() {
            return Err("natural wonder tile");
        }
        use c6_rules::DistrictRole;
        let b = state.board();
        let adj = b.geometry().is_adjacent(city.plot, plot);
        match def.role {
            DistrictRole::Encampment if adj => return Err("encampment adjacent to center"),
            DistrictRole::Aqueduct
                if !adj
                    || !(b.has_fresh_water(plot)
                        || b.geometry()
                            .neighbors_raw(plot)
                            .into_iter()
                            .filter_map(PlotId::into_option)
                            .any(|n| b.terrain(n) == Terrain::Mountain)) =>
            {
                return Err("aqueduct needs water and city center");
            }
            DistrictRole::Dam
                if b.feature(plot) != c6_rules::Feature::Floodplains || !b.has_any_river(plot) =>
            {
                return Err("dam requires river floodplains");
            }
            DistrictRole::Canal
                if b.is_hills(plot)
                    || b.geometry()
                        .neighbors_raw(plot)
                        .into_iter()
                        .filter_map(PlotId::into_option)
                        .filter(|&n| b.is_navigable_water(n) || state.city_at_plot(n).is_some())
                        .count()
                        < 2 =>
            {
                return Err("canal needs two water or city neighbors");
            }
            DistrictRole::Government
                if player
                    .cities
                    .iter()
                    .filter_map(|&c| state.cities().get(c))
                    .flat_map(|c| &c.districts)
                    .any(|&id| state.districts().get(id).is_some_and(|d| d.kind == kind)) =>
            {
                return Err("one government plaza per empire");
            }
            _ => {}
        }
        if def.coastal_only {
            if state.board().terrain(plot) != Terrain::Coast {
                return Err("coastal district must be placed on Coast");
            }
        } else if !state.board().is_passable_land(plot) {
            return Err("district requires passable land");
        }
        Ok(())
    })
}

pub(super) fn wonder(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    kind: WonderKind,
    requested: Option<PlotId>,
) -> SiteResult {
    let leader = rules.leader(player.leader);
    let has_building = |b| {
        city.has_operating_building(b)
            || leader.is_some_and(|l| city.has_operating_building(l.building(b)))
    };
    let def = rules.wonder(kind);
    if requested.is_some_and(|p| state.in_park(p)) {
        return Err("protected national park");
    }
    if state.wonder_city(kind).is_some() {
        return Err("wonder already built");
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

    let missing_building = def.requires.iter().any(|&building| !has_building(building));
    if missing_building && requested.is_none() {
        return Err("wonder site requirements not met");
    }
    select(city, requested, |plot| {
        if requested.is_none() && state.in_park(plot) {
            return Err("protected national park");
        }
        let b = state.board();
        if (requested.is_some() && !city.territory.contains(&plot))
            || b.geometry().distance(city.plot, plot) > CITY_WORK_RADIUS
            || b.natural_wonder(plot).is_some()
            || plot == city.plot
            || state.board().district(plot).is_some()
            || state.board().wonder(plot).is_some()
        {
            return Err("invalid wonder plot");
        }
        let surface = b.terrain(plot) as u8 + 8 * u8::from(b.is_hills(plot));
        if (def.terrain_mask == 0 && !b.is_passable_land(plot))
            || (def.terrain_mask != 0 && def.terrain_mask & (1 << surface) == 0)
            || (def.feature_mask != 0 && def.feature_mask & (1 << b.feature(plot) as u8) == 0)
            || (def.coastal && !b.is_coastal_land(plot))
            || (def.river && !b.has_any_river(plot))
            || missing_building
        {
            return Err("wonder site requirements not met");
        }
        let neighbors = || {
            b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
        };
        if (def.mountain && !neighbors().any(|p| b.terrain(p) == Terrain::Mountain))
            || def
                .adjacent_resource
                .is_some_and(|r| !neighbors().any(|p| b.resource(p) == Some(r)))
            || def
                .adjacent_improvement
                .is_some_and(|i| !neighbors().any(|p| b.improvement(p) == Some(i)))
            || def.adjacent_district.is_some_and(|k| {
                !neighbors().any(|p| {
                    b.district(p)
                        .and_then(|id| state.districts().get(id))
                        .is_some_and(|d| d.kind == k && d.completed && !d.pillaged)
                })
            })
        {
            return Err("missing wonder adjacency");
        }
        Ok(())
    })
}

/// First legal site per district, preserving territory and catalog order.
pub fn district_sites<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city: &'a City,
    player: &'a Player,
) -> impl Iterator<Item = ProductionItem> + 'a {
    rules
        .districts
        .iter()
        .filter(|d| d.cost > 0)
        .filter_map(move |d| {
            let kind = d.kind;
            let plot = district(rules, state, city, player, kind, None).ok()?;
            Some(ProductionItem::District { kind, plot })
        })
}

pub fn wonder_sites<'a>(
    rules: &'a CompiledRules,
    state: &'a GameState,
    city: &'a City,
    player: &'a Player,
) -> impl Iterator<Item = ProductionItem> + 'a {
    rules.wonders.iter().filter_map(move |w| {
        let kind = w.kind;
        let plot = wonder(rules, state, city, player, kind, None).ok()?;
        Some(ProductionItem::Wonder { kind, plot })
    })
}
