//! Joint war is bilateral. Third-party war commits only the side that
//! offers to join the other signatory's existing conflict.
use super::{casus, war};
use crate::GameEvent;
use c6_core::PlayerId;
use c6_rules::{CompiledRules, StockIds};
use c6_state::{
    GameState, PlayerKind, WorldMut,
    diplomacy::{Deal, Terms, WarAgreement, WarCause},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Joint,
    ThirdParty,
}

pub fn available(
    r: &CompiledRules,
    ids: StockIds,
    s: &GameState,
    from: PlayerId,
    to: PlayerId,
    kind: Kind,
    agreement: WarAgreement,
) -> bool {
    let WarAgreement { target, cause } = agreement;
    let d = s.diplomacy();
    if from == to
        || target == from
        || target == to
        || matches!(cause, WarCause::Surprise | WarCause::Suzerain(_))
        || [from, to, target].iter().any(|&id| {
            !s.players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        })
        || !d.has_met(from, to)
        || !d.has_met(from, target)
        || !d.has_met(to, target)
        || d.at_war(from, to)
        || d.get(from, to).history.denounced_on.is_some()
        || d.get(to, from).history.denounced_on.is_some()
        || !s
            .players()
            .get(from)
            .unwrap()
            .has_civic(ids.c_foreign_trade)
        || war::eligible(s, from, target).is_err()
    {
        return false;
    }
    if d.deals().iter().any(|deal| {
        deal.active
            && deal.between(from, to)
            && match kind {
                Kind::Joint => deal.terms.joint_war.is_some(),
                Kind::ThirdParty if deal.from == from => deal.terms.give.third_party_war.is_some(),
                Kind::ThirdParty => deal.terms.request.third_party_war.is_some(),
            }
    }) {
        return false;
    }
    match kind {
        Kind::Joint => {
            war::eligible(s, to, target).is_ok()
                && (casus::justified(r, ids, s, from, target, cause)
                    || casus::justified(r, ids, s, to, target, cause))
        }
        Kind::ThirdParty => {
            d.at_war(to, target)
                && (d.war_cause(to, target) == Some(cause)
                    || cause == WarCause::Formal
                    || casus::justified(r, ids, s, from, target, cause))
        }
    }
}

fn items(d: &Deal) -> [(PlayerId, PlayerId, Kind, Option<WarAgreement>); 3] {
    [
        (d.from, d.to, Kind::Joint, d.terms.joint_war),
        (d.from, d.to, Kind::ThirdParty, d.terms.give.third_party_war),
        (
            d.to,
            d.from,
            Kind::ThirdParty,
            d.terms.request.third_party_war,
        ),
    ]
}

pub(super) fn validate(
    r: &CompiledRules,
    ids: StockIds,
    s: &GameState,
    d: &Deal,
) -> Result<(), &'static str> {
    for (from, to, kind, item) in items(d) {
        if let Some(agreement) = item
            && !available(r, ids, s, from, to, kind, agreement)
        {
            return Err("war agreement unavailable");
        }
    }
    Ok(())
}

pub(super) fn apply(
    r: &CompiledRules,
    ids: StockIds,
    w: &mut WorldMut<'_>,
    d: &mut Deal,
    events: &mut Vec<GameEvent>,
) {
    // Keep war terms independent. Peace with a target ends only that
    // commitment, without canceling payments or renewing border access.
    let commitments = items(d);
    d.terms.joint_war = None;
    d.terms.give.third_party_war = None;
    d.terms.request.third_party_war = None;
    for (from, to, kind, item) in commitments {
        let Some(agreement) = item else { continue };
        let WarAgreement { target, cause } = agreement;
        let mut terms = Terms::default();
        match kind {
            Kind::Joint => terms.joint_war = item,
            Kind::ThirdParty => terms.give.third_party_war = item,
        }
        w.add_deal(Deal {
            from,
            to,
            active: true,
            terms,
            expires: d.expires,
        });
        war::declare_agreed(r, ids, w, from, target, cause, events);
        if kind == Kind::Joint {
            war::declare_agreed(r, ids, w, to, target, cause, events);
        }
    }
}

pub(super) fn valid_at_settlement(s: &GameState, d: &Deal) -> bool {
    !d.active
        || d.terms
            .joint_war
            .or(d.terms.give.third_party_war)
            .is_none_or(|item| {
                s.players().get(item.target).is_some_and(|p| p.alive)
                    && s.is_at_war(d.from, item.target)
                    && s.is_at_war(d.to, item.target)
            })
}
