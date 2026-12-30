//! Session::MakeID identifies an unordered pair. A working deal is the
//! session's current statement, so a counter replaces it in place.
//! RequestSession processes two computer players directly. External
//! drivers can still supply those decisions, without opening a session.
use crate::WorldMut;
use crate::{Command, DiplomacyOrder, Obligation};
use c6_core::PlayerId;
use crate::state::{
    GameState,
    diplomacy::{PromiseKind, Representation, WarCause},
};

fn human(s: &GameState, id: PlayerId) -> bool {
    s.players()
        .get(id)
        .is_some_and(|p| p.human_difficulty.is_some())
}

fn responder(s: &GameState, a: PlayerId, b: PlayerId) -> Option<PlayerId> {
    if !human(s, a) && !human(s, b) {
        return None;
    }
    let d = s.diplomacy();
    for (from, to) in [(a, b), (b, a)] {
        if d.first_meetings()
            .iter()
            .any(|m| (m.computer, m.human) == (from, to))
            || matches!(d.get(from, to).representation, Representation::Proposed(_))
            || d.warnings()
                .iter()
                .any(|&(x, y, _, status)| (x, y) == (from, to) && status.requested)
            || d.deals()
                .iter()
                .any(|deal| !deal.active && (deal.from, deal.to) == (from, to))
        {
            return Some(to);
        }
    }
    None
}

pub(crate) fn busy(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
    responder(s, a, b).is_some()
}

pub(crate) fn obligation(s: &GameState, actor: PlayerId) -> Option<Obligation> {
    if let Some((sender, _)) = super::meetings::pending(s, actor) {
        return Some(Obligation::AnswerFirstMeeting(sender));
    }
    s.players().iter().find_map(|(other, p)| {
        if !p.alive || other == actor || p.kind != crate::state::PlayerKind::Major {
            return None;
        }
        responder(s, actor, other).map(|responder| Obligation::DiplomaticSession { responder })
    })
}

pub(crate) fn reply(s: &GameState, actor: PlayerId, command: &Command) -> bool {
    use DiplomacyOrder::*;
    match command {
        Command::Deal(order) => order.is_reply(),
        Command::Diplomacy(
            AnswerFirstMeeting { .. }
            | AnswerMission { .. }
            | AnswerPromise { .. }
            | AnswerConversionPromise { .. },
        ) => true,
        // Warning::Process uses the negative troop reply for surprise
        // war. Ignoring the warning goes through AnswerPromise(false).
        Command::Diplomacy(DeclareWarWithCause {
            target,
            cause: WarCause::Surprise,
        }) => {
            human(s, actor)
                && super::statements::can_answer_kind(s, actor, *target, PromiseKind::Troops)
        }
        _ => false,
    }
}

/// OnGameTurnEnded closes any sessions bypassed by forced turn requests.
pub(crate) fn close_all(w: &mut WorldMut<'_>) {
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::new(i as u32);
        if human(w.state(), id) {
            w.close_diplomatic_sessions(id);
        }
    }
}
