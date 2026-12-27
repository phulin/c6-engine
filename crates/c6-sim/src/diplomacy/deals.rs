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

/// NoCurrentOpenBorders includes alliance, team and emergency grants.
/// XP2 has no open-border action in the war or denounced states.
pub fn can_trade_borders(ids: StockIds, state: &GameState, from: PlayerId, to: PlayerId) -> bool {
    let relations = state.diplomacy();
    super::statements::partners(state, from, to)
        && state
            .players()
            .get(from)
            .unwrap()
            .has_civic(ids.c_early_empire)
        && !relations.has_open_borders(from, to)
        && relations.get(from, to).history.denounced_on.is_none()
        && relations.get(to, from).history.denounced_on.is_none()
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
    if payment.open_borders && !can_trade_borders(ids, state, from, to) {
        return Err("border treaty unavailable");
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
                || state.living_allies(id).any(|(_, k)| kind == k)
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
        d.active = true;
        d.expires = world.state().turn() + treaty_duration(world.state());
        if d.terms.alliance.is_some() && world.state().diplomacy().get(from, to).alliance {
            world.renew_alliance(from, to, d.expires);
        } else {
            if d.terms.peace.is_some() {
                super::war::peace(rules, world, from, to, events);
            }
            plan.assets.apply(rules, ids, world, &d, events);
            super::agreements::apply(rules, ids, world, &d, events);
            if d.terms.friendship {
                notify(world, Gossip::Friendship, from, Some(to));
                world.add_deal(Deal {
                    terms: Terms {
                        friendship: true,
                        ..Default::default()
                    },
                    ..d
                });
            }
            // OnDealEnacted follows the last item's PostEnact.
            super::congress::emergency::gift(world, &d);
            notify(world, Gossip::Deal, from, Some(to));
            if d.terms.demand {
                let mut h = world.state().diplomacy().get(to, from).history;
                h.demands.value = h.demands.value.saturating_sub(5);
                h.demands.turns_since_change = 0;
                world.set_diplomatic_history(to, from, h);
            }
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
    // The manager walks deals in insertion order. Removing one shifts
    // the next deal into the same slot.
    let mut i = 0;
    while let Some(d) = world.state().diplomacy().deals().get(i) {
        let (from, to, expires) = (d.from, d.to, d.expires);
        let alliance = d.active && d.terms.alliance.is_some();
        let treaty = alliance || d.active && d.terms.friendship;
        let living = || {
            [from, to]
                .into_iter()
                .all(|id| world.state().players().get(id).is_some_and(|p| p.alive))
        };
        // DiplomaticRelations only checks friendship and alliance clocks
        // for living majors, before activation. The item manager continues
        // to service dated payments and access even after a peaceful defeat.
        if treaty && (after_tax || !living()) {
            i += 1;
            continue;
        }
        let valid =
            super::agreements::valid_at_settlement(world.state(), d) && (d.active || living());
        let due = world.state().turn() == expires && !treaty && (!d.active || after_tax);
        if !valid || world.state().turn() > expires || due {
            let luxury = d.active
                && (!d.terms.give.resources.is_empty() || !d.terms.request.resources.is_empty());
            let give = d.active && d.terms.give.open_borders;
            let request = d.active && d.terms.request.open_borders;
            changed |= d.active;
            let mut access = [
                (from, to, give || alliance),
                (to, from, request || alliance),
            ];
            // SetHasAllied ends the lower seat's incoming access first.
            // Deal::DoTurn instead revokes the activating player's outgoing
            // items before removing the remaining expired items.
            if (alliance && from < to) || (!alliance && world.state().active_player() == to) {
                access.swap(0, 1);
            }
            if give && request {
                let (host, guest, _) = access[0];
                world.edit_deal_payment(i, host, |p| p.open_borders = false);
                crate::movement::borders::closed(rules, world, host, guest);
                access[0].2 = false;
            }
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
        } else {
            i += 1;
        }
    }
    changed
}
