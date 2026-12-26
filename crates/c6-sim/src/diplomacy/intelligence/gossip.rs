//! XP2 reports unfiltered incidents immediately. Other reports compete
//! for one notification per observer at the next player turn start.
use c6_core::{EntityId, PlayerId};
pub(crate) use c6_state::intelligence::Gossip;
use c6_state::{
    GameState, PlayerKind, WorldMut,
    intelligence::{Incident, Report},
};

fn report(s: &GameState, id: PlayerId, item: Incident) -> Option<Report> {
    if id == item.subject
        || item.other == Some(id)
        || !s
            .players()
            .get(id)
            .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    {
        return None;
    }
    let contacts = s.intelligence();
    let first = contacts.contact(id, item.subject);
    let second = item
        .other
        .filter(|_| item.kind.bilateral())
        .and_then(|other| contacts.contact(id, other));
    // Either subject can qualify the report, but the attributed source
    // belongs to the primary subject when the observer knows both.
    if first
        .into_iter()
        .chain(second)
        .all(|c| c.level < item.kind.level())
    {
        return None;
    }
    let known = |p| s.diplomacy().has_met(id, p);
    Some(Report {
        turn: item.turn,
        kind: item.kind,
        subject: known(item.subject).then_some(item.subject),
        other: item.other.filter(|&p| known(p)),
        contact: first.or(second)?,
    })
}

pub(crate) fn notify(
    w: &mut WorldMut<'_>,
    kind: Gossip,
    subject: PlayerId,
    other: Option<PlayerId>,
) {
    let item = Incident {
        turn: w.state().turn(),
        kind,
        subject,
        other,
    };
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        let Some(news) = report(w.state(), id, item) else {
            continue;
        };
        if kind.filtered() {
            w.edit_intelligence(|intel| intel.pending.push(item));
            return;
        }
        w.edit_intelligence(|intel| intel.deliver(id, news));
    }
}

pub(crate) fn flush(w: &mut WorldMut<'_>) {
    if w.state().intelligence().pending.is_empty() {
        return;
    }
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        let s = w.state();
        let intel = s.intelligence();
        let best = intel
            .pending
            .iter()
            .filter_map(|&item| report(s, id, item).map(|news| (item, news)))
            .min_by_key(|(item, _)| {
                let prior = intel
                    .reports(id)
                    .iter()
                    .filter(|r| {
                        r.kind == item.kind
                            && (r.subject == Some(item.subject)
                                || (r.kind.bilateral() && r.other == Some(item.subject)))
                    })
                    .count();
                (std::cmp::Reverse(item.kind.level()), prior)
            });
        if let Some((_, news)) = best {
            w.edit_intelligence(|intel| intel.deliver(id, news));
        }
    }
    w.edit_intelligence(|intel| intel.pending.clear());
}
