//! Domestic extraction, minor transfers and treaty deliveries have different
//! lifetimes. Losing the last deposit does not end a treaty payment.
use super::*;
use crate::economy::luxuries::{Supply, copies_from, extracted};
use crate::state::{PlayerKind, diplomacy::Deal};
use c6_core::{BitMask64, ResourceKind};
use c6_rules::{GovernorPromotion, ResourceClass};

#[derive(Clone)]
pub(crate) struct Inventory {
    pub(crate) rows: [[Supply; 64]; 2],
    // Nonzero amenity balances, in XP2's resource definition order.
    pub(crate) active: BitMask64,
    deposits: [i32; 64],
    grants: [i32; 64],
    recipients: Vec<Recipient>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            rows: [[Supply::default(); 64]; 2],
            active: BitMask64::EMPTY,
            deposits: [0; 64],
            grants: [0; 64],
            recipients: Vec::new(),
        }
    }
}

impl Inventory {
    fn index(&mut self, order: &[ResourceKind], k: ResourceKind) {
        let Some(i) = order.iter().position(|&kind| kind == k) else {
            return;
        };
        if self.rows[1][k.index()] == Supply::default() {
            self.active.remove(i);
        } else {
            self.active.insert(i);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Recipient {
    id: PlayerId,
    patron: bool,
    affluence: bool,
}

impl GameState {
    pub(super) fn init_supplies(&mut self) {
        let n = self.players().slot_count();
        self.derived_mut().supply.resize_with(n, Default::default);
        for i in 0..self.board().plot_count() {
            self.refresh_deposit(PlotId::from_index(i));
        }
        for i in 0..n {
            self.refresh_resource_knowledge(PlayerId::from_index(i));
        }
        for i in 0..n {
            self.refresh_privileges(PlayerId::from_index(i));
        }
    }

    pub(in crate::state) fn supplying_patron(&self, id: PlayerId) -> Option<PlayerId> {
        self.derived()
            .supply
            .get(id.index())?
            .recipients
            .iter()
            .find(|r| r.patron)
            .map(|r| r.id)
    }

    fn stock(&mut self, id: PlayerId) -> &mut Inventory {
        let inventories = &mut self.derived_mut().supply;
        if inventories.len() <= id.index() {
            inventories.resize_with(id.index() + 1, Default::default);
        }
        Arc::make_mut(&mut inventories[id.index()])
    }

    fn deposit(&self, p: PlotId) -> Option<(PlayerId, ResourceKind)> {
        let board = self.board();
        let k = board.resource(p)?;
        let rules = self.rules();
        if !matches!(
            rules.resource(k).class,
            ResourceClass::Luxury | ResourceClass::Bonus
        ) || !(board.wonder(p).is_some() || extracted(self, p, k))
        {
            return None;
        }
        let city = self.cities().get(board.city_owner(p)?)?;
        Some((city.owner, k))
    }

    // A minor can supply both its suzerain and a visiting Amani.
    pub(crate) fn supply_recipients(&self, id: PlayerId) -> BitMask64 {
        let mut ids = BitMask64::bit(id.index());
        if let Some(stock) = self.derived().supply.get(id.index()) {
            for recipient in &stock.recipients {
                ids.insert(recipient.id.index());
            }
        }
        ids
    }

    pub(in crate::state) fn remove_deposit(&mut self, p: PlotId) -> BitMask64 {
        if !self.derived().deposits.contains_key(&p) {
            return BitMask64::EMPTY;
        }
        let (id, k) = Arc::make_mut(&mut self.derived_mut().deposits)
            .remove(&p)
            .unwrap();
        self.stock(id).deposits[k.index()] -= 1;
        self.refresh_domestic(id, k);
        self.supply_recipients(id)
    }

    pub(in crate::state) fn refresh_deposit(&mut self, p: PlotId) -> BitMask64 {
        let current = self.deposit(p);
        if self.derived().deposits.get(&p).copied() == current {
            return BitMask64::EMPTY;
        }
        let mut affected = self.remove_deposit(p);
        if let Some((id, k)) = current {
            Arc::make_mut(&mut self.derived_mut().deposits).insert(p, (id, k));
            self.stock(id).deposits[k.index()] += 1;
            self.refresh_domestic(id, k);
            affected.0 |= self.supply_recipients(id).0;
        }
        affected
    }

    pub(in crate::state) fn refresh_resource_knowledge(&mut self, id: PlayerId) {
        self.stock(id);
        for def in &self.rules().resources {
            let k = def.kind;
            let stock = &self.derived().supply[id.index()];
            if stock.deposits[k.index()] != 0
                || stock.rows[1][k.index()].domestic != 0
                || self
                    .players()
                    .get(id)
                    .is_some_and(|p| p.free_luxuries.iter().any(|&(kind, _)| kind == k))
            {
                self.refresh_domestic(id, k);
            }
        }
    }

    pub(in crate::state) fn refresh_domestic(&mut self, id: PlayerId, k: ResourceKind) {
        let Some(p) = self.players().get(id) else {
            return;
        };
        let rules = self.rules();
        let def = rules.resource(k);
        let free: i32 = p
            .free_luxuries
            .iter()
            .filter(|&&(kind, _)| kind == k)
            .map(|&(_, n)| i32::from(n))
            .sum();
        let seen = self.sees_resource(p, def);
        let stock = self.stock(id);
        let n = if seen { stock.deposits[k.index()] } else { 0 };
        let mut delta = [0; 2];
        for (b, row) in stock.rows.iter_mut().enumerate() {
            let amount = free
                + if b == 1 || def.class == ResourceClass::Luxury {
                    n
                } else {
                    0
                };
            delta[b] = amount - std::mem::replace(&mut row[k.index()].domestic, amount);
        }
        if delta != [0; 2] {
            stock.index(&rules.resource_order, k);
            for recipient in stock.recipients.clone() {
                self.transfer_resource(recipient, k, delta);
            }
        }
    }

    fn transfer_resource(&mut self, to: Recipient, k: ResourceKind, amount: [i32; 2]) {
        let copies = i32::from(to.patron)
            + i32::from(to.affluence && self.rules().resource(k).class == ResourceClass::Luxury);
        let order = &self.rules().resource_order;
        let stock = self.stock(to.id);
        for (b, row) in stock.rows.iter_mut().enumerate() {
            row[k.index()].imported += copies * amount[if to.patron { b } else { 0 }];
        }
        stock.index(order, k);
    }

    pub(in crate::state) fn refresh_privileges(&mut self, id: PlayerId) {
        let Some(p) = self.players().get(id) else {
            return;
        };
        let r = self.rules();
        if p.kind == PlayerKind::Major {
            let mut grants = [0; 64];
            for m in crate::modifiers::Evaluation::for_player(self, id).matching(
                c6_rules::TargetKind::Player,
                c6_rules::Channel::LuxuryImport,
            ) {
                if let c6_rules::ModifierOp::ResourceGrant(k, n) = m.def.op {
                    grants[k.index()] += n;
                }
            }
            let stock = self.stock(id);
            for (i, &grant) in grants.iter().enumerate() {
                let delta = grant - std::mem::replace(&mut stock.grants[i], grant);
                if delta != 0 {
                    for row in &mut stock.rows {
                        row[i].imported += delta;
                    }
                    stock.index(&r.resource_order, r.resources[i].kind);
                }
            }
        } else if p.kind == PlayerKind::CityState {
            let patron = self.suzerain(id);
            let new: Vec<_> = self
                .players()
                .iter()
                .filter_map(|(recipient, major)| {
                    let patron = patron == Some(recipient);
                    let affluence = copies_from(self, major, p, GovernorPromotion::Affluence);
                    (patron || affluence).then_some(Recipient {
                        id: recipient,
                        patron,
                        affluence,
                    })
                })
                .collect();
            let old = std::mem::replace(&mut self.stock(id).recipients, new.clone());
            for (recipients, sign) in [(&old, -1), (&new, 1)] {
                for &to in recipients {
                    if old.contains(&to) && new.contains(&to) {
                        continue;
                    }
                    for def in &r.resources {
                        let k = def.kind;
                        let amount = std::array::from_fn(|b| {
                            sign * self.derived().supply[id.index()].rows[b][k.index()].domestic
                        });
                        if amount != [0; 2] {
                            self.transfer_resource(to, k, amount);
                        }
                    }
                }
            }
            self.refresh_resource_knowledge(id);
        }
    }

    pub(in crate::state) fn delivery(
        &mut self,
        from: PlayerId,
        to: PlayerId,
        k: ResourceKind,
        n: i32,
    ) {
        let order = &self.rules().resource_order;
        if self
            .players()
            .get(from)
            .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            let stock = self.stock(from);
            for row in &mut stock.rows {
                row[k.index()].exported += n;
            }
            stock.index(order, k);
        }
        if self
            .players()
            .get(to)
            .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            let stock = self.stock(to);
            for row in &mut stock.rows {
                row[k.index()].imported += n;
            }
            stock.index(order, k);
        }
    }
    pub(in crate::state) fn deal_deliveries(&mut self, d: &Deal, sign: i32) {
        if !d.active {
            return;
        }
        for (a, b, items) in [
            (d.from, d.to, &d.terms.give.resources),
            (d.to, d.from, &d.terms.request.resources),
        ] {
            for &(k, n) in items {
                self.delivery(a, b, k, sign * i32::from(n));
            }
        }
    }
}
