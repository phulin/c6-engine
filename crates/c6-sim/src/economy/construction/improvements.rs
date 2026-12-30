//! Stock improvement sites, action validation and build charge resolution.
use crate::WorldMut;
use crate::economy::{actions, culture_bomb, placement, reassign_citizens, routes};
use crate::state::GameState;
use c6_core::{EntityId, ImprovementKind, PlayerId, PlotId, UnitId};
use c6_rules::CompiledRules;

/// Check if a builder can build `improvement` on its current plot.
pub fn can_build_improvement(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    builder_id: UnitId,
    kind: ImprovementKind,
) -> Result<PlotId, &'static str> {
    let unit = state.units().get(builder_id).ok_or("unknown unit")?;
    if unit.owner != actor {
        return Err("unit not owned");
    }
    let udef = rules.unit(unit.kind);
    let idef = rules
        .improvements
        .get(kind.index())
        .ok_or("unknown improvement")?;
    let capable = if let Some(required) = idef.exclusive_builder {
        unit.kind == required
    } else if idef.engineer_only {
        udef.flags.engineer
    } else {
        udef.flags.can_improve
    };
    if !capable || idef.adjacent_build || unit.build_charges(rules) == 0 || unit.movement.is_zero()
    {
        return Err("unit cannot build improvement");
    }
    if udef.great_person
        && state
            .great_people()
            .individual(builder_id)
            .and_then(|i| i.definition())
            .is_some_and(|d| unit.charges < d.action_charges)
    {
        return Err("great person already activated");
    }
    if !workable_origin(state, unit.plot) {
        return Err("fallout prevents construction");
    }
    improvement_site(rules, state, actor, unit.plot, kind)
}

// XP2 checks the unit plot even for adjacent construction. Working
// fallout on a stock plot requires a valid owner.
pub(crate) fn workable_origin(state: &GameState, plot: PlotId) -> bool {
    state.fallout(plot) == 0 || state.board().owner(plot).is_some()
}

pub(in crate::economy) fn friendly_territory(
    state: &GameState,
    actor: PlayerId,
    owner: PlayerId,
) -> bool {
    actor == owner
        || (state
            .players()
            .get(owner)
            .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
            && state.suzerain(owner) == Some(actor))
}

// Rapa Nui builds Moai itself (Standard 44, 211327). The city-state
// owns its improvement independently of the bonus granted to a suzerain.
fn has_city_state_improvement(
    state: &GameState,
    actor: PlayerId,
    minor: c6_rules::CityState,
) -> bool {
    state
        .players()
        .get(actor)
        .is_some_and(|p| p.city_state == Some(minor))
        || state.has_city_state_bonus(actor, minor)
}

/// XP2 restores an existing improvement by checking the recipient's trait
/// or special grant only. Fresh placement, technology and unit checks do
/// not apply. A governor grant in any of the player's cities suffices.
pub(crate) fn may_retain_improvement(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    kind: ImprovementKind,
) -> bool {
    let Some(player) = state.players().get(actor) else {
        return false;
    };
    let d = rules.improvement(kind);
    d.civilization.is_none_or(|civ| {
        rules
            .leader(player.leader)
            .is_some_and(|l| l.civilization == civ)
    }) && d
        .city_state
        .is_none_or(|minor| has_city_state_improvement(state, actor, minor))
        && d.governor.is_none_or(|(promotion, _)| {
            player
                .cities
                .iter()
                .any(|&id| player.has_established_promotion(id, promotion))
        })
}

pub fn improvement_site(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    plot: PlotId,
    kind: ImprovementKind,
) -> Result<PlotId, &'static str> {
    projected_improvement_site(rules, state, actor, plot, kind, None, false)
}

/// Placement after a prospective clearing order. The clearing order itself
/// must be validated separately, before any worker is sent to the site.
pub fn projected_improvement_site(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    plot: PlotId,
    kind: ImprovementKind,
    clearing: Option<actions::BuilderAction>,
    prospective: bool,
) -> Result<PlotId, &'static str> {
    if !rules.content.improvement_enabled(kind) {
        return Err("unknown improvement");
    }
    let idef = rules.improvement(kind);
    let player = state.players().get(actor).ok_or("unknown player")?;
    if idef.civilization.is_some_and(|civ| {
        rules
            .leader(player.leader)
            .is_none_or(|l| l.civilization != civ)
    }) {
        return Err("improvement unavailable to this civilization");
    }
    if idef
        .city_state
        .is_some_and(|minor| !has_city_state_improvement(state, actor, minor))
    {
        return Err("city-state improvement is unavailable");
    }
    if let Some((promotion, _)) = idef.governor
        && !state
            .board()
            .city_owner(plot)
            .and_then(|id| state.cities().get(id))
            .is_some_and(|city| {
                state
                    .players()
                    .get(city.owner)
                    .is_some_and(|host| host.has_established_promotion(city.id, promotion))
            })
    {
        return Err("requires an established governor promotion");
    }
    if idef.adjacent_sea_resource {
        // ValidAdjacentResource reads only neighbors. Check the target
        // below with the same projected resource and feature as other sites.
        placement::require_adjacent_sea_resource(rules, state, player, plot)?;
    }
    // Economic::Manager checks the enterprise technology independently,
    // even for CanHaveImprovement's prospective site evaluation.
    let enterprise = rules.industry.as_ref().filter(|i| i.enterprise(kind));
    if (!prospective || enterprise.is_some())
        && let Some(t) = idef.prereq_tech
        && !player.has_tech(t)
    {
        return Err("missing prerequisite technology");
    }
    if !prospective
        && let Some(c) = idef.prereq_civic
        && !player.has_civic(c)
    {
        return Err("missing prerequisite civic");
    }
    use actions::BuilderAction::{HarvestResource, RemoveFeature, RemoveImprovement};
    let check = |plot| {
        let b = state.board();
        let feature = if clearing == Some(RemoveFeature) {
            c6_rules::Feature::None
        } else {
            b.feature(plot)
        };
        let resource = b
            .resource(plot)
            .filter(|_| clearing != Some(HarvestResource));
        if b.natural_wonder(plot).is_some() {
            return Err("natural wonder");
        }
        if feature.fire_affected() {
            return Err("feature recovering from fire");
        }
        if b.is_flooded(plot) || feature == c6_rules::Feature::Ice {
            return Err("flooded or frozen plot");
        }
        if idef.drought_vulnerable && state.climate().disasters.drought_at(plot) {
            return Err("improvement blocked by drought");
        }
        if state.in_park(plot) {
            return Err("protected national park");
        }
        if idef.adjacent_land || idef.requires_adjacent_bonus_or_luxury {
            let neighbors = b
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option);
            if idef.adjacent_land && !neighbors.clone().any(|n| !b.terrain(n).is_water()) {
                return Err("requires adjacent land");
            }
            if idef.requires_adjacent_bonus_or_luxury
                && !neighbors.into_iter().any(|n| {
                    if player.surveyed_without_resources.contains(n.index()) {
                        return false;
                    }
                    let resource = if player.visible.contains(n.index()) {
                        b.resource(n)
                            .filter(|&k| state.sees_resource(player, rules.resource(k)))
                    } else if player.discovered.contains(n.index()) {
                        let k = player.remembered[n.index()].resource;
                        k.is_some().then_some(k)
                    } else {
                        None
                    };
                    resource.is_some_and(|k| {
                        matches!(
                            rules.resource(k).class,
                            c6_rules::ResourceClass::Bonus | c6_rules::ResourceClass::Luxury
                        )
                    })
                })
            {
                return Err("requires adjacent bonus or luxury resource");
            }
        }
        let valid_territory = if idef.only_open_borders {
            b.owner(plot).is_some_and(|host| {
                host != actor
                    && !state.is_at_war(actor, host)
                    && (state.diplomacy().has_open_borders(host, actor)
                        || (state
                            .players()
                            .get(host)
                            .is_some_and(|p| p.kind == crate::state::PlayerKind::CityState)
                            && crate::movement::borders::influence_pass(
                                rules,
                                state,
                                actor,
                                state.suzerain(host),
                            )))
            })
        } else if idef.neutral_site {
            b.owner(plot).is_none_or(|owner| owner == actor)
        } else {
            b.owner(plot)
                .is_some_and(|owner| friendly_territory(state, actor, owner))
        };
        if !valid_territory {
            return Err("improvement cannot be built in this territory");
        }
        if let Some(industry) = enterprise {
            if kind == industry.corporation && clearing == Some(RemoveImprovement) {
                return Err("requires an existing Industry");
            }
            return crate::economy::luxuries::industry_site(
                rules,
                state,
                player,
                plot,
                resource,
                industry,
                kind == industry.corporation,
                clearing == Some(RemoveImprovement),
            );
        }
        // OnePerCity counts all plots belonging to the builder's city, including
        // pillaged improvements and plots outside the working radius.
        if idef.one_per_city
            && let Some(city) = b.city_owner(plot).and_then(|id| state.cities().get(id))
            && city.owner == actor
            && city.territory.iter().any(|&p| {
                b.improvement(p) == Some(kind)
                    && !(p == plot && clearing == Some(RemoveImprovement))
            })
        {
            return Err("improvement already present in city");
        }
        if b.terrain(plot).is_water() != idef.water_only
            || (!idef.adjacent_build && !b.is_passable_land(plot) && !b.is_navigable_water(plot))
        {
            return Err("unsuitable improvement domain");
        }
        if state.city_at_plot(plot).is_some()
            || b.has_structure(plot)
            || (b.improvement(plot).is_some() && clearing != Some(RemoveImprovement))
            || b.has_camp(plot)
            || b.has_goody(plot)
        {
            return Err("plot already has improvement or district");
        }
        if resource
            .and_then(|k| rules.resource(k).reveal_civic)
            .is_some_and(|k| player.has_civic(k))
        {
            return Err("excavate the site first");
        }
        if idef.seaside_resort
            && (!b.is_coastal_land(plot)
                || crate::progression::parks::appeal(rules, state, plot) < 4)
        {
            return Err("requires breathtaking coast");
        }
        if idef.build_on_frontier
            && b.owner(plot) == Some(actor)
            && !b
                .geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|p| b.owner(p) != Some(actor))
        {
            return Err("requires a frontier plot");
        }
        if idef.build_in_line {
            // Stock counts even pillaged segments. Bends are allowed, branches and triangles are not.
            let segments = |p| {
                b.geometry()
                    .neighbors_raw(p)
                    .into_iter()
                    .filter_map(PlotId::into_option)
                    .filter(|&p| b.improvement(p) == Some(kind))
            };
            let mut adjacent = segments(plot);
            if let Some(first) = adjacent.next() {
                if segments(first).count() > 1 {
                    return Err("would branch an existing line");
                }
                if let Some(second) = adjacent.next()
                    && (adjacent.next().is_some()
                        || segments(second).count() > 1
                        || b.geometry().distance(first, second) == 1)
                {
                    return Err("cannot form a branch or triangle");
                }
            }
        }
        if idef.excludes_adjacent_copy
            && b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|p| b.improvement(p) == Some(kind))
        {
            return Err("improvement cannot be adjacent to another of its kind");
        }
        if idef.excludes_adjacent_woods_and_rainforest
            && b.geometry()
                .neighbors_raw(plot)
                .into_iter()
                .filter_map(PlotId::into_option)
                .any(|p| {
                    matches!(
                        b.feature(p),
                        c6_rules::Feature::Woods | c6_rules::Feature::Rainforest
                    )
                })
        {
            return Err("cannot build adjacent to woods or rainforest");
        }
        // The map stores lakes as a feature. In XP2 they are shallow-water terrain.
        let clear = matches!(feature, c6_rules::Feature::None | c6_rules::Feature::Lake);
        let valid_feature = || {
            idef.valid_features
                .iter()
                .any(|&(kind, civic)| kind == feature && civic.is_none_or(|c| player.has_civic(c)))
        };
        if let Some(k) = resource.filter(|&k| state.sees_resource(player, rules.resource(k))) {
            // A matching resource opens a site even on otherwise invalid terrain.
            // Some resource rows still require feature clearance first.
            if rules.resource(k).improvement_on(b.terrain(plot)) != kind {
                return Err("resource obstructs construction");
            }
            if clear
                || !rules.resource(k).requires_feature_removal(b.terrain(plot))
                || valid_feature()
            {
                return Ok(plot);
            }
            return Err("remove feature before improving this resource");
        }
        if idef.requires_resource {
            return Err("missing resource");
        }
        if !clear {
            return valid_feature().then_some(plot).ok_or("unsuitable feature");
        }
        let tbit = 1u8 << b.terrain(plot) as u8;
        if idef.allowed_terrains & tbit == 0 {
            return Err("invalid terrain for improvement");
        }
        if b.is_hills(plot) {
            if idef.clear_site_hills.is_some_and(|hills| hills & tbit == 0)
                || idef.hills_civic.is_some_and(|c| !player.has_civic(c))
            {
                return Err("invalid hillside");
            }
        } else if idef.requires_hills {
            return Err("improvement requires hills");
        }
        Ok(plot)
    };
    // Foreign, enterprise and visibility-dependent sites must use their own
    // observer, resource ledger or diplomatic permissions.
    if enterprise.is_none()
        && !idef.requires_adjacent_bonus_or_luxury
        && !idef.adjacent_sea_resource
        && let Some(city) = state
            .board()
            .city_owner(plot)
            .and_then(|id| state.cities().get(id))
        && city.owner == actor
    {
        let clear = match clearing {
            Some(RemoveFeature) => 1,
            Some(HarvestResource) => 2,
            Some(RemoveImprovement) => 3,
            _ => 0,
        };
        crate::economy::sites::allowed(
            rules,
            state,
            city,
            plot,
            crate::economy::sites::Site::Improvement(kind, clear),
            |p| check(p).map(|_| ()),
        )?;
        Ok(plot)
    } else {
        check(plot)
    }
}

pub fn apply_build_improvement(
    world: &mut WorldMut<'_>,
    builder_id: UnitId,
    plot: PlotId,
    kind: ImprovementKind,
) {
    let rules = world.rules();
    let owner = world.state().units().get(builder_id).map(|u| u.owner);
    world.build_improvement(plot, kind, owner);
    if let Some(mode) = rules.industry.as_ref().filter(|i| i.corporation == kind) {
        crate::economy::luxuries::takeover(world, mode, plot);
    }
    // SetImprovementType dispatches before the unit's culture bomb,
    // fortification or charge consumption.
    crate::economy::site_supply_changed(world, plot);
    if rules.improvement(kind).renewable_power > 0
        && let Some(city) = world.state().board().city_owner(plot)
    {
        crate::economy::power::free_source_changed(world, city);
    }
    crate::progression::constructed_improvement(world, plot);
    if rules.improvement(kind).tunnel
        && let Some(actor) = owner
    {
        routes::tunnel(world, actor, plot);
    }
    if let Some(u) = world.state().units().get(builder_id)
        && let Some(city) = world.state().board().city_owner(u.plot)
    {
        culture_bomb::improvement(world, u.owner, city, plot, u.plot);
    }
    let turns = rules.improvement(kind).grant_fortification;
    if turns != 0 {
        let targets: Vec<_> = world
            .state()
            .units()
            .iter()
            .filter_map(|(id, u)| {
                (u.plot == plot && rules.unit(u.kind).on_primary_layer()).then_some(id)
            })
            .collect();
        for id in targets {
            world.edit_unit(id, |u| u.fortified_turns = turns);
        }
    }
    if let Some(city) = world.state().board().city_owner(plot) {
        reassign_citizens(world, city);
    }
    let unit = world.state().units().get(builder_id).unwrap();
    let def = rules.unit(unit.kind);
    if def.great_person {
        // The independent build charge retires the Great Person even
        // when it has multiple activation charges.
        retire_builder(world, builder_id);
        return;
    }
    let last = if unit.embarked || !def.is_combat() {
        LastCharge::Retire
    } else if rules.improvement(kind).adjacent_build {
        LastCharge::KeepMoves
    } else {
        LastCharge::FinishMoves
    };
    spend_charge(world, builder_id, last);
}

pub(in crate::economy) enum LastCharge {
    Retire,
    FinishMoves,
    KeepMoves,
}

/// DelayedDestroy splits the retiring member before removing placement.
/// Refresh the survivors against their current allowances without charging
/// movement or marking them moved on behalf of the departing worker.
pub(in crate::economy) fn retire_builder(world: &mut WorldMut<'_>, id: UnitId) {
    crate::movement::change_escort(world, id, None);
    world.delay_unit_death(id);
}

pub fn consume_builder_charge(world: &mut WorldMut<'_>, builder_id: UnitId) {
    spend_charge(world, builder_id, LastCharge::Retire);
}

pub(in crate::economy) fn spend_charge(
    world: &mut WorldMut<'_>,
    builder_id: UnitId,
    last: LastCharge,
) {
    let remaining = world.change_build_charges(builder_id, -1);
    if remaining == 0 && matches!(last, LastCharge::Retire) {
        retire_builder(world, builder_id);
    } else if remaining == 0 && matches!(last, LastCharge::KeepMoves) {
        world.edit_unit(builder_id, |u| u.acted_this_turn = true);
    } else {
        crate::movement::finish_unit_moves(world, builder_id);
    }
}
