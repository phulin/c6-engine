//! Information shown to the operative's owner before committing an order.
use super::*;
use c6_core::DistrictId;
use c6_state::{City, intelligence::CitizenId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TravelTime {
    pub travel: u32,
    pub establish: u32,
}

pub fn travel_time(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    spy: u16,
    city: CityId,
) -> Option<TravelTime> {
    validate(rules, state, actor, Order::Dispatch { spy, city }).ok()?;
    let agent = state.players().get(actor)?.espionage.spies[usize::from(spy)]?;
    Some(journey(
        rules,
        state,
        actor,
        agent,
        state.cities().get(city)?,
    ))
}

pub(super) fn journey(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    agent: Spy,
    target: &City,
) -> TravelTime {
    let owner = target.owner;
    let travel = target
        .districts
        .iter()
        .filter_map(|&id| state.districts().get(id))
        .filter(|d| d.completed)
        .filter_map(|d| rules.district(d.kind).spy_travel_turns)
        .min()
        .unwrap_or(100);

    let reduction = effects(rules, agent)
        .find_map(|e| {
            if let Effect::EstablishReduction(n) = e {
                Some(n)
            } else {
                None
            }
        })
        .unwrap_or(0);
    let reduction = reduction.saturating_add(
        modifiers::sum_i32(
            rules,
            state,
            TargetKind::Player,
            Channel::SpyEstablishReduction,
            &modifiers::EvalContext::for_player(actor),
        )
        .clamp(0, 100) as u8,
    );
    let travel = state.game_speed().adjust(i32::from(travel)) as u32;
    let establish = if owner == actor {
        0
    } else {
        state
            .game_speed()
            .adjust(3 * i32::from(100u8.saturating_sub(reduction)) / 100) as u32
    };

    TravelTime { travel, establish }
}

/// Separately rounded percentages. The six values need not sum to 100.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct MissionChances {
    pub success: u8,
    pub success_must_escape: u8,
    pub failure: u8,
    pub must_escape: u8,
    pub captured: u8,
    pub killed: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MissionBriefing {
    pub turns: u32,
    pub chances: Option<MissionChances>,
}

fn chances(needed: i32) -> MissionChances {
    let mut weights = [0u32; 6];
    let mut previous = 0;
    for (i, cumulative) in resolution::CDF.into_iter().enumerate() {
        let index = match resolution::classify(i as i32 + 3, needed) {
            Outcome::Success => 0,
            Outcome::SuccessMustEscape => 1,
            Outcome::Failure => 2,
            Outcome::MustEscape => 3,
            Outcome::Captured => 4,
            Outcome::Killed => 5,
            _ => unreachable!(),
        };
        weights[index] += cumulative - previous;
        previous = cumulative;
    }
    let [
        success,
        success_must_escape,
        failure,
        must_escape,
        captured,
        killed,
    ] = weights.map(|w| ((w * 100 + 108) / 216) as u8);
    MissionChances {
        success,
        success_must_escape,
        failure,
        must_escape,
        captured,
        killed,
    }
}

pub fn mission_briefing(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    spy: u16,
    mission: Mission,
) -> Option<MissionBriefing> {
    validate(rules, state, actor, Order::Operate { spy, mission }).ok()?;
    let agent = state.players().get(actor)?.espionage.spies[usize::from(spy)]?;
    let city = state.cities().get(agent.station?.city)?;
    // BuildOperationConfirmationText uses the current location (the
    // center) and a null counterspy, even for a distant district job.
    let chances = mission.base_roll().map(|_| {
        chances(resolution::threshold(
            rules, state, agent, mission, city, city.plot, actor,
        ))
    });
    Some(MissionBriefing {
        turns: mission_duration(rules, state, actor, agent, mission),
        chances,
    })
}

/// GetPursuingSpyName rechecks coverage at the escape prompt. It never
/// discloses the unit's slot, rank, district, or other assignments.
pub fn pursuing_spy(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    spy: u16,
) -> Option<CitizenId> {
    let agent = (*state
        .players()
        .get(actor)?
        .espionage
        .spies
        .get(usize::from(spy))?)?;
    agent.escape?;
    let at = agent.station?;
    let plot = post_plot(rules, state, at)?;
    resolution::counterspy(rules, state, state.players().get(at.owner)?, at.city, plot)?
        .1
        .citizen
}

pub fn guarding_spy(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    district: DistrictId,
) -> Option<u16> {
    let site = state.districts().get(district)?;
    let city = state.cities().get(site.city)?;
    if city.owner != actor {
        return None;
    }
    let (index, _, _) = resolution::counterspy(
        rules,
        state,
        state.players().get(actor)?,
        city.id,
        site.plot,
    )?;
    Some(index as u16)
}
