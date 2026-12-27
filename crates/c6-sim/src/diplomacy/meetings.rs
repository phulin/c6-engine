//! First-contact statements for a human and a computer major. Statement
//! order follows Meet's arguments independently of the active turn.
use c6_core::{PlayerId, PlotId};
use c6_rules::CompiledRules;
use c6_state::{
    GameState, PlayerKind, WorldMut,
    diplomacy::{FirstMeeting, FirstMeetingStage as Stage},
};

const HOSPITALITY_DISTANCE: u32 = 6;

fn nearest(s: &GameState, owner: PlayerId, plot: PlotId) -> Option<(u32, PlotId)> {
    let p = s.players().get(owner)?;
    let geometry = s.board().geometry();
    p.cities_in_slot_order()
        .filter_map(|id| s.cities().get(id))
        .map(|c| (geometry.distance(plot, c.plot), c.plot))
        .filter(|&(d, _)| d <= HOSPITALITY_DISTANCE)
        .min_by_key(|&(d, _)| d)
}

pub(crate) fn contact(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    first: PlayerId,
    second: PlayerId,
    plot: PlotId,
) {
    let s = w.state();
    if first == second || s.diplomacy().has_met(first, second) {
        return;
    }
    let major = |id| {
        s.players()
            .get(id)
            .filter(|p| p.alive && p.kind == PlayerKind::Major)
    };
    if let (Some(a), Some(b)) = (major(first), major(second))
        && a.human_difficulty.is_some() != b.human_difficulty.is_some()
    {
        let (human, computer) = if a.human_difficulty.is_some() {
            (first, second)
        } else {
            (second, first)
        };
        // First distance must be strictly smaller. A tie favors the second player.
        let (stage, hospitality) = match (nearest(s, first, plot), nearest(s, second, plot)) {
            (Some((d, at)), other) if other.is_none_or(|(e, _)| d < e) => {
                (Stage::NearInitiator, Some(at))
            }
            (_, Some((_, at))) => (Stage::NearRecipient, Some(at)),
            _ => (Stage::NeutralGround, None),
        };
        w.set_first_meeting(FirstMeeting {
            human,
            computer,
            stage,
            hospitality,
        });
    }
    crate::progression::boosts::met(r, w, first, second);
}

/// The unordered pair has one open statement session. Declarations of
/// war can still interrupt and close it.
pub(super) fn busy(s: &GameState, a: PlayerId, b: PlayerId) -> bool {
    [(a, b), (b, a)].into_iter().any(|(x, y)| {
        s.diplomacy()
            .promise(x, y, c6_state::diplomacy::PromiseKind::Troops)
            .requested
    }) || s
        .diplomacy()
        .first_meetings()
        .iter()
        .any(|m| (m.human, m.computer) == (a, b) || (m.human, m.computer) == (b, a))
}

pub fn pending(s: &GameState, actor: PlayerId) -> Option<(PlayerId, Stage)> {
    let meeting = s.diplomacy().first_meetings().iter().find(|m| {
        m.human == actor
            && super::statements::partners(s, actor, m.computer)
            && s.players()
                .get(actor)
                .is_some_and(|p| p.human_difficulty.is_some())
            && s.players()
                .get(m.computer)
                .is_some_and(|p| p.human_difficulty.is_none())
    })?;
    Some((meeting.computer, meeting.stage))
}

pub(crate) fn prepare(
    s: &GameState,
    actor: PlayerId,
    sender: PlayerId,
    stage: Stage,
    positive: bool,
) -> Option<FirstMeeting> {
    if pending(s, actor) != Some((sender, stage)) || (positive && stage == Stage::HospitalityThanks)
    {
        return None;
    }
    s.diplomacy()
        .first_meetings()
        .iter()
        .find(|m| m.human == actor && m.computer == sender)
        .copied()
}

fn friendly(w: &mut WorldMut<'_>, visitor: PlayerId, host: PlayerId) {
    let mut history = w.state().diplomacy().get(visitor, host).history;
    history.had_friendly_meeting = true;
    w.set_diplomatic_history(visitor, host, history);
}

pub(crate) fn answer(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    mut meeting: FirstMeeting,
    positive: bool,
) {
    let (human, computer) = (meeting.human, meeting.computer);
    let next = if positive {
        match meeting.stage {
            Stage::NearRecipient => Some(Stage::VisitRecipient),
            Stage::NeutralGround => Some(Stage::ExchangeCapitals),
            Stage::NearInitiator | Stage::VisitRecipient => {
                let hosting = meeting.stage == Stage::NearInitiator;
                let (visitor, host) = if hosting {
                    (computer, human)
                } else {
                    (human, computer)
                };
                friendly(w, visitor, host);
                if let Some(at) = meeting.hospitality {
                    crate::visibility::reveal_capital(r, w, visitor, at);
                }
                hosting.then_some(Stage::HospitalityThanks)
            }
            Stage::ExchangeCapitals => {
                friendly(w, human, computer);
                friendly(w, computer, human);
                // Resolve current capitals independently, human capital first.
                for (host, visitor) in [(human, computer), (computer, human)] {
                    if let Some(at) = w
                        .state()
                        .players()
                        .get(host)
                        .and_then(|p| w.state().cities().get(p.capital))
                        .filter(|c| c.owner == host)
                        .map(|c| c.plot)
                    {
                        crate::visibility::reveal_capital(r, w, visitor, at);
                    }
                }
                None
            }
            Stage::HospitalityThanks => unreachable!(),
        }
    } else {
        None
    };
    if let Some(stage) = next {
        meeting.stage = stage;
        w.set_first_meeting(meeting);
    } else {
        w.close_first_meetings(|m| m.human == human && m.computer == computer);
    }
}
