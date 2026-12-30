//! What each side can learn from an operation, independently of diplomacy.
//! The police identify a civilization only after a capture or kill.
use super::*;
use crate::state::espionage::{SpyFact, WorkName};

pub(super) fn intercepted(
    world: &mut WorldMut<'_>,
    at: Station,
    owner: PlayerId,
    mission: Option<Mission>,
    captured: bool,
) {
    let kind = if captured {
        SpyFact::EnemyCaptured { owner, mission }
    } else {
        SpyFact::EnemyKilled { owner, mission }
    };
    world.learn_spy_fact(at.owner, at.city, kind);
    crate::diplomacy::statements::detected(world, at.owner, owner);
}

/// Direct theft has a detailed victim notification. AwardLoot on escape
/// instead sends just the generic escape notice and the success signal.
pub(super) fn prepare_success(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    at: Station,
    job: Assignment,
    rank: u8,
) -> Option<SpyFact> {
    let kind = match job.mission {
        Mission::SiphonFunds => SpyFact::FundsLost(job.siphon),
        Mission::GreatWorkHeist => {
            let name =
                heist::target(rules, state, actor, at).and_then(|(work, _)| WorkName::of(work))?;
            SpyFact::WorkStolen(name)
        }
        Mission::NeutralizeGovernor => {
            let governor = state
                .players()
                .get(at.owner)
                .and_then(|p| p.governor_at(at.city))?;
            SpyFact::GovernorNeutralized {
                governor,
                turns: briefing::neutralization(state, rank),
            }
        }
        m @ (Mission::FomentUnrest
        | Mission::BreachDam
        | Mission::RecruitPartisans
        | Mission::DisruptRocketry
        | Mission::SabotageProduction) => SpyFact::EnemyOperation(m),
        // Tech theft sends one per Eureka. Scandal alerts only players losing envoys.
        _ => return None,
    };
    Some(kind)
}

/// Direct success summaries follow the mission signal and promotion.
/// Escaping with portable loot uses AwardLoot instead of these notices.
pub(super) fn send_success(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    spy: Spy,
    at: Station,
    kind: SpyFact,
) {
    let citizen = spy.citizen;
    match kind {
        SpyFact::FundsLost(amount) => {
            world.learn_spy_fact(actor, at.city, SpyFact::FundsSiphoned { citizen, amount })
        }
        SpyFact::GovernorNeutralized { turns, .. } => world.learn_spy_fact(
            actor,
            at.city,
            SpyFact::GovernorDisplaced { citizen, turns },
        ),
        _ => {}
    }
    world.learn_spy_fact(at.owner, at.city, kind);
}
