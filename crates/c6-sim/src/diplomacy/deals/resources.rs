//! A working deal quotes both sides at today's amounts. Accepting the
//! resulting proposal validates the negotiated items without repricing them.
use crate::economy::{luxuries, stockpile};
use crate::state::{
    GameState, Player,
    diplomacy::{Attachment, Payment, Terms},
};
use c6_core::{BitMask64, ResourceKind};
use c6_rules::{ResourceClass, ResourceDef};

// Locked city yields consume outgoing supply without occupying incoming room.
fn limit(s: &GameState, from: &Player, to: &Player, resource: &ResourceDef, linked: i32) -> i32 {
    let k = resource.kind;
    match resource.class {
        ResourceClass::Luxury => {
            luxuries::inventory(s, from.id, false)[k.index()].available() - linked
        }
        ResourceClass::Strategic => {
            let supply = stockpile::available(from, k).min(stockpile::capacity(s, from)) - linked;
            supply.min(room(s, to, k))
        }
        _ => 0,
    }
}

fn room(s: &GameState, to: &Player, k: ResourceKind) -> i32 {
    stockpile::capacity(s, to) - stockpile::available(to, k)
}

/// Positive shipment limits before adding city concessions. Map reveal
/// controls extraction, not whether an existing stock can be negotiated.
pub fn tradable_resources(s: &GameState, from: &Player, to: &Player) -> Vec<(ResourceKind, u16)> {
    let rules = s.rules();
    rules
        .resources
        .iter()
        .filter_map(|r| {
            let n = limit(s, from, to, r, 0);
            (n > 0).then_some((r.kind, n.min(i32::from(u16::MAX)) as u16))
        })
        .collect()
}

pub(super) fn check(
    s: &GameState,
    from: &Player,
    to: &Player,
    terms: &Terms,
    payment: &Payment,
    accepting: bool,
) -> Result<(), &'static str> {
    let rules = s.rules();
    let mut seen = BitMask64::EMPTY;
    for &(kind, n) in &payment.resources {
        let resource = rules
            .resources
            .get(kind.index())
            .ok_or("unknown resource")?;
        if n == 0 || seen.contains(kind.index()) {
            return Err("empty or duplicate resource shipment");
        }
        seen.insert(kind.index());
        // Resources::IsValid checks only for *some* free room on a
        // zero-duration item. Enact credits the agreed quantity even if
        // the seller spent the stock or the buyer's room has shrunk.
        if accepting && resource.class == ResourceClass::Strategic {
            if room(s, to, kind) <= 0 {
                return Err("recipient stockpile full");
            }
            continue;
        }
        let linked = terms
            .attachments
            .iter()
            .filter_map(|a| match *a {
                Attachment::Resource {
                    city,
                    kind: k,
                    amount,
                } if k == kind && s.cities().get(city).is_some_and(|c| c.owner == from.id) => {
                    Some(amount)
                }
                _ => None,
            })
            .sum();
        if i32::from(n) > limit(s, from, to, resource, linked) {
            return Err("resource shipment unavailable");
        }
    }
    Ok(())
}
