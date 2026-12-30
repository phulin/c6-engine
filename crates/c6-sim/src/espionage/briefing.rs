//! Information shown to the operative's owner before committing an order.
use super::*;
use c6_core::DistrictId;
use crate::state::{City, intelligence::CitizenId};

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
    pub detail: Option<MissionDetail>,
}

/// XP2 operation detail strings give estimates at order time. A subsequent
/// yield change, transfer of a work, or new technology can change the reward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MissionDetail {
    Sources {
        bonus: i32,
        turns: u32,
    },
    Gold(i32),
    Technology {
        first: c6_core::TechKind,
        count: i32,
    },
    Work(crate::state::espionage::WorkName),
    Envoys(u8),
    Loyalty(i32),
    GovernorTurns(u8),
}

pub(super) const SOURCE_BONUS: i32 = 2;
pub(super) fn source_duration(state: &GameState) -> u32 {
    state.game_speed().adjust(8 * 3) as u32
}
pub(super) fn neutralization(state: &GameState, rank: u8) -> u8 {
    state.game_speed().adjust(6 + 1 + i32::from(rank)) as u8
}
pub(super) fn loyalty_change(rank: u8) -> i32 {
    -15 - 5 * (1 + i32::from(rank))
}
pub(super) fn envoys(rank: u8) -> u8 {
    2 + 1 + rank
}
pub(super) fn siphon(rules: &CompiledRules, state: &GameState, city: CityId, turns: i32) -> i32 {
    (economy::city_yields(rules, state, city).gold / 100 + 1) * turns
}
pub(super) fn boost_count(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> i32 {
    1 + bonus(rules, state, actor, Channel::ExtraTechBoosts)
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
    let turns = mission_duration(rules, state, actor, agent, mission);
    let detail = match mission {
        Mission::GainSources => Some(MissionDetail::Sources {
            bonus: SOURCE_BONUS,
            turns: source_duration(state),
        }),
        Mission::SiphonFunds => Some(MissionDetail::Gold(siphon(
            rules,
            state,
            city.id,
            turns as i32,
        ))),
        Mission::GreatWorkHeist => heist::target(rules, state, actor, agent.station?)
            .and_then(|(work, _)| crate::state::espionage::WorkName::of(work))
            .map(MissionDetail::Work),
        Mission::StealTechBoost => Some(MissionDetail::Technology {
            first: best_boost(rules, state, actor, city.owner)?,
            count: boost_count(rules, state, actor),
        }),
        Mission::FomentUnrest => Some(MissionDetail::Loyalty(loyalty_change(agent.rank))),
        Mission::NeutralizeGovernor => Some(MissionDetail::GovernorTurns(neutralization(
            state, agent.rank,
        ))),
        Mission::FabricateScandal => Some(MissionDetail::Envoys(envoys(agent.rank))),
        _ => None,
    };
    Some(MissionBriefing {
        turns,
        chances,
        detail,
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

/// Own unit tooltip for a completed district in the espionage overview.
/// Only the first actively assigned spy at the site supplies a tooltip.
pub fn district_assignment(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    district: DistrictId,
) -> Option<(u16, Mission)> {
    let site = state.districts().get(district)?;
    state
        .players()
        .get(actor)?
        .spies_in_slot_order()
        .find_map(|(i, spy)| {
            let at = spy.station?;
            let mission = at.assignment?.mission;
            (at.city == site.city && post_plot(rules, state, at)? == site.plot)
                .then_some((i, mission))
        })
}
