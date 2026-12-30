//! Construction terrain and resource checks shared by site selection and reservation.
use crate::WorldMut;
use crate::state::{City, District, GameState, Player};
use c6_core::{DistrictKind, EntityId, PlayerId, PlotId, ResourceKind};
use c6_rules::{CompiledRules, DistrictDef, DistrictRole, Feature, Terrain};

#[derive(Clone, Copy)]
pub(super) struct Clearing {
    pub(super) feature: bool,
    pub(super) resource: bool,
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
            _ if crate::diplomacy::congress::major_effects(state, player.id)
                .and_then(|c| c.outcome(crate::state::congress::Target::Feature(feature)))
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

pub(super) fn feature_mask(rules: &CompiledRules, player: &Player, def: &DistrictDef) -> u16 {
    if def.specialty
        && !def.coastal_only
        && let Some(leader) = rules.leader(player.leader)
        && leader.specialty_features != 0
    {
        return leader.specialty_features;
    }
    if def.requires_forest {
        (1 << Feature::Woods as u8) | (1 << Feature::Rainforest as u8)
    } else {
        0
    }
}

pub(super) fn clear_improvement(world: &mut WorldMut<'_>, plot: PlotId) {
    let rules = world.rules();
    // SetDistrictType and SetWonderType repair and then destroy the
    // improvement while its resource is still present. Both changes
    // can redistribute luxuries before the city assigns workers.
    if world.state().board().improvement(plot).is_some() {
        if world.state().board().is_improvement_pillaged(plot) {
            world.set_improvement_pillaged(plot, false);
            if let Some(city) = world.state().board().city_owner(plot)
                && world
                    .state()
                    .board()
                    .improvement(plot)
                    .is_some_and(|k| rules.improvement(k).renewable_power > 0)
            {
                super::power::free_source_changed(world, city);
            }
            super::site_supply_changed(world, plot);
        }
        world.remove_improvement(plot);
        super::site_supply_changed(world, plot);
    }
}

/// Only remove what was needed to make a new site legal. Automatic clearing
/// does not grant builder harvest yields or touch unrevealed resources.
pub(super) fn clear_site(
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    required_features: u16,
    plot: PlotId,
) {
    let rules = world.rules();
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
    // The candidate picks its first river. HasDistrictOnFloodplain
    // searches that river's entire run, including secondary assignments.
    // An existing site can resume despite another start by its owner.
    let resuming = b
        .district(plot)
        .and_then(|id| state.districts().get(id))
        .is_some_and(|d| d.kind == kind);
    !state.districts().iter().any(|(_, d)| {
        d.kind == kind
            && ((d.completed && !d.pillaged) || (!resuming && b.owner(d.plot) == Some(owner)))
            && b.floodplain_rivers(d.plot)
                .iter()
                .any(|other| other.river == site.river)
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
    if !rules.content.district_enabled(def.kind) {
        return Err("unknown district");
    }
    if state.fallout(plot) > 0 {
        return Err("contaminated site");
    }
    super::sites::allowed(
        rules,
        state,
        city,
        plot,
        super::sites::Site::District(def.kind, FORECAST),
        |plot| {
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
            if def.hills.is_some_and(|h| h != b.is_hills(plot)) {
                return Err("wrong elevation for district");
            }
            if def.coastal_only {
                if b.terrain(plot) != Terrain::Coast
                    || !neighbors().any(|n| !b.terrain(n).is_water())
                {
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
            clearable::<FORECAST>(rules, state, player, feature_mask(rules, player, def), plot)?;
            let no_adjacent_city =
                matches!(def.role, DistrictRole::Encampment | DistrictRole::Preserve)
                    || def.specialty
                        && rules
                            .leader(player.leader)
                            .is_some_and(|l| l.specialty_away_from_centers);
            if no_adjacent_city && neighbors().any(|n| state.city_at_plot(n).is_some()) {
                return Err("district cannot be adjacent to city center");
            }
            match def.role {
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
                _ => Ok(()),
            }
        },
    )?;
    // The same river can already be claimed outside the city's three rings.
    if def.role == DistrictRole::Dam && !dam(state, def.kind, plot, player.id) {
        return Err("invalid or occupied dam site");
    }
    Ok(())
}

/// Requires a revealed maritime resource on a neighboring tile. A
/// shipwreck is an artifact and cannot satisfy this adjacency.
pub(super) fn require_adjacent_sea_resource(
    r: &c6_rules::CompiledRules,
    s: &crate::state::GameState,
    player: &crate::state::Player,
    p: c6_core::PlotId,
) -> Result<(), &'static str> {
    let board = s.board();
    if board
        .geometry()
        .neighbors_raw(p)
        .into_iter()
        .filter_map(|p| p.into_option())
        .any(|n| {
            if player.surveyed_without_resources.contains(n.index()) {
                return false;
            }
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
                        && crate::visibility::resource_reported(s, player, n, r.resource(k))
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
pub fn can_train_naval(r: &CompiledRules, s: &GameState, c: &crate::state::City) -> bool {
    s.board().center_sea_access(c.plot)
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

/// A military unit first looks for the last operating district of its
/// domain. A religious unit then prefers a Holy Site. Both decisions use
/// the formation class on the unit's own map layer.
pub(super) fn unit_origin(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    unit: &c6_rules::UnitDef,
    fallback: PlotId,
) -> PlotId {
    let district = |role| {
        c.districts
            .iter()
            .rev()
            .filter_map(|&id| s.districts().get(id))
            .find(|d| {
                d.completed
                    && !d.pillaged
                    && r.district(d.kind).role == role
                    && s.fallout(d.plot) == 0
                    && !super::wonder_sites::occupied(r, s, c.owner, d.plot)
            })
            .map(|d| d.plot)
    };
    let taken = |plot| {
        s.units()
            .iter()
            .any(|(_, u)| u.plot == plot && r.unit(u.kind).stack_bit() == unit.stack_bit())
    };
    if unit.tracks_religion()
        && let Some(site) = district(DistrictRole::HolySite)
    {
        return if taken(site) { fallback } else { site };
    }
    if unit.melee <= 0 {
        return fallback;
    }
    let sea = unit.domain == c6_rules::Domain::Sea;
    let role = if sea {
        DistrictRole::Harbor
    } else {
        DistrictRole::Encampment
    };
    let Some(site) = district(role) else {
        return fallback;
    };
    if taken(site) && (!sea || s.board().is_coastal_land(c.plot)) && !taken(fallback) {
        fallback
    } else {
        site
    }
}

/// Gold::CanPlaceUnit is a separate preflight for both currencies. It
/// checks the center even for an inland harbor city. Contamination affects
/// CanTrain and CreateUnit, but not this occupancy check.
pub(super) fn can_purchase_unit(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    def: &c6_rules::UnitDef,
) -> bool {
    if def.domain == c6_rules::Domain::Air || def.flags.is_trader {
        return true;
    }
    let free = |plot| {
        !s.units().iter().any(|(_, u)| {
            u.plot == plot
                && r.unit(u.kind).stack_bit() == def.stack_bit()
                && r.unit(u.kind).domain == def.domain
        })
    };
    if free(c.plot) {
        return true;
    }
    let role = if def.tracks_religion() {
        DistrictRole::HolySite
    } else if def.melee <= 0 {
        return false;
    } else if def.domain == c6_rules::Domain::Sea {
        DistrictRole::Harbor
    } else {
        DistrictRole::Encampment
    };
    c.districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .any(|d| {
            d.completed
                && !d.pillaged
                && r.district(d.kind).role == role
                && !super::wonder_sites::occupied(r, s, c.owner, d.plot)
                && free(d.plot)
        })
}
