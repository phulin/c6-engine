//! Eligibility after the spy has reached the chosen district.
use super::{GameState, Mission, PlayerId, Station, WorldMut, district};
use crate::economy::actions::pillageable_building;
use c6_core::{BuildingKind, CityId, TechKind};

pub(crate) fn best_boost(state: &GameState, actor: PlayerId, target: PlayerId) -> Option<TechKind> {
    let rules = state.rules();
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

fn next_building(state: &GameState, city: CityId, mission: Mission) -> Option<BuildingKind> {
    let rules = state.rules();
    let id = district(state, city, mission)?;
    pillageable_building(rules, state.cities().get(city)?, state.districts().get(id)?)
}

pub(super) fn can_continue(
    state: &GameState,
    actor: PlayerId,
    s: Station,
    mission: Mission,
) -> bool {
    match mission {
        Mission::StealTechBoost => best_boost(state, actor, s.owner).is_some(),
        Mission::SabotageProduction => next_building(state, s.city, mission).is_some(),
        Mission::DisruptRocketry => district(state, s.city, mission).is_some(),
        _ => true,
    }
}

pub(super) fn pillage_buildings(world: &mut WorldMut<'_>, city: CityId, mission: Mission) {
    while let Some(kind) = next_building(world.state(), city, mission) {
        crate::progression::government::pillage_building(world, city, kind);
    }
}
