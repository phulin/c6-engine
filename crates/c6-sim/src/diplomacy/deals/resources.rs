//! A working deal quotes both sides at today's amounts. Accepting the
//! resulting proposal validates the negotiated items without repricing them.
use crate::economy::{luxuries, stockpile};
use c6_core::{BitMask64, ResourceKind};
use c6_rules::{CompiledRules, ResourceClass, ResourceDef};
use crate::state::{
    GameState, Player,
    diplomacy::{Attachment, Payment, Terms},
};

#[derive(Default)]
struct Inventory {
    copies: Option<[luxuries::Supply; 64]>,
    sender_cap: Option<i32>,
    receiver_cap: Option<i32>,
}

impl Inventory {
    // XP2 Resources::GetMaxAmount. Other outgoing items of this kind
    // (locked city yields) consume supply, but do not occupy incoming room.
    fn limit(
        &mut self,
        rules: &CompiledRules,
        s: &GameState,
        from: &Player,
        to: &Player,
        resource: &ResourceDef,
        linked: i32,
    ) -> i32 {
        let k = resource.kind;
        match resource.class {
            ResourceClass::Luxury => {
                let copies = self
                    .copies
                    .get_or_insert_with(|| luxuries::inventory(rules, s, from));
                copies[k.index()].available() - linked
            }
            ResourceClass::Strategic => {
                let cap = *self
                    .sender_cap
                    .get_or_insert_with(|| stockpile::capacity(rules, s, from));
                let supply = stockpile::available(from, k).min(cap) - linked;
                supply.min(self.room(rules, s, to, k))
            }
            _ => 0,
        }
    }

    fn room(&mut self, rules: &CompiledRules, s: &GameState, to: &Player, k: ResourceKind) -> i32 {
        let cap = *self
            .receiver_cap
            .get_or_insert_with(|| stockpile::capacity(rules, s, to));
        cap - stockpile::available(to, k)
    }
}

/// Positive shipment limits before adding city concessions. Map reveal
/// controls extraction, not whether an existing stock can be negotiated.
pub fn tradable_resources(
    rules: &CompiledRules,
    s: &GameState,
    from: &Player,
    to: &Player,
) -> Vec<(ResourceKind, u16)> {
    let mut inventory = Inventory::default();
    rules
        .resources
        .iter()
        .filter_map(|r| {
            let n = inventory.limit(rules, s, from, to, r, 0);
            (n > 0).then_some((r.kind, n.min(i32::from(u16::MAX)) as u16))
        })
        .collect()
}

pub(super) fn check(
    rules: &CompiledRules,
    s: &GameState,
    from: &Player,
    to: &Player,
    terms: &Terms,
    payment: &Payment,
    accepting: bool,
) -> Result<(), &'static str> {
    let mut inventory = Inventory::default();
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
            if inventory.room(rules, s, to, kind) <= 0 {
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
        if i32::from(n) > inventory.limit(rules, s, from, to, resource, linked) {
            return Err("resource shipment unavailable");
        }
    }
    Ok(())
}
