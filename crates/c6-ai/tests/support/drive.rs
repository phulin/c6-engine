use c6_ai::{MatchRunner, MatchStats};
use c6_core::PlayerId;
use c6_sim::{CommandError, Decision, state::PlayerKind};

pub fn drive(
    runner: &mut MatchRunner,
    through: u32,
    mut inspect: impl FnMut(PlayerId, PlayerKind, &Decision, bool),
) -> Result<MatchStats, CommandError> {
    let mut commands_executed = 0;
    while let Some((actor, kind, decision, forced)) = runner.next_decision(through)? {
        inspect(actor, kind, &decision, forced);
        runner.sim.execute_decision(actor, decision)?;
        commands_executed += 1;
    }
    Ok(MatchStats {
        commands_executed,
        turns_completed: runner.sim.state().turn(),
        victory: runner.sim.state().victory(),
    })
}
