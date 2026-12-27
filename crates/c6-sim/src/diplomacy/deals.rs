//! Bilateral consent and settlement. A proposal never reserves assets.
use crate::GameEvent;
use c6_core::PlayerId;
use c6_rules::{CompiledRules, ResourceClass, StockIds};
use c6_state::diplomacy::{Deal, Payment, Terms};
use c6_state::{GameState, PlayerKind, WorldMut};
use serde::{Deserialize, Serialize};

/// Luxury resources and gold use a fixed 30 turns even when treaties scale.
pub const DURATION: u32 = 30;
pub(super) fn treaty_duration(s: &GameState) -> u32 {
    s.game_speed().half(30) as u32
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Offer {
        to: PlayerId,
        terms: Terms,
    },
    Accept {
        from: PlayerId,
    },
    Decline {
        from: PlayerId,
    },
    Withdraw {
        to: PlayerId,
    },
    Demand {
        to: PlayerId,
        request: Payment,
    },
    /// Give and request in the replacement are from the countering player's perspective.
    Counter {
        proposal: Box<Deal>,
        terms: Terms,
    },
    /// Unlike Accept, reject a superseded proposal from the same partner.
    AcceptOffer {
        proposal: Box<Deal>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Proposed,
    Accepted,
    Declined,
    Withdrawn,
    Expired,
    Countered,
}

pub(crate) struct Plan {
    assets: super::assets::Plan,
    status: Status,
    deal: Deal,
    index: Option<usize>,
}

/// Demand tribute is available in neutral, friendly, unfriendly and denounced
/// relations. AiAllowed affects autonomous decisions only, not player commands.
fn eligible(s: &GameState, actor: PlayerId, target: PlayerId) -> bool {
    let rel = s.diplomacy().get(actor, target);
    super::statements::partners(s, actor, target) && !rel.friendship && !rel.alliance
}

pub fn can_demand(s: &GameState, actor: PlayerId, target: PlayerId) -> bool {
    eligible(s, actor, target)
        && !s
            .diplomacy()
            .deals()
            .iter()
            .any(|d| !d.active && d.between(actor, target))
}

fn check_payment(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    from: PlayerId,
    to: PlayerId,
    terms: &Terms,
    payment: &Payment,
    actor: PlayerId,
    accepting: bool,
) -> Result<(), &'static str> {
    let payer = state.players().get(from).ok_or("unknown player")?;
    let payee = state.players().get(to).ok_or("unknown player")?;
    let check_balance = accepting || actor == from;
    if payment.open_borders {
        if !payer.has_civic(ids.c_early_empire) {
            return Err("border treaty requires Early Empire");
        }
        if state.diplomacy().deals().iter().any(|d| {
            d.active
                && d.between(from, to)
                && d.expires > state.turn()
                && if d.from == from {
                    d.terms.give.open_borders
                } else {
                    d.terms.request.open_borders
                }
        }) {
            return Err("border treaty already active");
        }
    }
    if check_balance
        && ((payment.gold > 0 && payer.gold < i64::from(payment.gold) * 100)
            || (payment.favor > 0 && payer.diplomatic_favor < i32::from(payment.favor)))
    {
        return Err("insufficient gold or favor");
    }
    if check_balance
        && payment.gold_per_turn > 0
        && u32::from(payment.gold_per_turn)
            > crate::economy::treasury::tradable_income(rules, ids, state, from)
    {
        return Err("insufficient recurring gold income");
    }

    // A proposal cannot be used to probe the partner's private stocks or free
    // capacity. Both sides are rechecked together before any item is moved.
    let mut inventory = None;
    let mut seen = c6_core::BitMask64::EMPTY;
    for &(kind, n) in &payment.resources {
        let class = rules
            .resources
            .get(kind.index())
            .ok_or("unknown resource")?
            .class;
        if n == 0 || seen.contains(kind.index()) {
            return Err("empty or duplicate resource shipment");
        }
        seen.insert(kind.index());
        let amount = i32::from(n);
        let linked: i32 = terms
            .attachments
            .iter()
            .filter_map(|a| match *a {
                c6_state::diplomacy::Attachment::Resource {
                    city,
                    kind: k,
                    amount,
                } if k == kind && state.cities().get(city).is_some_and(|c| c.owner == from) => {
                    Some(amount)
                }
                _ => None,
            })
            .sum();
        match class {
            ResourceClass::Luxury => {
                if check_balance {
                    let stock = inventory.get_or_insert_with(|| {
                        crate::economy::luxuries::inventory(rules, state, payer)
                    });
                    if stock[kind.index()].available() < amount + linked {
                        return Err("insufficient domestic luxury copies");
                    }
                }
            }
            ResourceClass::Strategic => {
                use crate::economy::stockpile::{available, capacity};
                if (check_balance
                    && amount + linked > available(payer, kind).min(capacity(rules, state, payer)))
                    || ((accepting || actor == to)
                        && available(payee, kind) + amount > capacity(rules, state, payee))
                {
                    return Err("invalid stockpile balance");
                }
            }
            _ => return Err("resource cannot be traded"),
        }
    }
    Ok(())
}

pub fn can_offer_treaty(
    rules: &CompiledRules,
    ids: StockIds,
    s: &GameState,
    actor: PlayerId,
    to: PlayerId,
    alliance: Option<c6_rules::Alliance>,
) -> bool {
    let terms = Terms {
        friendship: alliance.is_none(),
        alliance,
        ..Default::default()
    };
    prepare(rules, ids, s, actor, Order::Offer { to, terms }).is_ok()
}

pub(crate) fn prepare(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<Plan, &'static str> {
    let deals = state.diplomacy().deals();
    let pending = |proposal: &Deal| {
        if proposal.active || proposal.to != actor || proposal.expires <= state.turn() {
            return Err("not an incoming proposal");
        }
        deals
            .iter()
            .position(|d| d == proposal)
            .ok_or("proposal has changed")
    };
    let order = match order {
        Order::AcceptOffer { proposal } => {
            pending(&proposal)?;
            Order::Accept {
                from: proposal.from,
            }
        }
        other => other,
    };
    let propose = |to, mut terms: Terms, index: Option<usize>| {
        terms.attachments.clear();
        if index.is_none() && deals.iter().any(|d| !d.active && d.between(actor, to)) {
            return Err("already negotiating");
        }
        Ok(Plan {
            assets: Default::default(),
            status: if index.is_some() {
                Status::Countered
            } else {
                Status::Proposed
            },
            index,
            deal: Deal {
                from: actor,
                to,
                terms,
                active: false,
                expires: state.turn() + 2,
            },
        })
    };
    let mut plan = match order {
        Order::Counter { proposal, terms } => {
            let index = pending(&proposal)?;
            if proposal.terms.demand || terms.demand {
                return Err("tribute demands cannot be countered");
            }
            propose(proposal.from, terms, Some(index))?
        }
        Order::Demand { to, request } => propose(
            to,
            Terms {
                request,
                demand: true,
                ..Default::default()
            },
            None,
        )?,
        Order::Offer { to, terms } => {
            if terms.demand {
                return Err("use the demand order for tribute");
            }
            propose(to, terms, None)?
        }
        _ => {
            let (from, to, status) = match order {
                Order::Accept { from } => (from, actor, Status::Accepted),
                Order::Decline { from } => (from, actor, Status::Declined),
                Order::Withdraw { to } => (actor, to, Status::Withdrawn),
                _ => unreachable!(),
            };
            let (i, deal) = deals
                .iter()
                .enumerate()
                .find(|(_, d)| {
                    !d.active && d.from == from && d.to == to && d.expires > state.turn()
                })
                .ok_or("no matching proposal")?;
            let deal = deal.clone();
            if status != Status::Accepted {
                return Ok(Plan {
                    assets: Default::default(),
                    status,
                    deal,
                    index: Some(i),
                });
            }
            Plan {
                assets: Default::default(),
                status,
                deal,
                index: Some(i),
            }
        }
    };
    let Deal {
        from,
        to,
        ref terms,
        ..
    } = plan.deal;
    if from == to
        || [from, to].iter().any(|&id| {
            !state
                .players()
                .get(id)
                .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        })
    {
        return Err("deals require two living major players");
    }
    let rel = state.diplomacy().get(from, to);
    if !rel.met || rel.at_war != terms.peace.is_some() || *terms == Terms::default() {
        return Err("empty deal or unavailable partner");
    }
    if terms.demand
        && (!eligible(state, from, to)
            || terms.request == Payment::default()
            || terms.request.favor > 0
            || terms.request.open_borders
            || terms.request.third_party_war.is_some())
    {
        return Err("unavailable tribute demand");
    }
    if terms.give.favor != 0 && terms.request.favor != 0 {
        return Err("favor can only flow in one direction");
    }
    if let Some(cities) = &terms.peace {
        if terms.friendship || terms.alliance.is_some() {
            return Err("peace cannot include friendship or alliance");
        }
        super::conquest::validate_terms(state, from, to, cities)?;
    }
    if terms.friendship
        && (rel.history.denounced_on.is_some()
            || state
                .diplomacy()
                .get(to, from)
                .history
                .denounced_on
                .is_some())
    {
        return Err("active denouncement");
    }
    if terms.friendship && rel.friendship {
        return Err("already friends");
    }
    if let Some(kind) = terms.alliance {
        if !rel.friendship {
            return Err("alliance requires friendship");
        }
        if rel.alliance {
            if !terms.exchange_order.is_empty()
                || terms.joint_war.is_some()
                || terms.give != Payment::default()
                || terms.request != Payment::default()
                || !deals.iter().any(|d| {
                    d.active
                        && d.between(from, to)
                        && d.terms.alliance == Some(kind)
                        && d.expires <= state.turn() + 5
                })
            {
                return Err("only the current alliance can be renewed in its final five turns");
            }
            return Ok(plan);
        }
        for id in [from, to] {
            if !state
                .players()
                .get(id)
                .unwrap()
                .has_civic(ids.c_civil_service)
                || state.diplomacy().allies(id).any(|(_, k)| kind == k)
            {
                return Err("alliance requires Civil Service and an unused alliance type");
            }
        }
    }
    if plan.status != Status::Accepted {
        super::assets::bind(rules, state, &mut plan.deal)?;
    }
    let terms = &plan.deal.terms;
    check_payment(
        rules,
        ids,
        state,
        from,
        to,
        terms,
        &terms.give,
        actor,
        plan.status == Status::Accepted,
    )?;
    check_payment(
        rules,
        ids,
        state,
        to,
        from,
        terms,
        &terms.request,
        actor,
        plan.status == Status::Accepted,
    )?;
    super::agreements::validate(rules, ids, state, &plan.deal)?;
    plan.assets = super::assets::Plan::prepare(rules, state, &plan.deal)?;
    Ok(plan)
}

fn transfer(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    from: PlayerId,
    to: PlayerId,
    payment: &mut Payment,
) {
    for (id, sign) in [(from, -1i32), (to, 1)] {
        let mut p = world.player_mut(id).unwrap();
        *p.gold_mut() += i64::from(sign) * i64::from(payment.gold) * 100;
        *p.diplomatic_favor_mut() += sign * i32::from(payment.favor);
    }
    // Remove immediate items before a recurring agreement enters the ledger.
    payment.gold = 0;
    payment.favor = 0;
    payment.resources.retain(|&(kind, n)| {
        if rules.resource(kind).class == ResourceClass::Luxury {
            return true;
        }
        world.player_mut(from).unwrap().strategic_stock_mut()[kind.index()] -= i32::from(n);
        world.player_mut(to).unwrap().strategic_stock_mut()[kind.index()] += i32::from(n);
        false
    });
}

pub(crate) fn apply(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    plan: Plan,
    events: &mut Vec<GameEvent>,
) {
    let mut d = plan.deal;
    let (from, to) = (d.from, d.to);
    if let Some(index) = plan.index {
        world.remove_deal(index);
    }
    if matches!(plan.status, Status::Proposed | Status::Countered) {
        world.add_deal(d);
    } else if plan.status == Status::Accepted {
        use super::intelligence::gossip::{Gossip, notify};
        super::congress::emergency::gift(world, &d);
        if d.terms.peace.is_some() {
            super::war::peace(rules, world, from, to, events);
        }
        transfer(rules, world, d.from, d.to, &mut d.terms.give);
        transfer(rules, world, d.to, d.from, &mut d.terms.request);
        plan.assets.apply(rules, ids, world, &mut d, events);
        d.active = true;
        d.expires = world.state().turn() + treaty_duration(world.state());
        super::agreements::apply(rules, ids, world, &mut d, events);
        let t = &d.terms;
        if t.demand {
            let mut h = world.state().diplomacy().get(to, from).history;
            h.demands.value = h.demands.value.saturating_sub(5);
            h.demands.turns_since_change = 0;
            world.set_diplomatic_history(to, from, h);
        }
        // Treaty dates are inclusive in XP2. Keep any payments separate so
        // renewal cannot extend their term or add a thirty-first payment.
        let access = t.give.open_borders || t.request.open_borders;
        let payment = !t.give.resources.is_empty()
            || !t.request.resources.is_empty()
            || t.give.gold_per_turn != 0
            || t.request.gold_per_turn != 0;
        if t.alliance.is_some() || t.friendship {
            let shared = crate::visibility::allied_sight(rules, world.state(), from, to);
            notify(
                world,
                if t.alliance.is_some() {
                    Gossip::Alliance
                } else {
                    Gossip::Friendship
                },
                from,
                Some(to),
            );
            if t.alliance.is_some() {
                // XP2 skips friendship expiry while allied and ends both rights
                // together. Replace the standalone treaty, leaving payments alone.
                for i in (0..world.state().diplomacy().deals().len()).rev() {
                    let old = &world.state().diplomacy().deals()[i];
                    if old.active
                        && old.between(from, to)
                        && (old.terms.friendship || old.terms.alliance.is_some())
                    {
                        world.remove_deal(i);
                    }
                }
            }
            world.add_deal(Deal {
                terms: Terms {
                    friendship: t.friendship,
                    alliance: t.alliance,
                    ..Default::default()
                },
                ..d
            });
            if t.alliance.is_some() {
                crate::visibility::grant_pair(rules, world, from, to, shared);
                for owner in [d.from, d.to] {
                    crate::progression::boost_civic(rules, world, owner, ids.c_diplomatic_service);
                }
                super::alliances::check_chemistry(rules, ids, world, d.from, d.to);
            }
            d.terms.friendship = false;
            d.terms.alliance = None;
        }
        notify(world, Gossip::Deal, from, Some(to));
        let fixed_expiry = world.state().turn() + DURATION;
        if access && payment && d.expires != fixed_expiry {
            // XP2 expires each item independently. Group only coincident deadlines.
            let mut terms = Terms::default();
            terms.give.open_borders = std::mem::take(&mut d.terms.give.open_borders);
            terms.request.open_borders = std::mem::take(&mut d.terms.request.open_borders);
            world.add_deal(Deal { terms, ..d });
        }
        if payment {
            d.expires = fixed_expiry;
        }
        if access || payment {
            world.add_deal(d);
        }
    }
    events.push(GameEvent::DealChanged {
        from,
        to,
        status: plan.status,
    });
}

/// Advance dates without activating a player. Gold is collected only by the
/// treasury. The engine separates the boundary from the first post-tax sweep.
pub fn settle(world: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    let (rules, ids) = c6_rules::stock_rules();
    start_round(rules, ids, world, events);
    after_tax(rules, world, events);
}

pub(crate) fn start_round(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    super::alliances::advance(rules, ids, world);
    expire(rules, world, events, false);
}

/// XP2's manager sweeps expired deals globally after taxation, before culture.
/// Only the first activation on the end date sees those items in its treasury.
pub(crate) fn after_tax(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) -> bool {
    expire(rules, world, events, true)
}

fn expire(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
    after_tax: bool,
) -> bool {
    let mut changed = false;
    for i in (0..world.state().diplomacy().deals().len()).rev() {
        let d = &world.state().diplomacy().deals()[i];
        let (from, to, expires) = (d.from, d.to, d.expires);
        let access = [
            (
                from,
                to,
                d.active && (d.terms.alliance.is_some() || d.terms.give.open_borders),
            ),
            (
                to,
                from,
                d.active && (d.terms.alliance.is_some() || d.terms.request.open_borders),
            ),
        ];
        let treaty = d.active && (d.terms.alliance.is_some() || d.terms.friendship);
        let valid = super::agreements::valid_at_settlement(world.state(), d)
            // Item::IsExpired only considers the date and war. Recurring
            // gold, resource and border items survive a peaceful elimination.
            && ((d.active && !treaty) || [d.from, d.to]
                .into_iter()
                .all(|id| world.state().players().get(id).is_some_and(|p| p.alive)));
        let due = world.state().turn() == expires && !treaty && (!d.active || after_tax);
        if !valid || world.state().turn() > expires || due {
            let luxury = d.active
                && (!d.terms.give.resources.is_empty() || !d.terms.request.resources.is_empty());
            changed |= d.active;
            world.remove_deal(i);
            if luxury {
                // Resource changes reallocate amenities immediately, in time for culture.
                for id in [from, to] {
                    crate::economy::allocate_luxuries(rules, world, id);
                }
            }
            if valid {
                for (host, guest, was_granted) in access {
                    if was_granted {
                        crate::movement::borders::closed(rules, world, host, guest);
                    }
                }
            }
            events.push(GameEvent::DealChanged {
                from,
                to,
                status: Status::Expired,
            });
        }
    }
    changed
}
