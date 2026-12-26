//! Bilateral consent and settlement. A proposal never reserves assets.
use crate::GameEvent;
use c6_core::PlayerId;
use c6_rules::{CompiledRules, ResourceClass, StockIds};
use c6_state::diplomacy::{Deal, Payment, Terms};
use c6_state::{GameState, PlayerKind, WorldMut};
use serde::{Deserialize, Serialize};

pub const DURATION: u32 = 30;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Offer { to: PlayerId, terms: Terms },
    Accept { from: PlayerId },
    Decline { from: PlayerId },
    Withdraw { to: PlayerId },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Proposed,
    Accepted,
    Declined,
    Withdrawn,
    Expired,
}

pub(crate) struct Plan {
    assets: super::assets::Plan,
    status: Status,
    deal: Deal,
    index: Option<usize>,
}

fn check_payment(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    from: PlayerId,
    to: PlayerId,
    terms: &Terms,
    payment: &Payment,
    check_balance: bool,
) -> Result<(), &'static str> {
    let payer = state.players().get(from).ok_or("unknown player")?;
    let payee = state.players().get(to).ok_or("unknown player")?;
    if payment.open_borders && !payer.has_civic(ids.c_early_empire) {
        return Err("border treaty requires Early Empire");
    }
    if check_balance
        && (payer.gold < i64::from(payment.gold) * 100
            || payer.diplomatic_favor < i32::from(payment.favor))
    {
        return Err("insufficient gold or favor");
    }
    if !payment.luxuries.is_empty() {
        // Only validate a partner's private balance at acceptance. An offer
        // cannot be used to inspect another player's unrevealed resources.
        let mut inventory = check_balance.then(|| {
            crate::economy::luxuries::inventory_from(rules, state, payer, |id| {
                !super::assets::attached(terms, id)
            })
        });
        for &(k, n) in &payment.luxuries {
            if n == 0
                || rules
                    .resources
                    .get(k.index())
                    .is_none_or(|r| r.class != ResourceClass::Luxury)
            {
                return Err("invalid luxury shipment");
            }
            if let Some(stock) = inventory.as_mut() {
                let item = &mut stock[k.index()];
                if item.available() < i32::from(n) {
                    return Err("insufficient domestic luxury copies");
                }
                // A second line for the same resource can only use copies
                // that are still available after the first line.
                item.exported += i32::from(n);
            }
        }
    }
    if let Some((kind, amount)) = payment.strategic {
        if amount == 0
            || !rules
                .resources
                .get(kind.index())
                .is_some_and(|r| r.class == ResourceClass::Strategic)
        {
            return Err("invalid strategic shipment");
        }
        if check_balance
            && (crate::economy::stockpile::available(rules, state, payer, kind) < i32::from(amount)
                || crate::economy::stockpile::available(rules, state, payee, kind)
                    + i32::from(amount)
                    > crate::economy::stockpile::capacity(rules, state, payee))
        {
            return Err("invalid stockpile balance");
        }
    }
    Ok(())
}

pub(crate) fn prepare(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<Plan, &'static str> {
    let deals = state.diplomacy().deals();
    let mut plan = match order {
        Order::Offer { to, terms } => {
            if deals.iter().any(|d| !d.active && d.between(actor, to)) {
                return Err("already negotiating");
            }
            Plan {
                assets: Default::default(),
                status: Status::Proposed,
                index: None,
                deal: Deal {
                    from: actor,
                    to,
                    terms,
                    active: false,
                    expires: state.turn() + 2,
                },
            }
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
            if terms.joint_war.is_some()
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
    check_payment(rules, ids, state, from, to, terms, &terms.give, true)?;
    check_payment(
        rules,
        ids,
        state,
        to,
        from,
        terms,
        &terms.request,
        plan.status == Status::Accepted,
    )?;
    super::agreements::validate(rules, ids, state, &plan.deal)?;
    plan.assets = super::assets::Plan::prepare(rules, state, &plan.deal)?;
    Ok(plan)
}

fn transfer(world: &mut WorldMut<'_>, from: PlayerId, to: PlayerId, payment: &Payment) {
    for (id, sign) in [(from, -1i32), (to, 1)] {
        let mut p = world.player_mut(id).unwrap();
        *p.gold_mut() += i64::from(sign) * i64::from(payment.gold) * 100;
        *p.diplomatic_favor_mut() += sign * i32::from(payment.favor);
        if let Some((kind, amount)) = payment.strategic {
            p.strategic_stock_mut()[kind.index()] += sign * i32::from(amount);
        }
    }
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
    if plan.status == Status::Proposed {
        world.add_deal(d);
    } else if plan.status == Status::Accepted {
        use super::intelligence::gossip::{Gossip, notify};
        super::congress::emergency::gift(world, &d);
        if d.terms.peace.is_some() {
            super::war::peace(rules, world, from, to, events);
        }
        plan.assets.apply(rules, ids, world, &mut d, events);
        if let Some(items) = d.terms.peace.take() {
            super::conquest::settle(rules, world, from, to, &items, events);
        }
        d.active = true;
        d.expires = world.state().turn() + DURATION;
        super::agreements::apply(rules, ids, world, &mut d, events);
        let t = &d.terms;
        transfer(world, d.from, d.to, &t.give);
        transfer(world, d.to, d.from, &t.request);
        // Treaty dates are inclusive in XP2. Keep any payments separate so
        // renewal cannot extend their term or add a thirty-first payment.
        let recurring = !t.give.luxuries.is_empty()
            || !t.request.luxuries.is_empty()
            || t.give.open_borders
            || t.request.open_borders
            || t.give.gold_per_turn != t.request.gold_per_turn;
        if t.alliance.is_some() || t.friendship {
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
            if t.alliance.is_some()
                && let Some(i) = world.state().diplomacy().deals().iter().position(|old| {
                    old.active && old.between(d.from, d.to) && old.terms.alliance.is_some()
                })
            {
                world.remove_deal(i);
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
                for owner in [d.from, d.to] {
                    crate::progression::boost_civic(rules, world, owner, ids.c_diplomatic_service);
                }
                super::alliances::check_chemistry(rules, ids, world, d.from, d.to);
            }
            d.terms.friendship = false;
            d.terms.alliance = None;
        }
        notify(world, Gossip::Deal, from, Some(to));
        if recurring {
            world.add_deal(d);
        }
    }
    events.push(GameEvent::DealChanged {
        from,
        to,
        status: plan.status,
    });
}

// Pay at round end, including the final round. Net opposite payments and cap at
// available treasury so an insolvent partner cannot create money.
pub fn settle(world: &mut WorldMut<'_>, events: &mut Vec<GameEvent>) {
    let (rules, ids) = c6_rules::stock_rules();
    settle_with_rules(rules, ids, world, events);
}

pub(crate) fn settle_with_rules(
    rules: &CompiledRules,
    ids: StockIds,
    world: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    super::alliances::advance(rules, ids, world);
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
            && [d.from, d.to]
                .into_iter()
                .all(|id| world.state().players().get(id).is_some_and(|p| p.alive));
        if valid && d.active {
            let net =
                i64::from(d.terms.give.gold_per_turn) - i64::from(d.terms.request.gold_per_turn);
            let (payer, recipient) = if net >= 0 {
                (d.from, d.to)
            } else {
                (d.to, d.from)
            };
            let payment =
                (net.abs() * 100).min(world.state().players().get(payer).unwrap().gold.max(0));
            if payment > 0 {
                *world.player_mut(payer).unwrap().gold_mut() -= payment;
                *world.player_mut(recipient).unwrap().gold_mut() += payment;
            }
        }
        if !valid || world.state().turn() > expires || (!treaty && world.state().turn() == expires)
        {
            world.remove_deal(i);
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
}
