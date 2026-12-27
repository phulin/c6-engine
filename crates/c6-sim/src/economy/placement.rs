//! Construction terrain and resource checks shared by site selection and reservation.
use c6_core::{DistrictKind, EntityId, PlayerId, PlotId, ResourceKind};
use c6_rules::{CompiledRules, DistrictDef, DistrictRole, Feature, Terrain};
use c6_state::{City, District, GameState, Player, WorldMut};

#[derive(Clone, Copy)]
pub(super) struct Clearing {
    feature: bool,
    resource: bool,
}

pub(super) fn clearing(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    required_features: u16,
    plot: PlotId,
) -> Result<Clearing, &'static str> {
    clearable::<false>(rules, state, player, required_features, plot)
}

fn clearable<const FORECAST: bool>(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    required_features: u16,
    plot: PlotId,
) -> Result<Clearing, &'static str> {
    let b = state.board();
    let feature = b.feature(plot);
    let remove = if required_features != 0 {
        if required_features & (1 << feature as u8) == 0 {
            return Err("required feature missing");
        }
        false
    } else {
        match feature {
            Feature::None | Feature::VolcanicSoil | Feature::Floodplains => false,
            Feature::Lake if b.terrain(plot).is_water() => false,
            _ if state
                .congress()
                .outcome(c6_state::congress::Target::Feature(feature))
                == Some(true) =>
            {
                return Err("feature removal prohibited by Congress");
            }
            _ if rules
                .feature_removal
                .iter()
                .any(|(f, h)| *f == feature && (FORECAST || player.has_tech(h.tech))) =>
            {
                true
            }
            _ => return Err("feature cannot be cleared"),
        }
    };
    let resource = b
        .resource(plot)
        .map(|k| rules.resource(k))
        .filter(|res| state.sees_resource(player, res));
    if let Some(res) = resource
        && (!res
            .harvest
            .is_some_and(|h| FORECAST || player.has_tech(h.tech))
            || !super::actions::resource_harvest_allowed(rules, state, player.id))
    {
        return Err("resource cannot be harvested");
    }
    Ok(Clearing {
        feature: remove,
        resource: resource.is_some(),
    })
}

pub(super) fn feature_mask(def: &DistrictDef) -> u16 {
    if def.requires_forest {
        (1 << Feature::Woods as u8) | (1 << Feature::Rainforest as u8)
    } else {
        0
    }
}

/// Only remove what was needed to make a new site legal. Automatic clearing
/// does not grant builder harvest yields or touch unrevealed resources.
pub(super) fn clear_site(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    required_features: u16,
    plot: PlotId,
) {
    let state = world.state();
    let Some(player) = state.players().get(owner) else {
        return;
    };
    let Ok(clear) = clearing(rules, state, player, required_features, plot) else {
        return;
    };
    if clear.feature {
        world.set_feature(plot, Feature::None);
    }
    if clear.resource {
        world.set_resource(plot, ResourceKind::NONE);
    }
}

pub(super) fn water_runs(state: &GameState, plot: PlotId, water: impl Fn(PlotId) -> bool) -> bool {
    let b = state.board();
    // XP2 counts changes along the six ordered directions, without closing
    // the ring. Two separate water runs give three or four transitions.
    let mut transitions = 0;
    let mut previous = false;
    for (i, n) in b.geometry().neighbors_raw(plot).into_iter().enumerate() {
        let Some(n) = n.into_option() else { continue };
        let water = water(n);
        if i > 0 && previous != water {
            transitions += 1;
        }
        previous = water;
    }
    (3..=4).contains(&transitions)
}

pub(super) fn canal(
    state: &GameState,
    kind: DistrictKind,
    plot: PlotId,
    assumed_water: Option<PlotId>,
) -> bool {
    let b = state.board();
    !b.geometry()
        .neighbors_raw(plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .any(|n| {
            b.district(n)
                .and_then(|id| state.districts().get(id))
                .is_some_and(|d| d.kind == kind)
        })
        && water_runs(state, plot, |n| {
            b.terrain(n) == Terrain::Coast
                || state.city_at_plot(n).is_some()
                || assumed_water == Some(n)
        })
}

fn dam(state: &GameState, kind: DistrictKind, plot: PlotId, owner: PlayerId) -> bool {
    let b = state.board();
    let Some(site) = b.floodplain(plot) else {
        return false;
    };
    if b.feature(plot) != Feature::Floodplains || site.edges.count_ones() < 2 {
        return false;
    }
    // Rivals may compete for the same river until one dam is operational.
    !state.districts().iter().any(|(_, d)| {
        d.kind == kind
            && d.plot != plot
            && ((d.completed && !d.pillaged) || b.owner(d.plot) == Some(owner))
            && b.floodplain(d.plot)
                .is_some_and(|other| other.river == site.river)
    })
}

pub(super) fn can_resume(
    rules: &CompiledRules,
    state: &GameState,
    d: &District,
    owner: PlayerId,
) -> bool {
    if state
        .board()
        .wonder_sites()
        .iter()
        .any(|site| site.connections.contains(&Some(d.id)))
    {
        return false;
    }
    let def = rules.district(d.kind);
    if !def.repeatable {
        return true;
    }
    if state.fallout(d.plot) > 0 {
        return false;
    }
    match def.role {
        DistrictRole::Dam => dam(state, d.kind, d.plot, owner),
        DistrictRole::Canal => canal(state, d.kind, d.plot, None),
        _ => true,
    }
}

pub fn valid(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    def: &DistrictDef,
    plot: PlotId,
) -> Result<(), &'static str> {
    district_site::<false>(rules, state, city, player, def, plot)
}

/// CityPlotEvaluation admits removable features and harvestable resources
/// before their technologies. Permanent blockers still disqualify the site.
pub fn forecast(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    def: &DistrictDef,
    plot: PlotId,
) -> Result<(), &'static str> {
    district_site::<true>(rules, state, city, player, def, plot)
}

fn district_site<const FORECAST: bool>(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    player: &Player,
    def: &DistrictDef,
    plot: PlotId,
) -> Result<(), &'static str> {
    let b = state.board();
    let neighbors = || {
        b.geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
    };
    if b.owner(plot) != Some(player.id) || b.city_owner(plot) != Some(city.id) {
        return Err("district must belong to its building city");
    }
    if b.natural_wonder(plot).is_some() {
        return Err("natural wonder");
    }
    if b.is_flooded(plot) || b.feature(plot) == Feature::Ice {
        return Err("flooded or frozen site");
    }
    if state.fallout(plot) > 0 {
        return Err("contaminated site");
    }
    if def.hills.is_some_and(|h| h != b.is_hills(plot)) {
        return Err("wrong elevation for district");
    }
    if def.coastal_only {
        if b.terrain(plot) != Terrain::Coast || !neighbors().any(|n| !b.terrain(n).is_water()) {
            return Err("district requires shallow water adjacent to land");
        }
    } else if !b.is_passable_land(plot) {
        return Err("district requires passable land");
    }
    if b.improvement(plot)
        .is_some_and(|i| !rules.improvement(i).removable)
    {
        return Err("permanent improvement");
    }
    clearable::<FORECAST>(rules, state, player, feature_mask(def), plot)?;
    match def.role {
        DistrictRole::Encampment | DistrictRole::Preserve
            if neighbors().any(|n| state.city_at_plot(n).is_some()) =>
        {
            Err("district cannot be adjacent to city center")
        }
        DistrictRole::Aqueduct
            if !b.geometry().is_adjacent(city.plot, plot)
                || !neighbors().any(|n| {
                    n != city.plot
                        && (matches!(b.feature(n), Feature::Lake | Feature::Oasis)
                            || b.terrain(n) == Terrain::Mountain
                            || b.crosses_river(plot, n))
                }) =>
        {
            Err("aqueduct needs water away from the city center")
        }
        DistrictRole::Canal if !canal(state, def.kind, plot, None) => {
            Err("invalid canal connection")
        }
        DistrictRole::Dam if !dam(state, def.kind, plot, player.id) => {
            Err("invalid or occupied dam site")
        }
        _ => Ok(()),
    }
}

/// Requires a revealed maritime resource on a neighboring tile. A
/// shipwreck is an artifact and cannot satisfy this adjacency.
pub(super) fn sea_resource_site(
    r: &c6_rules::CompiledRules,
    s: &c6_state::GameState,
    player: &c6_state::Player,
    p: c6_core::PlotId,
) -> Result<(), &'static str> {
    let board = s.board();
    if board.natural_wonder(p).is_some()
        || !matches!(
            board.feature(p),
            c6_rules::Feature::None | c6_rules::Feature::Lake
        )
        || board
            .resource(p)
            .is_some_and(|k| s.sees_resource(player, r.resource(k)))
    {
        return Err("requires clear shallow water");
    }
    if board
        .geometry()
        .neighbors_raw(p)
        .into_iter()
        .filter_map(|p| p.into_option())
        .any(|n| {
            let (terrain, resource) = if player.visible.contains(n.index()) {
                (board.terrain(n), board.resource(n))
            } else if player.discovered.contains(n.index()) {
                let seen = player.remembered[n.index()];
                (
                    seen.terrain,
                    seen.resource.is_some().then_some(seen.resource),
                )
            } else {
                return false;
            };
            terrain.is_water()
                && resource.is_some_and(|k| {
                    r.resource(k).class != c6_rules::ResourceClass::Artifact
                        && s.sees_resource(player, r.resource(k))
                })
        })
    {
        Ok(())
    } else {
        Err("requires an adjacent sea resource")
    }
}

/// CityPlots checks a water body of size one, so even a lake permits
/// production. A complete naval district also qualifies an inland city.
pub fn can_train_naval(r: &CompiledRules, s: &GameState, c: &c6_state::City) -> bool {
    let b = s.board();
    b.geometry()
        .neighbors_raw(c.plot)
        .into_iter()
        .filter_map(PlotId::into_option)
        .any(|p| b.is_navigable_water(p))
        || c.districts
            .iter()
            .filter_map(|&id| s.districts().get(id))
            .any(|d| {
                d.completed
                    && !d.pillaged
                    && r.district(d.kind).role == DistrictRole::Harbor
                    && s.fallout(d.plot) == 0
                    && !super::wonder_sites::occupied(r, s, c.owner, d.plot)
            })
}

pub(super) fn naval_origin(r: &CompiledRules, s: &GameState, c: &c6_state::City) -> PlotId {
    let occupied = |p| {
        s.units().iter().any(|(_, u)| {
            u.plot == p && r.unit(u.kind).formation == c6_rules::FormationClass::Naval
        })
    };
    let harbor = c
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| {
            d.completed
                && !d.pillaged
                && r.district(d.kind).role == DistrictRole::Harbor
                && s.fallout(d.plot) == 0
                && !super::wonder_sites::occupied(r, s, c.owner, d.plot)
        });
    match harbor {
        Some(d)
            if !(occupied(d.plot) && s.board().is_coastal_land(c.plot) && !occupied(c.plot)) =>
        {
            d.plot
        }
        _ => c.plot,
    }
}

/// City::Manager::CreateUnit prefers the last operating land military
/// district. Only when it is occupied and the center is free does the
/// center win. A conflict at both origins is handled by alternate placement.
pub(super) fn military_origin(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    unit: &c6_rules::UnitDef,
) -> PlotId {
    if unit.melee <= 0 {
        return c.plot;
    }
    let site = c
        .districts
        .iter()
        .rev()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| {
            d.completed
                && !d.pillaged
                && r.district(d.kind).role == DistrictRole::Encampment
                && s.fallout(d.plot) == 0
                && !super::wonder_sites::occupied(r, s, c.owner, d.plot)
        });
    let Some(d) = site else { return c.plot };
    let taken = |p| {
        s.units()
            .iter()
            .any(|(_, other)| other.plot == p && r.unit(other.kind).formation == unit.formation)
    };
    if taken(d.plot) && !taken(c.plot) {
        c.plot
    } else {
        d.plot
    }
}

/// City::Gold::CanPlaceUnit applies equally to gold and faith. Purchases
/// require an available spawn layer even when ordinary completion could
/// relocate the new unit to another plot.
pub(super) fn can_purchase_unit(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    def: &c6_rules::UnitDef,
) -> bool {
    if def.domain == c6_rules::Domain::Air || def.flags.is_trader {
        return true;
    }
    if def.tracks_religion() {
        return religious_origin(r, s, c, def).is_some();
    }
    let plot = if def.domain == c6_rules::Domain::Sea && def.melee > 0 {
        naval_origin(r, s, c)
    } else {
        military_origin(r, s, c, def)
    };
    free_layer(r, s, plot, def) || (plot != c.plot && free_layer(r, s, c.plot, def))
}

fn free_layer(r: &CompiledRules, s: &GameState, plot: PlotId, def: &c6_rules::UnitDef) -> bool {
    !s.units().iter().any(|(_, u)| {
        if u.plot != plot {
            return false;
        }
        let other = r.unit(u.kind);
        other.stack_bit() == def.stack_bit() && other.domain == def.domain
    })
}

/// Religious training uses the operating Holy Site before the center.
/// A purchase needs one of the two origins free on its own unit layer.
pub(super) fn religious_origin(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    def: &c6_rules::UnitDef,
) -> Option<PlotId> {
    let free = |plot| free_layer(r, s, plot, def);
    c.districts
        .iter()
        .rev()
        .filter_map(|&id| s.districts().get(id))
        .find(|d| {
            d.completed
                && !d.pillaged
                && r.district(d.kind).role == DistrictRole::HolySite
                && s.fallout(d.plot) == 0
                && !super::wonder_sites::occupied(r, s, c.owner, d.plot)
                && free(d.plot)
        })
        .map(|d| d.plot)
        .or_else(|| free(c.plot).then_some(c.plot))
}

pub(super) fn choose_spawn_plot(
    rules: &CompiledRules,
    state: &GameState,
    runtime: Option<&crate::SimRuntime>,
    owner: PlayerId,
    kind: c6_core::UnitKind,
    city_plot: PlotId,
) -> PlotId {
    let def = rules.unit(kind);
    let can_stand = |p: PlotId| -> bool {
        let terrain_ok = match def.domain {
            c6_rules::Domain::Land => state.board().is_passable_land(p),
            c6_rules::Domain::Sea => state.board().is_navigable_water(p) || p == city_plot,
            c6_rules::Domain::Air => true,
        };
        terrain_ok
            && !match runtime {
                Some(index) => crate::movement::has_friendly_formation_conflict(
                    rules, state, index, owner, def, p, None,
                ),
                // A chain of rewards can spawn several units before the spatial sync.
                None => state.players().get(owner).is_some_and(|player| {
                    player
                        .units
                        .iter()
                        .filter_map(|&id| state.units().get(id))
                        .any(|u| u.plot == p && rules.unit(u.kind).stack_bit() == def.stack_bit())
                }),
            }
    };
    if can_stand(city_plot) {
        return city_plot;
    }
    for n in state.board().geometry().neighbors_raw(city_plot) {
        if let Some(p) = n.into_option()
            && can_stand(p)
        {
            return p;
        }
    }
    city_plot
}
