//! Bilateral consent and settlement. A proposal never reserves assets.
mod resources;
use crate::GameEvent;
use c6_core::PlayerId;
use c6_rules::{CompiledRules, StockIds};
use c6_state::diplomacy::{Deal, Payment, Terms};
use c6_state::{GameState, PlayerKind, WorldMut};
pub use resources::tradable_resources;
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

impl Order {
    pub(crate) fn is_reply(&self) -> bool {
        matches!(
            self,
            Self::Accept { .. }
                | Self::AcceptOffer { .. }
                | Self::Decline { .. }
                | Self::Counter { .. }
        )
    }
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
        && !super::sessions::busy(s, actor, target)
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

/// Whole units available before enacting any item of a working deal.
/// Pending offers do not reserve balances. Promise requests already debit favor.
pub fn tradable_gold(player: &c6_state::Player) -> u32 {
    (player.gold / 100).clamp(0, i64::from(u32::MAX)) as u32
}

pub fn tradable_favor(player: &c6_state::Player) -> u16 {
    player.diplomatic_favor.clamp(0, i32::from(u16::MAX)) as u16
}

fn check_payment(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    from: PlayerId,
    to: PlayerId,
    terms: &Terms,
    payment: &Payment,
    accepting: bool,
) -> Result<(), &'static str> {
    let payer = state.players().get(from).ok_or("unknown player")?;
    let payee = state.players().get(to).ok_or("unknown player")?;
    if payment.open_borders && !can_trade_borders(ids, state, from, to) {
        return Err("border treaty unavailable");
    }
    // SendWorkingDeal and EnactWorkingDeal validate every item on both
    // sides. A reciprocal payment cannot finance another item in this deal.
    if payment.gold > tradable_gold(payer) || payment.favor > tradable_favor(payer) {
        return Err("insufficient gold or favor");
    }
    if payment.gold_per_turn > 0
        && u32::from(payment.gold_per_turn)
            > crate::economy::treasury::tradable_income(rules, ids, state, from)
    {
        return Err("insufficient recurring gold income");
    }

    resources::check(rules, state, payer, payee, terms, payment, accepting)
}

/// Full turn and item checks for the observing player, including replies
/// to a proposal whose participants' balances may have changed.
pub fn can_order(
    rules: &CompiledRules,
    ids: StockIds,
    s: &GameState,
    actor: PlayerId,
    order: Order,
) -> bool {
    checked_order(rules, ids, s, actor, order).is_some()
}

/// Preview the exact working deal including its locked items. Replies
/// that close or enact the proposal have no new working deal.
pub fn proposal(
    rules: &CompiledRules,
    ids: StockIds,
    s: &GameState,
    actor: PlayerId,
    order: Order,
) -> Option<Deal> {
    checked_order(rules, ids, s, actor, order)
        .filter(|plan| matches!(plan.status, Status::Proposed | Status::Countered))
        .map(|plan| plan.deal)
}

fn checked_order(
    rules: &CompiledRules,
    ids: StockIds,
    s: &GameState,
    actor: PlayerId,
    order: Order,
) -> Option<Plan> {
    ((s.active_player() == actor || order.is_reply())
        && s.phase() != c6_state::Phase::Finished
        && s.players().get(actor).is_some_and(|p| p.alive)
        && s.pending_capture().is_none()
        && s.congress().pending(actor).next().is_none())
    .then(|| prepare(rules, ids, s, actor, order).ok())
    .flatten()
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
        if index.is_none() && super::sessions::busy(state, actor, to) {
            return Err("diplomatic session in progress");
        }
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
            // DeclareFriend and RenewAlliance use standalone statement responses.
            if proposal.terms.friendship
                || terms.friendship
                || ((proposal.terms.alliance.is_some() || terms.alliance.is_some())
                    && state.diplomacy().get(actor, proposal.from).alliance)
            {
                return Err("standalone diplomatic statements cannot be countered");
            }
            propose(proposal.from, terms, Some(index))?
        }
        Order::Demand { to, request } => {
            // The XP2 demand panel omits lump sums, favor and agreements.
            // Already submitted items go through the manager's normal validation.
            if request.gold > 0
                || request.favor > 0
                || request.open_borders
                || request.third_party_war.is_some()
            {
                return Err("item unavailable for tribute");
            }
            propose(
                to,
                Terms {
                    request,
                    demand: true,
                    ..Default::default()
                },
                None,
            )?
        }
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
    if terms.demand && (!eligible(state, from, to) || terms.request == Payment::default()) {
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
    if terms.friendship
        && *terms
            != (Terms {
                friendship: true,
                ..Default::default()
            })
    {
        return Err("friendship is a standalone declaration");
    }
    if terms.friendship && rel.friendship {
        return Err("already friends");
    }
    if let Some(kind) = terms.alliance {
        if !rel.friendship {
            return Err("alliance requires friendship");
        }
        if rel.alliance {
            if *terms
                != (Terms {
                    alliance: Some(kind),
                    ..Default::default()
                })
            {
                return Err("alliance renewal is a standalone statement");
            }
            let current = deals
                .iter()
                .find(|d| d.active && d.between(from, to) && d.terms.alliance == Some(kind))
                .ok_or("no matching alliance")?;
            if current.expires.saturating_sub(state.turn()) > 5 {
                return Err("alliance renewal requires five or fewer turns remaining");
            }
            // A renewal must never turn into a new alliance after expiry.
            plan.deal.expires = plan.deal.expires.min(current.expires.saturating_add(1));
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
        plan.status == Status::Accepted,
    )?;
    super::agreements::validate(rules, ids, state, &plan.deal)?;
    plan.assets =
        super::assets::Plan::prepare(rules, state, &plan.deal, plan.status == Status::Accepted)?;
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
            if !d.terms.friendship {
                // EnactWorkingDeal also invokes the global cleanup. This
                // path does not run the participant's DoTurn listeners.
                expire(rules, world, events, Sweep::Enacted);
            }
            if d.terms.demand {
                let mut h = world.state().diplomacy().get(to, from).history;
                h.demands.value = c6_rules::modifier::opinion::Opinion::Demand
                    .def()
                    .incident(h.demands.value);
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
    super::alliances::advance(rules, ids, world, events);
    expire(rules, world, events, Sweep::Round);
}

/// XP2's manager sweeps expired deals globally after taxation, before culture.
/// Only the first activation on the end date sees those items in its treasury.
pub(crate) fn after_tax(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) -> bool {
    expire(rules, world, events, Sweep::AfterTax)
}

/// A private activation evaluates only the owner's scheduled items. Never
/// inspect other players' agreements or simulate their border expulsions.
pub(crate) fn forecast_after_tax(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    events: &mut Vec<GameEvent>,
) -> bool {
    expire(rules, world, events, Sweep::Forecast(actor))
}

#[derive(Clone, Copy)]
enum Sweep {
    Round,
    Enacted,
    AfterTax,
    Forecast(PlayerId),
}

// RemoveExpiredItems signals the first expired item only. Standalone
// removal by the global manager destroys the items without this signal.
fn reneged(world: &mut WorldMut<'_>, index: usize) {
    use super::intelligence::gossip::{Gossip, notify};
    use c6_state::diplomacy::Exchange;
    let s = world.state();
    let d = &s.diplomacy().deals()[index];
    let (a, b) = if s.diplomacy().get(d.from, d.to).initiated_war.is_some() {
        (d.from, d.to)
    } else {
        (d.to, d.from)
    };
    let first = super::assets::ordered_items(&d.terms)
        .ok()
        .and_then(|items| items.first().copied());
    let amount = match first {
        Some((Exchange::GiveGoldPerTurn, _)) if a == d.from => d.terms.give.gold_per_turn,
        Some((Exchange::RequestGoldPerTurn, _)) if a == d.to => d.terms.request.gold_per_turn,
        _ => 0,
    };
    if amount > 0 {
        super::congress::emergency::renege(world, a, b, amount);
    }
    if world
        .state()
        .players()
        .get(a)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        notify(world, Gossip::Renege, a, Some(b));
    }
}

// Only items sent by the activating player run DoTurn. A global sweep
// destroys the rest without unregistering them from the two treasuries.
fn expire_payment(rules: &CompiledRules, world: &mut WorldMut<'_>, index: usize) {
    use c6_state::diplomacy::Exchange::*;
    let actor = world.state().active_player();
    let deal = &world.state().diplomacy().deals()[index];
    let Some(other) = deal.partner(actor) else {
        return;
    };
    let (payment, gold, resource) = if actor == deal.from {
        (&deal.terms.give, GiveGoldPerTurn, GiveResource)
    } else {
        (&deal.terms.request, RequestGoldPerTurn, RequestResource)
    };
    if payment.gold_per_turn == 0 {
        return;
    }
    // Earlier outgoing luxury revocations already affect city yields.
    // Later resources and the counterparty's items are still registered.
    let preceding = deal
        .terms
        .exchange_order
        .iter()
        .position(|&k| k == gold)
        .map_or(payment.resources.len(), |end| {
            deal.terms.exchange_order[..end]
                .iter()
                .filter(|&&k| k == resource)
                .count()
        });
    world.edit_deal_payment(index, actor, |p| {
        p.gold_per_turn = 0;
        p.resources.drain(..preceding);
    });
    if preceding > 0 {
        for player in [actor, other] {
            crate::economy::allocate_luxuries(rules, world, player);
        }
    }
    crate::economy::treasury::agreement_changed(rules, world, [actor, other]);
}

fn expire(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    events: &mut Vec<GameEvent>,
    sweep: Sweep,
) -> bool {
    let manager = !matches!(sweep, Sweep::Round);
    let mut changed = false;
    // The manager walks deals in insertion order. Removing one shifts
    // the next deal into the same slot.
    let mut i = 0;
    while let Some(d) = world.state().diplomacy().deals().get(i) {
        let war = d.active && world.state().diplomacy().at_war(d.from, d.to);
        if let Sweep::Forecast(actor) = sweep
            && (!d.active
                || d.partner(actor).is_none()
                || (!war && d.expires > world.state().turn()))
        {
            i += 1;
            continue;
        }
        let (from, to, expires) = (d.from, d.to, d.expires);
        let treaty = d.active && (d.terms.alliance.is_some() || d.terms.friendship);
        let living = || {
            [from, to]
                .into_iter()
                .all(|id| world.state().players().get(id).is_some_and(|p| p.alive))
        };
        // DiplomaticRelations only checks friendship and alliance clocks
        // for living majors, before activation. The item manager continues
        // to service dated payments and access even after a peaceful defeat.
        if treaty || (matches!(sweep, Sweep::Enacted) && !d.active) {
            i += 1;
            continue;
        }
        let valid = matches!(sweep, Sweep::Forecast(_))
            || super::agreements::valid_at_settlement(world.state(), d) && (d.active || living());
        let due = (world.state().turn() == expires || war) && (!d.active || manager);
        if !valid || world.state().turn() > expires || due {
            let active = d.active;
            let luxury = d.active
                && (!d.terms.give.resources.is_empty() || !d.terms.request.resources.is_empty());
            let give = d.active && d.terms.give.open_borders;
            let request = d.active && d.terms.request.open_borders;
            changed |= d.active;
            if let Sweep::Forecast(actor) = sweep {
                world.remove_deal(i);
                if luxury {
                    crate::economy::allocate_luxuries(rules, world, actor);
                }
                continue;
            }
            if war {
                if matches!(sweep, Sweep::AfterTax)
                    && d.partner(world.state().active_player()).is_some()
                {
                    reneged(world, i);
                }
                // War already displaced both parties and closed access.
                // Repeating the expulsion would move invading units again.
            }
            if active
                && matches!(sweep, Sweep::AfterTax)
                && (war || world.state().turn() >= expires)
            {
                expire_payment(rules, world, i);
            }
            let mut access = [(from, to, give), (to, from, request)];
            // Deal::DoTurn instead revokes the activating player's outgoing
            // items before removing the remaining expired items.
            if world.state().active_player() == to {
                access.swap(0, 1);
            }
            if !war && give && request {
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
            if valid && !war {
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
