//! The unit occupies its mission plot, including while choosing an escape.
use super::{
    CompiledRules, GameState, Mission, PlayerId, PlayerKind, Station, heist, sabotage, scandal,
};
use c6_core::{CityId, DistrictId, PlotId};
use c6_rules::DistrictRole;

pub(crate) fn post_plot(rules: &CompiledRules, state: &GameState, at: Station) -> Option<PlotId> {
    let city = state.cities().get(at.city)?;
    if city.owner != at.owner {
        return None;
    }
    let mission = at.assignment.map(|job| job.mission);
    let site = match mission {
        Some(Mission::Travel) => return None,
        Some(Mission::GuardDistrict(id)) => Some(id),
        Some(m) if target_role(m).is_some() => Some(mission_site(rules, state, at.city, m)?),
        Some(_) => None,
        None => None,
    };
    match site {
        Some(id) => state
            .districts()
            .get(id)
            .filter(|d| d.city == at.city)
            .map(|d| d.plot),
        None => Some(city.plot),
    }
}

pub(super) fn guard_plot(state: &GameState, city: CityId, mission: Mission) -> Option<PlotId> {
    match mission {
        Mission::Counterspy => Some(state.cities().get(city)?.plot),
        Mission::GuardDistrict(id) => state
            .districts()
            .get(id)
            .filter(|d| d.city == city && d.completed)
            .map(|d| d.plot),
        _ => None,
    }
}

pub(crate) fn district(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    mission: Mission,
) -> Option<DistrictId> {
    let first = state
        .districts()
        .get(mission_site(rules, state, city, mission)?)?;
    let eligible = match mission {
        Mission::DisruptRocketry | Mission::BreachDam | Mission::RecruitPartisans => {
            first.completed && !first.pillaged
        }
        Mission::StealTechBoost => true,
        _ => first.completed,
    };
    eligible.then_some(first.id)
}

/// A mission already in progress occupies this district even when damage
/// has since made it ineligible to start another operation.
pub(crate) fn mission_site(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    mission: Mission,
) -> Option<DistrictId> {
    let role = target_role(mission)?;
    state
        .cities()
        .get(city)?
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .find(|d| rules.district(d.kind).role == role)
        .map(|d| d.id)
}

fn target_role(mission: Mission) -> Option<DistrictRole> {
    Some(match mission {
        Mission::RecruitPartisans => DistrictRole::Neighborhood,
        Mission::BreachDam => DistrictRole::Dam,
        Mission::DisruptRocketry => DistrictRole::Spaceport,
        Mission::SabotageProduction => DistrictRole::IndustrialZone,
        Mission::StealTechBoost => DistrictRole::Campus,
        Mission::SiphonFunds => DistrictRole::CommercialHub,
        Mission::GreatWorkHeist => DistrictRole::TheaterSquare,
        _ => return None,
    })
}

pub(super) fn mission_allowed(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    station: Station,
    mission: Mission,
) -> bool {
    let Some(city) = state.cities().get(station.city) else {
        return false;
    };
    if state
        .congress()
        .outcome(c6_state::congress::Target::Operation(mission))
        == Some(false)
    {
        return false;
    }
    if city.owner != station.owner || state.diplomacy().get(actor, city.owner).alliance {
        return false;
    }
    let Some(player) = state.players().get(actor) else {
        return false;
    };
    let mut underway = player.espionage.spies.iter().flatten().filter_map(|agent| {
        let at = agent.station?;
        (at.city == city.id).then_some(at.assignment?.mission)
    });
    if actor == city.owner {
        let Some(plot) = guard_plot(state, city.id, mission) else {
            return false;
        };
        let contaminated = match mission {
            Mission::GuardDistrict(id) => {
                let kind = state.districts().get(id).unwrap().kind;
                city.districts
                    .iter()
                    .filter_map(|&id| state.districts().get(id))
                    .any(|d| d.kind == kind && state.fallout(d.plot) > 0)
            }
            _ => state.fallout(plot) > 0,
        };
        return player.kind != PlayerKind::CityState
            && state.board().wonder_site(plot).is_none()
            && !contaminated
            && !underway.any(|m| guard_plot(state, city.id, m) == Some(plot));
    }
    // XP1 handlers check the same operation at the target plot. Different
    // operations can share a city center. Breach Dam has no such exclusion.
    if mission != Mission::BreachDam && underway.any(|m| m == mission) {
        return false;
    }
    if state
        .players()
        .get(city.owner)
        .is_none_or(|p| p.kind == PlayerKind::CityState)
        && !matches!(mission, Mission::FabricateScandal | Mission::BreachDam)
    {
        return false;
    }
    if !district_ready(rules, state, city.id, mission) {
        return false;
    }
    match mission {
        Mission::Counterspy | Mission::GuardDistrict(_) | Mission::Travel => false,
        Mission::NeutralizeGovernor => {
            state.fallout(city.plot) == 0
                && state
                    .players()
                    .get(city.owner)
                    .is_some_and(|p| p.governor_at(city.id).is_some())
        }
        Mission::GainSources => {
            player.espionage.sources_until(station.owner, station.city) <= state.turn()
                && state.fallout(city.plot) == 0
        }
        Mission::ListeningPost => state.fallout(city.plot) == 0,
        Mission::FomentUnrest => true,
        Mission::RecruitPartisans | Mission::BreachDam => true,
        Mission::SabotageProduction
        | Mission::DisruptRocketry
        | Mission::StealTechBoost
        | Mission::SiphonFunds => sabotage::can_continue(rules, state, actor, station, mission),
        Mission::GreatWorkHeist => heist::target(rules, state, actor, station).is_some(),
        Mission::FabricateScandal => scandal::available(state, actor, city.owner),
    }
}

pub(super) fn district_ready(
    rules: &CompiledRules,
    state: &GameState,
    city: CityId,
    mission: Mission,
) -> bool {
    if target_role(mission).is_none() {
        return true;
    }
    let Some(target) =
        district(rules, state, city, mission).and_then(|id| state.districts().get(id))
    else {
        return false;
    };
    // Contamination applies to every instance of the required district type.
    state.cities().get(city).is_some_and(|c| {
        c.districts
            .iter()
            .filter_map(|&id| state.districts().get(id))
            .filter(|d| d.kind == target.kind)
            .all(|d| {
                state.fallout(d.plot) == 0 && (mission != Mission::RecruitPartisans || !d.pillaged)
            })
    })
}
