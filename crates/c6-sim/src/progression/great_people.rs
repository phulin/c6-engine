//! XP2 Great People. Rates use Q8, balances retain sub-cent precision. Offer and patronage prices
//! are whole points or whole units of currency.
pub mod actions;
pub(crate) mod military;
mod pool;
use super::ages::Recruitment;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::modifiers::{self, EvalContext};
use c6_core::{PlayerId, PlotId, UnitId};
use c6_rules::{
    Channel, CompiledRules, GreatPersonClass as Class, RuleFlag, StockIds, TargetKind,
    great_people::IndividualId,
};
use c6_state::{
    GameState, PlayerKind, StandingOrder, Unit, WorldMut,
    great_people::Offer,
    income::{CENT, TICK},
};
pub use pool::initialize;
use serde::{Deserialize, Serialize};

/// Activation fires once per action or created work, even when charges remain.
/// The unit's plot determines the receiving city, independently of birthplace.
pub(crate) fn activated(r: &CompiledRules, w: &mut WorldMut<'_>, unit: UnitId) {
    super::religion::benefits::activated(r, w, unit);
    let s = w.state();
    let Some(u) = s.units().get(unit) else { return };
    let Some(city) = s
        .board()
        .city_owner(u.plot)
        .filter(|_| s.board().owner(u.plot) == Some(u.owner))
    else {
        return;
    };
    let amount = modifiers::sum_i32(
        r,
        s,
        TargetKind::City,
        Channel::GreatPersonActivationTiles,
        &EvalContext::for_city(u.owner, city),
    );
    if amount > 0 {
        crate::economy::borders::acquire(r, w, city, amount as u32);
    }
}

/// ActivateGreatPerson finishes movement only for a surviving unit.
/// Delayed destruction instead detaches it and refreshes the remaining
/// formation against the allowances in force after the activation.
pub(super) fn finish_activation(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    unit: UnitId,
    expended: bool,
) {
    if expended {
        crate::movement::change_escort(r, w, unit, None);
        w.delay_unit_death(unit);
    } else {
        crate::movement::finish_unit_moves(w, unit);
    }
}

/// DoReligion samples last turn's earnings before the Great People step.
/// Project earnings join this balance and recruitment refunds do not.
pub(crate) fn unused_faith_q8(rules: &CompiledRules, s: &GameState, p: &c6_state::Player) -> i64 {
    Class::ALL
        .into_iter()
        .map(|class| {
            let i = class as usize;
            let units = i64::from(p.gp_earned[i]) * CENT + i64::from(p.gp_fractions.earned[i]);
            if units > 0 && !can_earn_class(rules, s, p.id, class) {
                units
            } else {
                0
            }
        })
        .sum::<i64>()
        / TICK
}

/// Accrue Great Person points for `actor` from completed specialty districts,
/// and reserve or recruit the highest eligible claimant on each change.
pub fn settle_great_people(
    rules: &CompiledRules,
    _ids: StockIds,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) {
    initialize(rules, world);
    accrue(rules, world, actor, Settlement::Live);
}

/// Forecast the owner's deposits only. Deciding a claim can compare rival
/// balances and eligibility or recruit a unit and draw a replacement.
#[derive(Clone, Copy)]
pub(crate) enum Settlement {
    Live,
    Forecast,
}

impl Settlement {
    fn credit(
        self,
        rules: &CompiledRules,
        world: &mut WorldMut<'_>,
        actor: PlayerId,
        class: Class,
        amount: i64,
    ) {
        match self {
            Self::Live => change_precise(rules, world, actor, class, amount),
            Self::Forecast => {
                world.change_person_points_precise(actor, class, amount);
            }
        }
    }
}

pub(crate) fn accrue(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    settlement: Settlement,
) {
    let Some(gains) = record_earnings(rules, world, actor) else {
        return;
    };
    for class in Class::TIMELINE {
        let amount = gains[class as usize];
        if amount > 0 {
            settlement.credit(rules, world, actor, class, i64::from(amount) * TICK);
        }
    }
}

/// Replace last activation's earnings after Faith has been paid.
fn record_earnings(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
) -> Option<[i32; Class::COUNT]> {
    let gains = recurring_points(rules, world.state(), actor)?;
    let p = world.state().players().get(actor)?;
    let mut fractions = p.gp_fractions;
    fractions.earned = gains.map(|v| (v * 25 % 64) as u8);
    let earned = gains.map(|v| v * 25 / 64);
    if p.gp_earned != earned || p.gp_fractions != fractions {
        let mut p = world.player_mut(actor).unwrap();
        p.set_gp_earned(earned);
        p.set_gp_fractions(fractions);
    }
    Some(gains)
}

/// A class can keep accruing even when its timeline has no offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointAccount {
    pub class: Class,
    /// Spendable points plus any permanent recruitment credit.
    pub total_q8: i64,
    /// XP2 GetPointsPerTurn displays the last deposit plus project awards.
    pub earned_q8: i64,
    /// One activation under current conditions, excluding projects.
    pub recurring_q8: i32,
}

/// Report all classes in timeline order without making claims or drawing successors.
pub fn point_accounts(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
) -> impl Iterator<Item = PointAccount> {
    let gains = recurring_points(rules, s, actor);
    s.players()
        .get(actor)
        .into_iter()
        .zip(gains)
        .flat_map(move |(p, gains)| {
            Class::TIMELINE.map(|class| {
                let i = class as usize;
                let ticks = |value: i32, fraction: u8| {
                    (i64::from(value) * CENT + i64::from(fraction)) / TICK
                };
                PointAccount {
                    class,
                    total_q8: ticks(
                        p.person_points_at_speed(class, s.game_speed()),
                        p.gp_fractions.balance[i],
                    ),
                    earned_q8: ticks(p.gp_earned[i], p.gp_fractions.earned[i]),
                    recurring_q8: gains[i],
                }
            })
        })
}

fn recurring_points(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
) -> Option<[i32; Class::COUNT]> {
    let p = s.players().get(actor)?;
    if !p.alive || p.kind != PlayerKind::Major {
        return None;
    }
    // CalculatePointsPerTurn accumulates local sources in Q8. Effects
    // attached to qualifying cities can instead grant player-wide points.
    let mut gains = [0i32; Class::COUNT];
    // Player feature requirements grant once for the entire footprint.
    let mut counted = 0u64;
    for &cid in &p.cities {
        let Some(c) = s.cities().get(cid) else {
            continue;
        };
        for &plot in &c.territory {
            if let Some(site) = s.board().landmark(plot)
                && let Some(points) = site.person_points
                && counted & (1 << site.order) == 0
            {
                counted |= 1 << site.order;
                for (class, amount) in points {
                    gains[class as usize] += 256 * i32::from(amount);
                }
            }
        }
        let mut local = [0; Class::COUNT];
        let mut ctx = crate::modifiers::EvalContext::for_city(actor, cid);
        for m in crate::modifiers::matching_modifiers(
            rules,
            s,
            c6_rules::TargetKind::City,
            c6_rules::Channel::GreatPersonFlat,
            &ctx,
        ) {
            if let c6_rules::ModifierOp::GreatPersonPoints(class, n) = m.def.op {
                // Wonders are building rows. Bologna and city-conditioned
                // policies use AdjustGreatPersonPoints on the player.
                if matches!(m.source, c6_rules::ModifierSource::Wonder(_)) {
                    local[class as usize] += n;
                } else {
                    gains[class as usize] += 256 * n;
                }
            }
        }
        for bi in c
            .buildings
            .iter_ones()
            .filter(|&i| !c.pillaged_buildings.contains(i))
        {
            for &(class, amount) in &rules.buildings[bi].person_points {
                local[class as usize] += i32::from(amount);
            }
        }
        for &did in &c.districts {
            if let Some(d) = s.districts().get(did)
                && d.completed
                && !d.pillaged
            {
                for &(class, points) in &rules.district(d.kind).person_points {
                    ctx.great_person = Some(class);
                    let bonus = crate::modifiers::sum_i32(
                        rules,
                        s,
                        c6_rules::TargetKind::Player,
                        c6_rules::Channel::GreatPersonPointsFlat,
                        &ctx,
                    );
                    local[class as usize] += i32::from(points) + bonus;
                }
            }
        }
        for class in Class::ALL {
            let base = local[class as usize];
            if base > 0 {
                ctx.great_person = Some(class);
                let pct = crate::modifiers::sum_i32(
                    rules,
                    s,
                    c6_rules::TargetKind::City,
                    c6_rules::Channel::GreatPersonPointsPercent,
                    &ctx,
                );
                gains[class as usize] += base * 256 * (100 + pct).max(0) / 100;
            }
        }
    }
    for class in Class::ALL {
        let mut ctx = crate::modifiers::EvalContext::for_player(actor);
        ctx.great_person = Some(class);
        gains[class as usize] += 256
            * crate::modifiers::sum_i32(
                rules,
                s,
                c6_rules::TargetKind::Player,
                c6_rules::Channel::GreatPersonFlat,
                &ctx,
            );
        let base = &mut gains[class as usize];
        if *base > 0 {
            if modifiers::has_flag(rules, s, RuleFlag::DisablePersonPoints, &ctx) {
                *base = 0;
            } else {
                let pct = modifiers::sum_i32(
                    rules,
                    s,
                    TargetKind::Player,
                    Channel::GreatPersonPointsPercent,
                    &ctx,
                );
                // The empire rate is quantized before multiplication.
                *base += *base * (pct.max(0) * 256 / 100) / 256;
            }
        }
    }
    Some(gains)
}

pub(crate) fn project_points(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    class: Class,
    points: i32,
    settlement: Settlement,
) {
    let mut ctx = EvalContext::for_player(actor);
    ctx.great_person = Some(class);
    if modifiers::has_flag(rules, w.state(), RuleFlag::DisablePersonPoints, &ctx) {
        return;
    }
    if let Some(mut p) = w.player_mut(actor) {
        let amount = &mut p.gp_earned_mut()[class as usize];
        *amount = amount.saturating_add(points);
    }
    settlement.credit(rules, w, actor, class, i64::from(points) * CENT);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Currency {
    Gold,
    Faith,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    Recruit(IndividualId),
    Pass(IndividualId),
    Patronize(IndividualId, Currency),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Choice {
    pub person: IndividualId,
    pub points_cost: i32,
    pub claimed_by_you: bool,
    pub can_recruit: bool,
    pub pass_cost: Option<i32>,
    pub gold_cost: Option<i32>,
    pub faith_cost: Option<i32>,
}

fn spawn_plot(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    class: Class,
) -> Option<PlotId> {
    let player = s.players().get(actor)?;
    let cities = player
        .cities_in_slot_order()
        .filter_map(|id| s.cities().get(id));
    if class != Class::Admiral {
        return cities
            .filter(|city| {
                city.districts
                    .iter()
                    .filter_map(|&id| s.districts().get(id))
                    .any(|d| {
                        let def = rules.district(d.kind);
                        d.completed && def.role == class.district_role() && def.replaces.is_none()
                    })
            })
            .min_by_key(|city| std::cmp::Reverse(city.population))
            .or_else(|| s.cities().get(player.capital))
            .map(|city| city.plot)
            .or(player.start_plot);
    }

    // A Harbor need not be finished or repaired. Keep the first at the
    // highest population, or the last other sea-valid district in local order.
    let mut harbor = None;
    let mut fallback = None;
    for d in player
        .districts_in_slot_order()
        .filter_map(|id| s.districts().get(id))
    {
        if !s.board().terrain(d.plot).is_water()
            && !crate::movement::infrastructure::dual_domain(rules, s, d.plot)
        {
            continue;
        }
        let Some(city) = s.cities().get(d.city) else {
            continue;
        };
        if rules.district(d.kind).role == class.district_role() {
            if harbor.is_none_or(|(best, _)| city.population > best) {
                harbor = Some((city.population, d.plot));
            }
        } else {
            fallback = Some(d.plot);
        }
    }
    harbor.map(|(_, plot)| plot).or(fallback)
}

pub(crate) fn can_earn_class(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    class: Class,
) -> bool {
    let Some(p) = s.players().get(actor) else {
        return false;
    };
    if !p.alive
        || p.kind != PlayerKind::Major
        || s.great_people().offer(class).is_none()
        || rules.great_people_units[class as usize].is_none()
        || class == Class::Prophet
            && (p.religion.is_some() || s.great_people().received(actor, class))
    {
        return false;
    }
    let mut ctx = EvalContext::for_player(actor);
    ctx.great_person = Some(class);
    !modifiers::has_flag(rules, s, RuleFlag::ExcludeGreatPerson, &ctx)
}

pub(crate) fn can_earn_here(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    class: Class,
) -> bool {
    can_earn_class(rules, s, actor, class) && spawn_plot(rules, s, actor, class).is_some()
}

fn eligible(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    class: Class,
    offer: Offer,
) -> bool {
    offer.claimant.is_none_or(|id| id == actor)
        && !offer.passed.contains(actor.index())
        && can_earn_here(rules, s, actor, class)
}

fn price(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    currency: Currency,
    missing: i32,
) -> i32 {
    match currency {
        Currency::Gold => 200 + 15 * missing.max(0),
        Currency::Faith => {
            let base = 150 + 10 * missing.max(0);
            let discount = modifiers::sum_i32(
                rules,
                s,
                TargetKind::Player,
                Channel::FaithPatronageDiscount,
                &EvalContext::for_player(actor),
            )
            .max(0);
            (base - base * (discount * 256 / 100) / 256).max(1)
        }
    }
}

pub fn choices<'a>(
    rules: &'a CompiledRules,
    s: &'a GameState,
    actor: PlayerId,
) -> impl Iterator<Item = Choice> + 'a {
    Class::TIMELINE.into_iter().filter_map(move |class| {
        let offer = s.great_people().offer(class)?;
        let allowed = eligible(rules, s, actor, class, offer);
        let points = s
            .players()
            .get(actor)?
            .person_points_at_speed(class, s.game_speed())
            / 100;
        let claimed_by_you = offer.claimant == Some(actor);
        let patronage = |currency| {
            (allowed && !claimed_by_you)
                .then(|| price(rules, s, actor, currency, offer.cost - points))
        };
        Some(Choice {
            person: offer.person,
            points_cost: offer.cost,
            claimed_by_you,
            can_recruit: allowed && points >= offer.cost,
            pass_cost: (allowed && claimed_by_you && offer.cost > 0 && points >= offer.cost / 5)
                .then_some(offer.cost / 5),
            gold_cost: patronage(Currency::Gold),
            faith_cost: patronage(Currency::Faith),
        })
    })
}

pub fn validate(
    rules: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    order: Order,
) -> Result<(), &'static str> {
    let person = match order {
        Order::Recruit(id) | Order::Pass(id) | Order::Patronize(id, _) => id,
    };
    let choice = choices(rules, s, actor)
        .find(|c| c.person == person)
        .ok_or("individual no longer available")?;
    let p = s.players().get(actor).ok_or("unknown player")?;
    match order {
        Order::Recruit(_) if choice.can_recruit => Ok(()),
        Order::Pass(_) if choice.pass_cost.is_some() => Ok(()),
        Order::Patronize(_, Currency::Gold)
            if choice
                .gold_cost
                .is_some_and(|cost| p.gold >= i64::from(cost) * 100) =>
        {
            Ok(())
        }
        Order::Patronize(_, Currency::Faith)
            if choice
                .faith_cost
                .is_some_and(|cost| p.faith >= i64::from(cost) * 100) =>
        {
            Ok(())
        }
        _ => Err("Great Person unavailable or insufficient balance"),
    }
}

fn highest(rules: &CompiledRules, s: &GameState, class: Class, offer: Offer) -> Option<PlayerId> {
    s.players()
        .iter()
        .filter(|(id, p)| {
            p.person_points_at_speed(class, s.game_speed()) / 100 >= offer.cost
                && eligible(rules, s, *id, class, offer)
        })
        .max_by_key(|(id, p)| {
            (
                p.person_points_at_speed(class, s.game_speed()),
                p.gp_fractions.balance[class as usize],
                std::cmp::Reverse(id.index()),
            )
        })
        .map(|(id, _)| id)
}

fn claim(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, class: Class, offer: Offer) {
    w.edit_great_people(|g| g.current[class as usize].as_mut().unwrap().claimant = Some(actor));
    if w.state()
        .players()
        .get(actor)
        .unwrap()
        .human_difficulty
        .is_none()
    {
        apply(rules, w, actor, Order::Recruit(offer.person));
    }
}

pub(crate) fn change_points(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    class: Class,
    delta: i32,
) {
    change_precise(rules, w, actor, class, i64::from(delta) * 64)
}

fn change_precise(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    class: Class,
    delta: i64,
) {
    initialize(rules, w);
    if !w
        .state()
        .players()
        .get(actor)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
        || !w.change_person_points_precise(actor, class, delta)
    {
        return;
    }
    let Some(offer) = w.state().great_people().offer(class) else {
        return;
    };
    if offer.claimant.is_none()
        && w.state()
            .players()
            .get(actor)
            .unwrap()
            .person_points_at_speed(class, w.state().game_speed())
            / 100
            >= offer.cost
        && highest(rules, w.state(), class, offer) == Some(actor)
    {
        claim(rules, w, actor, class, offer);
    }
}

fn pass(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    class: Class,
    mut offer: Offer,
) {
    let fee = offer.cost / 5;
    offer.claimant = None;
    offer.passed.insert(actor.index());
    offer.cost -= fee;
    w.edit_great_people(|g| g.current[class as usize] = Some(offer));
    w.change_person_points(actor, class, -100 * fee);
    if let Some(other) = highest(rules, w.state(), class, offer) {
        claim(rules, w, other, class, offer);
    } else if !w
        .state()
        .players()
        .iter()
        .any(|(id, _)| eligible(rules, w.state(), id, class, offer))
    {
        pool::replace(rules, w, offer, None);
    }
}

pub(crate) fn begin_round(rules: &CompiledRules, w: &mut WorldMut<'_>) {
    initialize(rules, w);
    pool::check_guarantee(rules, w);
    for class in Class::TIMELINE {
        if let Some(offer) = w.state().great_people().offer(class)
            && let Some(actor) = offer.claimant
            && validate(rules, w.state(), actor, Order::Recruit(offer.person)).is_ok()
        {
            apply(rules, w, actor, Order::Recruit(offer.person));
        }
    }
}

pub(crate) fn free_prophet(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) -> bool {
    free_person(rules, w, actor, Class::Prophet)
}
pub(crate) fn free_person(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    class: Class,
) -> bool {
    initialize(rules, w);
    if class == Class::Prophet && !can_earn_class(rules, w.state(), actor, class) {
        return false;
    }
    let Some(offer) = w.state().great_people().offer(class) else {
        return false;
    };
    grant(rules, w, actor, offer, Recruitment::Free)
}

pub(crate) fn apply(rules: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId, order: Order) {
    let person = match order {
        Order::Recruit(id) | Order::Pass(id) | Order::Patronize(id, _) => id,
    };
    let class = person.definition().unwrap().class;
    let offer = w.state().great_people().offer(class).unwrap();
    let p = w.state().players().get(actor).unwrap();
    let balance = p.person_points_at_speed(class, w.state().game_speed()) / 100;
    let spendable = balance - p.free_person_points_at_speed(w.state().game_speed());
    // RecruitPerson and PatronizePerson convert the refund on the
    // final offer price to Q8 before adding it to the point debit.
    let refund_percent = modifiers::sum_i32(
        rules,
        w.state(),
        TargetKind::Player,
        Channel::GreatPersonRefundPercent,
        &EvalContext::for_player(actor),
    )
    .clamp(0, 100);
    let refund_q8 = i64::from(refund_percent) * i64::from(offer.cost) * 256 / 100;
    let debit = |points: i32| (refund_q8 - i64::from(points) * 256) * TICK;
    match order {
        Order::Pass(_) => pass(rules, w, actor, class, offer),
        Order::Recruit(_) => {
            if grant(rules, w, actor, offer, Recruitment::Points) {
                change_precise(rules, w, actor, class, debit(offer.cost));
            }
        }
        Order::Patronize(_, currency) => {
            let missing = offer.cost - balance;
            let payment = i64::from(price(rules, w.state(), actor, currency, missing)) * 100;
            let percent = if offer.cost > 0 {
                (missing.max(0) * 256 / offer.cost * 100 / 256) as u8
            } else {
                0
            };
            let method = match currency {
                Currency::Gold => Recruitment::Gold { percent },
                Currency::Faith => Recruitment::Faith { percent },
            };
            if grant(rules, w, actor, offer, method) {
                change_precise(rules, w, actor, class, debit(spendable));
                let mut p = w.player_mut(actor).unwrap();
                match currency {
                    Currency::Gold => p.change_gold(-payment),
                    Currency::Faith => p.change_faith(-payment),
                }
            }
        }
    }
}

/// XP2 changes the live charge counter when a qualifying wonder changes
/// hands. Losing the last charge does not by itself expend a Great Person.
pub(crate) fn adjust_charges(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    class: Class,
    gained: bool,
) {
    let Some(kind) = r.great_people_units[class as usize] else {
        return;
    };
    for id in w.state().players().get(owner).unwrap().units.clone() {
        if w.state().units().get(id).is_some_and(|u| u.kind == kind) {
            w.edit_unit(id, |u| {
                u.charges = if gained {
                    u.charges.saturating_add(1)
                } else {
                    u.charges.saturating_sub(1)
                }
            });
        }
    }
}

pub(crate) fn transfer_wonders(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: c6_core::CityId,
    recipient: Option<PlayerId>,
) {
    let old = w.state().cities().get(city).unwrap().owner;
    for d in &r.wonders {
        if w.state().wonder_city(d.kind) != Some(city) {
            continue;
        }
        if w.state().board().wonder_pillaged(d.kind) {
            // Transfer signals construction before replaying pillage. Permanent
            // training stays on units already present at acquisition. Recurring
            // charges would attach and immediately detach, for no net change.
            if let Some(new) = recipient
                && r.units
                    .iter()
                    .any(|u| u.wonder_training.is_some_and(|(kind, _)| kind == d.kind))
            {
                crate::economy::wonders::change_existing(r, w, new, d.kind, true);
            }
            continue;
        }
        crate::economy::wonders::change_existing(r, w, old, d.kind, false);
        if let Some(new) = recipient {
            crate::economy::wonders::change_existing(r, w, new, d.kind, true);
        }
    }
}

fn grant(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    offer: Offer,
    method: Recruitment,
) -> bool {
    let person = offer.person;
    let individual = person.definition().unwrap();
    let class = individual.class;
    let Some(kind) = rules.great_people_units[class as usize] else {
        return false;
    };
    let Some(plot) = spawn_plot(rules, world.state(), actor, class) else {
        return false;
    };
    let def = rules.unit(kind);
    let mp = crate::movement::initial_movement(rules, world.state(), actor, def);
    let depleted = !matches!(method, Recruitment::Points);
    // Works are tracked by the global creation list. A writer with two
    // unpublished works still has zero action charges.
    let charges = {
        let extra = rules
            .wonders
            .iter()
            .filter(|d| {
                d.extra_person_charge == Some(class)
                    && world
                        .state()
                        .operating_wonder_city(d.kind)
                        .and_then(|id| world.state().cities().get(id))
                        .is_some_and(|c| c.owner == actor)
            })
            .count();
        individual.action_charges.saturating_add(extra as u8)
    };
    let unit = world.spawn_placed(
        rules,
        Unit {
            id: UnitId::NONE,
            tribe: None,
            owner: actor,
            kind,
            plot,
            hp: Unit::MAX_HP,
            movement: mp,
            movement_start: mp,
            has_moved: false,
            moved_into_zoc: false,
            attacks_remaining: crate::combat::BASE_ATTACKS,
            charges,
            xp: 0,
            level: 0,
            promotions: Default::default(),
            promotion_choices: None,
            formation: Default::default(),
            escort: None,
            fortified_turns: 0,
            embarked: false,
            fuel_penalty: 0,
            standing_order: StandingOrder::None,
            avoid_capture: false,
            acted_this_turn: false,
            eligible_to_heal: false,
            religion: None,
        },
    );
    // Free grants and patronage exhaust movement before initialization
    // listeners. Standard 46, 251704 finishes the new Stonehenge prophet
    // during a builder action, after the owner has refreshed its units.
    if depleted {
        crate::movement::finish_unit_moves(world, unit);
    }
    super::unit_created(rules, world, unit);
    pool::replace(rules, world, offer, Some((actor, unit)));
    // OnGreatPersonCreated runs after the successor draw. Retain the
    // recruited unit type even after this individual has been expended.
    crate::diplomacy::agendas::refresh_advocates(world, actor);
    gossip::notify(world, Gossip::GreatPerson(kind, person), actor, None);
    crate::diplomacy::quests::recruited(rules, world, actor, class);
    super::boosts::recruited(rules, world, actor);
    let recipients: Vec<_> = world
        .state()
        .players()
        .iter()
        .filter_map(|(id, p)| {
            if id == actor || !p.alive {
                return None;
            }
            let mut ctx = EvalContext::for_player(id);
            ctx.great_person = Some(class);
            modifiers::has_flag(
                rules,
                world.state(),
                RuleFlag::ForeignRecruitmentEureka,
                &ctx,
            )
            .then_some(id)
        })
        .collect();
    for id in recipients {
        crate::movement::villages::eurekas(rules, world, id, 1);
    }
    super::ages::record_with_rules(
        rules,
        world,
        actor,
        super::ages::Moment::GreatPerson {
            person,
            plot,
            method,
        },
    );
    let bonus = modifiers::sum_i32(
        rules,
        world.state(),
        TargetKind::Player,
        Channel::GpFavor,
        &EvalContext::for_player(actor),
    );
    if bonus > 0 {
        let bonus = world.state().game_speed().adjust(bonus);
        let mut p = world.player_mut(actor).unwrap();
        p.change_diplomatic_favor(bonus);
    }
    pool::check_guarantee(rules, world);
    true
}
