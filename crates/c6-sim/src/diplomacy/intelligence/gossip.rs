//! XP2 reports unfiltered incidents immediately. Other reports compete
//! for one notification per observer at the next player turn start.
use crate::WorldMut;
use c6_core::{EntityId, PlayerId};
pub(crate) use crate::state::intelligence::Gossip;
use crate::state::{
    GameState, PlayerKind,
    intelligence::{ConcertRecord, Incident, Occurrence, Report},
};

fn report(s: &GameState, id: PlayerId, item: Incident) -> Option<Report> {
    if id == item.subject
        || (item.kind.bilateral() && item.other == Some(id))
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
        other: item
            .other
            .filter(|&p| item.spy.is_none_or(|target| target.detected) && known(p)),
        contact: first.or(second)?,
    })
}

pub(crate) fn notify(
    w: &mut WorldMut<'_>,
    kind: Gossip,
    subject: PlayerId,
    other: Option<PlayerId>,
) {
    publish_incident(w, kind, subject, other, None);
}

pub(crate) fn plot_created(
    w: &mut WorldMut<'_>,
    kind: Gossip,
    subject: PlayerId,
    plot: c6_core::PlotId,
) {
    debug_assert!(matches!(kind, Gossip::Resort | Gossip::Park));
    publish_incident(w, kind, subject, None, Some(plot));
}

fn publish_incident(
    w: &mut WorldMut<'_>,
    kind: Gossip,
    subject: PlayerId,
    other: Option<PlayerId>,
    plot: Option<c6_core::PlotId>,
) {
    let item = Incident {
        spy: None,
        plot,
        concert: None,
        turn: w.state().turn(),
        kind,
        subject,
        other,
    };
    publish(w, item);
}

/// The host alone supplies visibility. Retain the city identity at the
/// operation, even if a later transfer changes the owner before delivery.
pub(crate) fn spy(
    w: &mut WorldMut<'_>,
    kind: Gossip,
    actor: PlayerId,
    at: crate::state::espionage::Station,
    detected: bool,
) {
    let Some(city) = w.state().cities().get(at.city) else {
        return;
    };
    let item = Incident {
        spy: Some(crate::state::intelligence::SpyTarget {
            city: at.city,
            ownership_generation: city.ownership_generation,
            detected,
        }),
        plot: None,
        concert: None,
        turn: w.state().turn(),
        kind,
        subject: at.owner,
        other: Some(actor),
    };
    publish(w, item);
}

/// The venue owner is the sole visibility subject. Save the performance
/// before filtering, while the band still exists even on its final show.
pub(crate) fn concert(w: &mut WorldMut<'_>, show: ConcertRecord) {
    let intel = w.state().intelligence();
    if !intel.has_contacts() {
        return;
    }
    let item = Incident {
        spy: None,
        plot: None,
        turn: show.turn,
        kind: Gossip::Concert(show.city, show.stars),
        subject: show.host,
        other: Some(show.performer),
        concert: Some(intel.concerts.len()),
    };
    w.edit_intelligence(|i| i.concerts.push(show));
    publish(w, item);
}

// Manager::AddGossipItem starts the global archive with the first
// TurnVisibility, even when no observer qualifies for this subject.
// EraChanged has a registered handler but no Gossips row in XP2.
pub(crate) fn era_changed(
    w: &mut WorldMut<'_>,
    subject: PlayerId,
    old: Option<c6_rules::Era>,
    new: c6_rules::Era,
) {
    if w.state().intelligence().has_contacts() {
        let turn = w.state().turn();
        w.edit_intelligence(|intel| {
            intel.append_occurrence(Occurrence::EraChanged {
                turn,
                subject,
                old,
                new,
            })
        });
    }
}

fn publish(w: &mut WorldMut<'_>, item: Incident) {
    if !w.state().intelligence().has_contacts() {
        return;
    }
    w.edit_intelligence(|intel| intel.append_occurrence(Occurrence::Incident(item)));
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        let Some(news) = report(w.state(), id, item) else {
            continue;
        };
        if item.kind.filtered() {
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
                        std::mem::discriminant(&r.kind) == std::mem::discriminant(&item.kind)
                            && (r.subject == Some(item.subject)
                                || (r.kind.bilateral() && r.other == Some(item.subject)))
                    })
                    .count();
                (std::cmp::Reverse(item.kind.level()), prior)
            });
        if let Some((item, news)) = best {
            w.edit_intelligence(|intel| intel.deliver_filtered(id, news, item.concert));
        }
    }
    w.edit_intelligence(|intel| intel.pending.clear());
}

/// Construction and policy checks compare zero-based era IDs. A definition
/// without a prerequisite has the native invalid era, before Ancient.
pub(crate) fn current(
    r: &c6_rules::CompiledRules,
    s: &GameState,
    player: PlayerId,
    tech: Option<c6_core::TechKind>,
    civic: Option<c6_core::CivicKind>,
) -> bool {
    let Some(p) = s.players().get(player) else {
        return false;
    };
    p.kind == PlayerKind::Major
        && (tech.is_some_and(|k| r.tech(k).era >= p.era)
            || civic.is_some_and(|k| r.civic(k).era >= p.era))
}

/// ResearchedTech and CulturevateCivic instead compare the one-based
/// ChronologyIndex to the player's zero-based era minus ErasUntilObsolete
/// (one). Research from the preceding era still qualifies.
pub(crate) fn research(w: &mut WorldMut<'_>, actor: PlayerId, era: c6_rules::Era, kind: Gossip) {
    if w.state()
        .players()
        .get(actor)
        .is_some_and(|p| p.kind == PlayerKind::Major && era as u8 + 1 >= p.era as u8)
    {
        notify(w, kind, actor, None);
    }
}
pub(crate) fn promoted(
    r: &c6_rules::CompiledRules,
    w: &mut WorldMut<'_>,
    unit: c6_core::UnitId,
    promotion: c6_core::PromotionKind,
) {
    let u = w.state().units().get(unit).unwrap();
    let (owner, kind, rank) = (u.owner, u.kind, u.level);
    promotion_earned(r, w, owner, kind, rank, promotion);
}

pub(crate) fn promotion_earned(
    r: &c6_rules::CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    unit: c6_core::UnitKind,
    rank: u8,
    promotion: c6_core::PromotionKind,
) {
    // SetPromotion signals before level increments. XP2 starts at level
    // one, while Unit.level counts prior earned promotions.
    if rank < 2 {
        return;
    }
    let kind = match r.unit(unit).domain {
        c6_rules::Domain::Land => Gossip::LandPromotion(unit, promotion),
        c6_rules::Domain::Sea => Gossip::NavalPromotion(unit, promotion),
        c6_rules::Domain::Air => return,
    };
    notify(w, kind, owner, None);
}
pub(crate) fn majority(w: &mut WorldMut<'_>, city: c6_core::CityId) {
    let s = w.state();
    let c = s.cities().get(city).unwrap();
    let Some(rel) = c.majority_religion() else {
        return;
    };
    let owner = c.owner;
    let cities = &s.players().get(owner).unwrap().cities;
    let following = cities
        .iter()
        .filter(|&&id| s.cities().get(id).and_then(|city| city.majority_religion()) == Some(rel))
        .count();
    if following == cities.len() / 2 + 1 {
        notify(w, Gossip::Majority(rel), owner, None);
    }
}
