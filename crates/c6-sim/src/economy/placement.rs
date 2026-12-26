//! District terrain and resource checks shared by site selection and reservation.
use c6_core::{DistrictKind, EntityId, PlayerId, PlotId, ResourceKind};
use c6_rules::{CompiledRules, DistrictDef, DistrictRole, Feature, Terrain};
use c6_state::{City, District, GameState, Player, WorldMut};

struct Clearing {
    feature: bool,
    resource: bool,
}

fn clearing(
    rules: &CompiledRules,
    state: &GameState,
    player: &Player,
    def: &DistrictDef,
    plot: PlotId,
) -> Result<Clearing, &'static str> {
    let b = state.board();
    let feature = b.feature(plot);
    let remove = if def.requires_forest {
        if !matches!(feature, Feature::Woods | Feature::Rainforest) {
            return Err("district requires woods or rainforest");
        }
        false
    } else {
        match feature {
            Feature::None | Feature::VolcanicSoil | Feature::Floodplains => false,
            Feature::Lake if def.coastal_only => false,
            _ if rules
                .feature_removal
                .iter()
                .any(|(f, h)| *f == feature && player.has_tech(h.tech)) =>
            {
                true
            }
            _ => return Err("feature cannot be cleared"),
        }
    };
    let resource = b
        .resource(plot)
        .map(|k| rules.resource(k))
        .filter(|res| res.reveal_tech.is_none_or(|tech| player.has_tech(tech)));
    if let Some(res) = resource
        && (!res.harvest.is_some_and(|h| player.has_tech(h.tech))
            || !super::actions::resource_harvest_allowed(rules, state, player.id))
    {
        return Err("resource cannot be harvested");
    }
    Ok(Clearing {
        feature: remove,
        resource: resource.is_some(),
    })
}

/// Only remove what was needed to make a new site legal. Automatic clearing
/// does not grant builder harvest yields or touch unrevealed resources.
pub(super) fn clear_site(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    owner: PlayerId,
    kind: DistrictKind,
    plot: PlotId,
) {
    let state = world.state();
    let Some(player) = state.players().get(owner) else {
        return;
    };
    let Ok(clear) = clearing(rules, state, player, rules.district(kind), plot) else {
        return;
    };
    if clear.feature {
        world.set_feature(plot, Feature::None);
    }
    if clear.resource {
        world.set_resource(plot, ResourceKind::NONE);
    }
}

fn canal(state: &GameState, kind: DistrictKind, plot: PlotId) -> bool {
    let b = state.board();
    // XP2 counts changes along the six ordered directions, without closing
    // the ring. Two separate water runs give three or four transitions.
    let mut transitions = 0;
    let mut previous = false;
    for (i, n) in b.geometry().neighbors_raw(plot).into_iter().enumerate() {
        let Some(n) = n.into_option() else { continue };
        if b.district(n)
            .and_then(|id| state.districts().get(id))
            .is_some_and(|d| d.kind == kind)
        {
            return false;
        }
        let water = b.terrain(n) == Terrain::Coast || state.city_at_plot(n).is_some();
        if i > 0 && previous != water {
            transitions += 1;
        }
        previous = water;
    }
    (3..=4).contains(&transitions)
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
    let def = rules.district(d.kind);
    if !def.repeatable {
        return true;
    }
    if state.fallout(d.plot) > 0 {
        return false;
    }
    match def.role {
        DistrictRole::Dam => dam(state, d.kind, d.plot, owner),
        DistrictRole::Canal => canal(state, d.kind, d.plot),
        _ => true,
    }
}

pub(super) fn valid(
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
    clearing(rules, state, player, def, plot)?;
    match def.role {
        DistrictRole::Encampment if neighbors().any(|n| state.city_at_plot(n).is_some()) => {
            Err("encampment adjacent to city center")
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
        DistrictRole::Canal if !canal(state, def.kind, plot) => Err("invalid canal connection"),
        DistrictRole::Dam if !dam(state, def.kind, plot, player.id) => {
            Err("invalid or occupied dam site")
        }
        _ => Ok(()),
    }
}
