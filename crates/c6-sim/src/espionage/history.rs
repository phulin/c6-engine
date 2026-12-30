//! XP2 AddSpyMission snapshots the operation site before the agent returns
//! to the center. Only offensive handlers count an unspent promotion.
use super::{
    CompiledRules, GameState, Mission, Outcome, PlayerId, Spy, heist, post_plot, sabotage,
};
use crate::state::espionage::{Loot, MissionRecord};

pub(super) fn level(spy: Spy, mission: Mission) -> u8 {
    1 + spy.rank + u8::from(mission.base_roll().is_some() && spy.choices.count() != 0)
}

pub(super) fn record(
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    spy: Spy,
    initial: Outcome,
) -> Option<MissionRecord> {
    let at = spy.station?;
    let job = at.assignment?;
    if matches!(job.mission, Mission::Travel | Mission::GainSources) || initial == Outcome::Aborted
    {
        return None;
    }
    let success = matches!(initial, Outcome::Success | Outcome::SuccessMustEscape);
    let loot = match job.mission {
        Mission::SiphonFunds => Some(Loot::Gold(if success { job.siphon } else { 0 })),
        Mission::StealTechBoost if success => {
            sabotage::best_boost(rules, state, actor, at.owner).map(Loot::Boost)
        }
        Mission::GreatWorkHeist if success => heist::target(rules, state, actor, at)
            .and_then(|(work, _)| work.identity())
            .map(Loot::Work),
        _ => None,
    };
    Some(MissionRecord {
        ownership_generation: state.cities().get(at.city)?.ownership_generation,
        citizen: spy.citizen,
        mission: match job.mission {
            Mission::GuardDistrict(_) => Mission::Counterspy,
            other => other,
        },
        target: at.owner,
        city: at.city,
        plot: post_plot(rules, state, at)?,
        turn: state.turn(),
        level: level(spy, job.mission),
        initial,
        escape: None,
        loot,
    })
}
