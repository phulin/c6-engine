//! Operation handlers send private notifications independently of Gossip.
//! The police identify a civilization only after a capture or kill.
use super::*;
use c6_state::espionage::{NoticeKind, WorkName};

pub(super) fn intercepted(
    world: &mut WorldMut<'_>,
    at: Station,
    owner: PlayerId,
    mission: Option<Mission>,
    captured: bool,
) {
    let kind = if captured {
        NoticeKind::EnemyCaptured { owner, mission }
    } else {
        NoticeKind::EnemyKilled { owner, mission }
    };
    world.spy_notice(at.owner, at.city, kind);
    crate::diplomacy::statements::detected(world, at.owner, owner);
}

/// Direct theft has a detailed victim notification. AwardLoot on escape
/// instead sends just the generic escape notice and the success signal.
pub(super) fn success(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    at: Station,
    job: Assignment,
    rank: u8,
) {
    let kind = match job.mission {
        Mission::SiphonFunds => NoticeKind::FundsLost(job.siphon),
        Mission::GreatWorkHeist => {
            let Some(name) = heist::target(rules, world.state(), actor, at)
                .and_then(|(work, _)| WorkName::of(work))
            else {
                return;
            };
            NoticeKind::WorkStolen(name)
        }
        Mission::NeutralizeGovernor => {
            let Some(governor) = world
                .state()
                .players()
                .get(at.owner)
                .and_then(|p| p.governor_at(at.city))
            else {
                return;
            };
            NoticeKind::GovernorNeutralized {
                governor,
                turns: briefing::neutralization(world.state(), rank),
            }
        }
        m @ (Mission::FomentUnrest
        | Mission::BreachDam
        | Mission::RecruitPartisans
        | Mission::DisruptRocketry
        | Mission::SabotageProduction) => NoticeKind::EnemyOperation(m),
        // Tech theft sends one per Eureka. Scandal alerts only players losing envoys.
        _ => return,
    };
    world.spy_notice(at.owner, at.city, kind);
}
