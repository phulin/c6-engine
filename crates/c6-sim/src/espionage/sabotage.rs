//! Eligibility after the spy has reached the chosen district.
use super::{CompiledRules, GameState, Mission, PlayerId, Station, WorldMut, district};
use crate::economy::actions::pillageable_building;
use c6_core::{BuildingKind, CityId, TechKind};

pub(crate) fn best_boost(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    target: PlayerId,
) -> Option<TechKind> {
    let us = state.players().get(actor)?;
    let rival = state.players().get(target)?;
    rules
        .techs
        .iter()
        .filter(|t| {
            !t.repeatable
                && !us.has_tech(t.kind)
                && !us.tech_boosts.contains(t.kind.index())
                && (rival.has_tech(t.kind) || rival.tech_boosts.contains(t.kind.index()))
        })
        .max_by_key(|t| (t.critical, t.collection_index))
        .map(|t| t.kind)
}

fn next_building(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    mission: Mission,
) -> Option<BuildingKind> {
    let id = district(rules, state, city, mission)?;
    pillageable_building(rules, state.cities().get(city)?, state.districts().get(id)?)
}

pub(super) fn can_continue(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    s: Station,
    mission: Mission,
) -> bool {
    match mission {
        Mission::StealTechBoost => best_boost(rules, state, actor, s.owner).is_some(),
        Mission::SabotageProduction => next_building(rules, state, s.city, mission).is_some(),
        Mission::DisruptRocketry => district(rules, state, s.city, mission).is_some(),
        _ => true,
    }
}

pub(super) fn pillage_buildings(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    city: CityId,
    mission: Mission,
) {
    while let Some(kind) = next_building(rules, world.state(), city, mission) {
        crate::progression::government::pillage_building(rules, world, city, kind);
    }
}
