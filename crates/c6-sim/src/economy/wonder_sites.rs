//! XP2 world wonder site selection, including the two water crossings.
use super::{CITY_WORK_RADIUS, placement};
use crate::state::{City, GameState, Player, PlayerKind};
use c6_core::{Direction, DistrictKind, EntityId, PlayerId, PlotId};
use c6_rules::{CompiledRules, DistrictRole, Feature, Terrain, WonderDef};

pub(super) fn occupied(
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
    plot: PlotId,
) -> bool {
    state
        .players()
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::Major)
        && state
            .units_at(plot)
            .filter_map(|id| state.units().get(id))
            .any(|u| {
                u.hp > 0
                    && state.is_at_war(owner, u.owner)
                    && rules.unit(u.kind).on_primary_layer()
                    && rules.unit(u.kind).is_combat()
            })
}

/// BuildQueue tests the district type across the host city. This is
/// separate from the touching plot and applies until the first investment.
pub(super) fn district_ready(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    required: DistrictKind,
) -> Result<(), &'static str> {
    let districts = || {
        city.districts
            .iter()
            .filter_map(|&id| state.districts().get(id))
    };
    let buildable = rules
        .leader(player.leader)
        .map_or(required, |l| l.district(required));
    let Some(first) = districts()
        .find(|d| d.kind == required)
        .or_else(|| districts().find(|d| d.kind == buildable))
    else {
        return Ok(());
    };
    if first.completed && first.kind == buildable {
        let matching = || districts().filter(|d| d.kind == first.kind);
        if matching().all(|d| d.pillaged) {
            return Err("required district pillaged");
        }
        if matching().any(|d| state.fallout(d.plot) > 0) {
            return Err("required district contaminated");
        }
        if occupied(rules, state, player.id, first.plot) {
            return Err("required district occupied");
        }
    }
    Ok(())
}

pub(super) fn valid(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    def: &WonderDef,
    plot: PlotId,
) -> Result<(), &'static str> {
    if plot.index() >= state.board().plot_count() || state.fallout(plot) > 0 {
        return Err("invalid wonder plot");
    }
    super::sites::allowed(
        rules,
        state,
        city,
        plot,
        super::sites::Site::Wonder(def.kind),
        |plot| {
            let b = state.board();
            if plot.index() >= b.plot_count()
                || b.city_owner(plot) != Some(city.id)
                || b.owner(plot) != Some(player.id)
                || plot == city.plot
                || b.geometry().distance(city.plot, plot) > CITY_WORK_RADIUS
                || b.is_flooded(plot)
                || b.feature(plot) == c6_rules::Feature::Ice
                || b.natural_wonder(plot).is_some()
                || b.district(plot).is_some()
                || b.wonder(plot).is_some()
                || b.wonder_site(plot)
                    .is_some_and(|s| s.city != city.id || s.kind != def.kind)
                || b.improvement(plot)
                    .is_some_and(|i| !rules.improvement(i).removable)
            {
                return Err("invalid wonder plot");
            }
            let neighbors = || {
                b.geometry()
                    .neighbors_raw(plot)
                    .into_iter()
                    .filter_map(PlotId::into_option)
            };
            let surface = b.terrain(plot) as u8 + 8 * u8::from(b.is_hills(plot));
            // A matching required feature is sufficient for the terrain test.
            let terrain_valid = if def.terrain_mask == 0 {
                b.is_passable_land(plot)
            } else {
                def.terrain_mask & (1 << surface) != 0
            };
            if (def.feature_mask == 0 && !terrain_valid)
                || (def.coastal && !b.is_coastal_land(plot))
                || (def.river && !b.has_any_river(plot))
                || (def.excludes_lakes && b.feature(plot) == Feature::Lake)
                || (def.must_be_lake && b.feature(plot) != Feature::Lake)
                || (def.requires_adjacent_land && !neighbors().any(|n| !b.terrain(n).is_water()))
            {
                return Err("wonder site requirements not met");
            }
            placement::clearing(rules, state, player, def.feature_mask, plot)?;
            if def.adjacent_capital
                && !state.cities().get(player.capital).is_some_and(|capital| {
                    capital.owner == player.id && neighbors().any(|p| p == capital.plot)
                })
            {
                return Err("must be adjacent to the capital");
            }
            if (def.mountain && !neighbors().any(|p| b.terrain(p) == Terrain::Mountain))
                || def
                    .adjacent_resource
                    .is_some_and(|r| !neighbors().any(|p| b.resource(p) == Some(r)))
                || def.adjacent_district.is_some_and(|k| {
                    !neighbors().any(|p| {
                        b.owner(p) == Some(player.id)
                            && b.city_owner(p) == Some(city.id)
                            && b.district(p)
                                .and_then(|id| state.districts().get(id))
                                .is_some_and(|d| {
                                    d.city == city.id
                                        && d.completed
                                        && (d.kind == k
                                            || rules.district(d.kind).replaces == Some(k))
                                })
                    })
                })
            {
                return Err("missing wonder adjacency");
            }
            if def.bridge && !bridge(state, plot) {
                return Err("bridge requires opposite passable shores");
            }
            if def.canal && panama(rules, state, player, plot).is_none() {
                return Err("invalid canal wonder connection");
            }
            Ok(())
        },
    )?;
    let b = state.board();
    if def.adjacent_improvement.is_some_and(|i| {
        !state
            .board()
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .any(|p| {
                b.improvement(p) == Some(i)
                    && !b.is_improvement_pillaged(p)
                    && b.owner(p)
                        .is_some_and(|owner| !occupied(rules, state, owner, p))
            })
    }) {
        return Err("missing wonder adjacency");
    }
    Ok(())
}

fn bridge(state: &GameState, plot: PlotId) -> bool {
    let b = state.board();
    let ring = b.geometry().neighbors_raw(plot);
    placement::water_runs(state, plot, |p| b.terrain(p) == Terrain::Coast)
        && (0..3).any(|i| {
            [ring[i], ring[i + 3]]
                .into_iter()
                .all(|p| p.into_option().is_some_and(|p| b.is_passable_land(p)))
        })
}

/// Select the first legal axis. A free extension is tested as an ordinary
/// Canal with the future center treated as water.
pub(super) fn panama(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    plot: PlotId,
) -> Option<(DistrictKind, [Option<PlotId>; 2])> {
    let b = state.board();
    let canal = rules
        .available_districts()
        .find(|d| d.role == DistrictRole::Canal)?
        .kind;
    let ring = b.geometry().neighbors_raw(plot).map(PlotId::into_option);
    if !b.is_passable_land(plot)
        || b.is_hills(plot)
        || placement::canal(state, canal, plot, None)
        || ring.iter().flatten().any(|&n| {
            b.district(n)
                .and_then(|id| state.districts().get(id))
                .is_some_and(|d| d.kind == canal)
        })
    {
        return None;
    }
    let shallow = |p| b.terrain(p) == Terrain::Coast;
    let open = |p| shallow(p) || state.city_at_plot(p).is_some();
    let end = |p| {
        shallow(p)
            || (b.owner(p) == Some(player.id)
                && (state.city_at_plot(p).is_some()
                    || (b.is_passable_land(p)
                        && !b.is_hills(p)
                        && !b.has_structure(p)
                        && b.natural_wonder(p).is_none()
                        && b.city_owner(p).is_some()
                        && placement::clearing(rules, state, player, 0, p).is_ok()
                        && placement::canal(state, canal, p, Some(plot)))))
    };
    let navigable = |p| shallow(p) || (state.city_at_plot(p).is_some() && b.center_sea_access(p));
    let outlet = |p, axis: usize| {
        (axis + 5..=axis + 7).any(|j| {
            b.geometry()
                .neighbor(p, Direction::ALL[j % 6])
                .is_some_and(navigable)
        })
    };
    for i in 0..3 {
        let (Some(a), Some(z)) = (ring[i], ring[i + 3]) else {
            continue;
        };
        if (open(a) && open(z)) || !end(a) || !end(z) {
            continue;
        }
        if [i + 1, i + 4]
            .into_iter()
            .any(|j| ring[j % 6].is_some_and(open) && ring[(j + 1) % 6].is_some_and(open))
        {
            continue;
        }
        if navigable(a) || navigable(z) || outlet(a, i) || outlet(z, i + 3) {
            return Some((canal, [a, z].map(|p| (!open(p)).then_some(p))));
        }
    }
    None
}
