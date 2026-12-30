//! XP2 reports unfiltered incidents immediately. Other reports compete
//! for one notification per observer at the next player turn start.
use crate::WorldMut;
pub(crate) use crate::state::intelligence::Gossip;
use crate::state::{
    GameState, PlayerKind,
    intelligence::{Incident, KnownGossip},
};
use c6_core::{EntityId, PlayerId};

fn learned(s: &GameState, id: PlayerId, item: &Incident) -> Option<KnownGossip> {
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
    Some(KnownGossip {
        count: 1,
        band: item.band.clone(),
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
    consider(
        w,
        Incident {
            turn: w.state().turn(),
            kind,
            subject,
            other,
            band: None,
        },
    );
}

pub(crate) fn concert(
    w: &mut WorldMut<'_>,
    host: PlayerId,
    performer: PlayerId,
    city: c6_core::CityId,
    unit: c6_core::UnitId,
    stars: u8,
) {
    if !w.state().intelligence().has_contacts() {
        return;
    }
    let band = w.state().unit_name(unit).map(Into::into);
    consider(
        w,
        Incident {
            turn: w.state().turn(),
            kind: Gossip::Concert(city, stars),
            subject: host,
            other: Some(performer),
            band,
        },
    );
}

fn consider(w: &mut WorldMut<'_>, item: Incident) {
    if !w.state().intelligence().has_contacts() {
        return;
    }
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        let Some(news) = learned(w.state(), id, &item) else {
            continue;
        };
        if item.kind.filtered() {
            w.intelligence_mut().candidates.push(item);
            return;
        }
        w.intelligence_mut().learn(id, news);
    }
}

pub(crate) fn select(w: &mut WorldMut<'_>) {
    if w.state().intelligence().candidates.is_empty() {
        return;
    }
    for i in 0..w.state().players().slot_count() {
        let id = PlayerId::from_index(i);
        let s = w.state();
        let intel = s.intelligence();
        let prior = intel.knowledge(id).map_or(&[][..], |k| k.gossip.as_slice());
        let best = intel
            .candidates
            .iter()
            .filter_map(|item| learned(s, id, item).map(|news| (item.subject, news)))
            .min_by_key(|(subject, news)| {
                let count = prior
                    .iter()
                    .filter(|fact| {
                        std::mem::discriminant(&fact.kind) == std::mem::discriminant(&news.kind)
                            && (fact.subject == Some(*subject)
                                || (fact.kind.bilateral() && fact.other == Some(*subject)))
                    })
                    .map(|fact| fact.count)
                    .sum::<u32>();
                (std::cmp::Reverse(news.kind.level()), count)
            });
        if let Some((_, news)) = best {
            w.intelligence_mut().learn(id, news);
        }
    }
    w.intelligence_mut().candidates.clear();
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
    w: &mut WorldMut<'_>,
    unit: c6_core::UnitId,
    promotion: c6_core::PromotionKind,
) {
    let u = w.state().units().get(unit).unwrap();
    let (owner, kind, rank) = (u.owner, u.kind, u.level);
    promotion_earned(w, owner, kind, rank, promotion);
}

pub(crate) fn promotion_earned(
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
    let kind = match w.rules().unit(unit).domain {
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
