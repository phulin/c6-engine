//! XP2 diplomatic visibility is directional. Derive it from live relationships
//! and operations so recalls and broken trade routes take effect immediately.
use crate::modifiers::{self, EvalContext};
use c6_core::PlayerId;
use c6_rules::{Channel, CompiledRules, Mission, TargetKind};
use c6_state::{GameState, PlayerKind};

pub fn visibility(
    rules: &CompiledRules,
    state: &GameState,
    observer: PlayerId,
    target: PlayerId,
) -> u8 {
    if observer == target
        || !state
            .players()
            .get(target)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        return 0;
    }
    let Some(player) = state.players().get(observer) else {
        return 0;
    };
    let mut ctx = EvalContext::for_player(observer);
    ctx.foreign_player = Some(target);
    let mut level = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        Channel::DiplomaticVisibility,
        &ctx,
    );
    let relation = state.diplomacy().get(observer, target);
    level += i32::from(matches!(
        relation.representation,
        c6_state::diplomacy::Representation::Present(_)
    ));
    level += i32::from(relation.alliance);
    level += i32::from(state.trade_routes().iter().any(|(_, route)| {
        route.owner == observer
            && state
                .cities()
                .get(route.destination)
                .is_some_and(|c| c.owner == target)
    }));
    if let Some(spy) = player.espionage.spies.iter().flatten().find(|spy| {
        spy.station.is_some_and(|station| {
            station.owner == target
                && station
                    .assignment
                    .is_some_and(|a| a.mission == Mission::ListeningPost)
                && state
                    .cities()
                    .get(station.city)
                    .is_some_and(|c| c.owner == target)
        })
    }) {
        level += 1 + i32::from(spy.rank >= 2);
    }
    level.clamp(0, 4) as u8
}

pub(crate) fn combat_bonus(
    rules: &CompiledRules,
    state: &GameState,
    owner: PlayerId,
    rival: PlayerId,
) -> i32 {
    if ![owner, rival].into_iter().all(|p| {
        state
            .players()
            .get(p)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    }) {
        return 0;
    }
    let difference = visibility(rules, state, owner, rival)
        .saturating_sub(visibility(rules, state, rival, owner));
    if difference == 0 {
        return 0;
    }
    i32::from(difference)
        * modifiers::sum_i32(
            rules,
            state,
            TargetKind::Player,
            Channel::StrengthPerVisibilityLevel,
            &EvalContext::for_player(owner),
        )
}
