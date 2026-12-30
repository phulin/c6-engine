//! Publish items in enactment order. A later transfer can change capacity,
//! amenities, legal destinations for a unit, or the map an ally will see.
use super::*;
use crate::diplomacy::{
    alliances, deals,
    intelligence::gossip::{Gossip, notify},
};
use c6_core::ResourceKind;

#[derive(Clone, Copy)]
pub(super) enum Item {
    Gold(u32),
    Favor(u16),
    Resource(ResourceKind, u16),
    Income(u16),
    Access,
    Alliance,
}

#[derive(Default)]
pub(super) struct Ledger {
    payments: Option<usize>,
    access: Option<usize>,
}

impl Ledger {
    pub(super) fn enact(
        &mut self,
        w: &mut WorldMut<'_>,
        d: &Deal,
        from: PlayerId,
        kind: Exchange,
        item: Item,
    ) {
        let r = w.rules();
        let to = d.partner(from).unwrap();
        match item {
            Item::Gold(n) => {
                // The manager checked the whole bundle before enactment. Gold and
                // favor transfers also cap the debit at the live item balance.
                let n = n.min(deals::tradable_gold(w.state().players().get(from).unwrap()));
                let cents = i64::from(n) * 100;
                w.player_mut(from).unwrap().change_gold(-cents);
                w.player_mut(to).unwrap().change_gold(cents);
            }
            Item::Favor(n) => {
                let n = n.min(deals::tradable_favor(
                    w.state().players().get(from).unwrap(),
                ));
                w.player_mut(from)
                    .unwrap()
                    .change_diplomatic_favor(-i32::from(n));
                w.player_mut(to)
                    .unwrap()
                    .change_diplomatic_favor(i32::from(n));
            }
            Item::Resource(kind, n)
                if r.resource(kind).class == c6_rules::ResourceClass::Strategic =>
            {
                ship(w, from, to, kind, i32::from(n));
            }
            Item::Alliance => {
                let shared = crate::visibility::allied_sight(r, w.state(), from, to);
                let power = crate::economy::power::Cardiff::alliance(w.state(), d.terms.alliance);
                w.add_deal(Deal {
                    terms: Terms {
                        alliance: d.terms.alliance,
                        ..Default::default()
                    },
                    ..*d
                });
                // Agreements::Enact calls SetHasAllied on the recipient.
                notify(w, Gossip::Alliance, to, Some(from));
                if let Some(power) = power {
                    power.resolve(w);
                }
                crate::visibility::grant_pair(w, to, from, shared);
                for owner in [to, from] {
                    crate::progression::boost_civic(
                        w,
                        owner,
                        c6_core::CivicKind::DiplomaticService,
                    );
                }
                alliances::check_chemistry(w, to, from);
            }
            Item::Income(_) | Item::Access | Item::Resource(..) => {
                let fixed = w.state().turn() + deals::DURATION;
                let (index, expires) = if matches!(item, Item::Access) && d.expires != fixed {
                    (&mut self.access, d.expires)
                } else {
                    (&mut self.payments, fixed)
                };
                let append = |p: &mut Payment| match item {
                    Item::Income(n) => p.gold_per_turn = n,
                    Item::Access => p.open_borders = true,
                    Item::Resource(k, n) => p.resources.push((k, n)),
                    _ => unreachable!(),
                };
                // The first surviving item is the sole reneging signal.
                // Preserve custom insertion order even after instant items vanish.
                let custom = d.terms.exchange_order.iter().any(|k| {
                    matches!(
                        k,
                        Exchange::GiveGoldPerTurn
                            | Exchange::RequestGoldPerTurn
                            | Exchange::GiveResource
                            | Exchange::RequestResource
                            | Exchange::GiveOpenBorders
                            | Exchange::RequestOpenBorders
                    )
                });
                if let Some(index) = *index {
                    w.append_deal_item(index, from, custom.then_some(kind), append);
                } else {
                    let mut terms = Terms {
                        demand: d.terms.demand,
                        ..Default::default()
                    };
                    if custom {
                        terms.exchange_order.push(kind);
                    }
                    append(if from == d.from {
                        &mut terms.give
                    } else {
                        &mut terms.request
                    });
                    *index = Some(w.state().diplomacy().deals().len());
                    w.add_deal(Deal {
                        terms,
                        expires,
                        ..*d
                    });
                }
                if matches!(item, Item::Income(_)) {
                    crate::economy::treasury::agreement_changed(w, [from, to]);
                }
                if matches!(item, Item::Resource(..)) {
                    for id in [from, to] {
                        crate::economy::allocate_luxuries(w, id);
                    }
                }
            }
        }
    }
}

pub(super) fn ship(
    w: &mut WorldMut<'_>,
    from: PlayerId,
    to: PlayerId,
    kind: ResourceKind,
    amount: i32,
) {
    let mut payer = w.player_mut(from).unwrap();
    let stock = &mut payer.strategic_stock_mut()[kind.index()];
    *stock = (*stock - amount).max(0);
    w.player_mut(to).unwrap().strategic_stock_mut()[kind.index()] += amount;
    for owner in [from, to] {
        crate::economy::allocate_luxuries(w, owner);
    }
}
