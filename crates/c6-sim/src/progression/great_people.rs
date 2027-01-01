//! XP2 Great People. Rates use Q8, balances retain sub-cent precision. Offer and patronage prices
//! are whole points or whole units of currency.
pub mod actions;
pub(crate) mod military;
mod pool;
use super::ages::Recruitment;
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::modifiers::Evaluation;
use crate::state::{
    GameState, PlayerKind, Unit, UnitOrders,
    great_people::Offer,
    income::{CENT, TICK},
};
use c6_core::{PlayerId, PlotId, UnitId};
use c6_rules::{
    Channel, GreatPersonClass as Class, RuleFlag, TargetKind, great_people::IndividualId,
};
pub use pool::initialize;
use serde::{Deserialize, Serialize};

/// Activation fires once per action or created work, even when charges remain.
/// The unit's plot determines the receiving city, independently of birthplace.
pub(crate) fn activated(w: &mut WorldMut<'_>, unit: UnitId) {
    super::religion::benefits::activated(w, unit);
    let s = w.state();
    let Some(u) = s.units().get(unit) else { return };
    let Some(city) = s
        .board()
        .city_owner(u.plot)
        .filter(|_| s.board().owner(u.plot) == Some(u.owner))
    else {
        return;
    };
    let amount = Evaluation::for_city(s, city)
        .sum_i32(TargetKind::City, Channel::GreatPersonActivationTiles);
    if amount > 0 {
        crate::economy::borders::acquire(w, city, amount as u32);
    }
}

/// ActivateGreatPerson finishes movement only for a surviving unit.
/// Delayed destruction instead detaches it and refreshes the remaining
/// formation against the allowances in force after the activation.
pub(super) fn finish_activation(w: &mut WorldMut<'_>, unit: UnitId, expended: bool) {
    if expended {
        crate::movement::change_escort(w, unit, None);
        w.delay_unit_death(unit);
    } else {
        crate::movement::finish_unit_moves(w, unit);
    }
}

/// DoReligion samples last turn's earnings before the Great People step.
/// Project earnings join this balance and recruitment refunds do not.
pub(crate) fn unused_faith_q8(s: &GameState, p: &crate::state::Player) -> i64 {
    Class::ALL
        .into_iter()
        .map(|class| {
            let i = class as usize;
            let units = i64::from(p.gp_earned[i]) * CENT + i64::from(p.gp_fractions.earned[i]);
            if units > 0 && !can_earn_class(s, p.id, class) {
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
pub fn settle_great_people(world: &mut WorldMut<'_>, actor: PlayerId) {
    initialize(world);
    let Some(gains) = record_earnings(world, actor) else {
        return;
    };
    for class in Class::TIMELINE {
        let amount = gains[class as usize];
        if amount > 0 {
            change_precise(world, actor, class, i64::from(amount) * TICK);
        }
    }
}

/// Replace last activation's earnings after Faith has been paid.
fn record_earnings(world: &mut WorldMut<'_>, actor: PlayerId) -> Option<[i32; Class::COUNT]> {
    let gains = recurring_points(world.state(), actor)?;
    let p = world.state().players().get(actor)?;
    let mut fractions = p.gp_fractions;
    fractions.earned = gains.map(|v| (v * 25 % 64) as u8);
    let earned = gains.map(|v| v * 25 / 64);
    if p.gp_earned != earned || p.gp_fractions != fractions {
        world.set_great_person_earnings(actor, earned, fractions);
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
pub fn point_accounts(s: &GameState, actor: PlayerId) -> impl Iterator<Item = PointAccount> {
    let gains = recurring_points(s, actor);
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

fn recurring_points(s: &GameState, actor: PlayerId) -> Option<[i32; Class::COUNT]> {
    let rules = s.rules();
    let p = s.players().get(actor)?;
    if !p.alive || p.kind != PlayerKind::Major {
        return None;
    }
    // CalculatePointsPerTurn accumulates local sources in Q8. Effects
    // attached to qualifying cities can instead grant player-wide points.
    let mut gains = [0i32; Class::COUNT];
    let ally = s.ally_at_level(actor, c6_rules::Alliance::Cultural, 2);
    let divine_spark = p.pantheon == Some(c6_core::BeliefId::DivineSpark);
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
        let ctx = Evaluation::for_city(s, cid);
        for m in ctx.city_sources(Channel::GreatPersonFlat) {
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
            if p.leader == Some(c6_rules::Leader::Peter) {
                let building = &rules.buildings[bi];
                match building.kind {
                    c6_core::BuildingKind::Shrine => gains[Class::Writer as usize] += 256,
                    c6_core::BuildingKind::Temple => gains[Class::Artist as usize] += 256,
                    _ if building.worship => gains[Class::Musician as usize] += 256,
                    _ => {}
                }
            }
            if p.leader == Some(c6_rules::Leader::Kristina) {
                match rules.buildings[bi].kind {
                    c6_core::BuildingKind::University => gains[Class::Scientist as usize] += 256,
                    c6_core::BuildingKind::Factory => gains[Class::Engineer as usize] += 256,
                    _ => {}
                }
            }
            for &(class, amount) in &rules.buildings[bi].person_points {
                local[class as usize] += i32::from(amount);
            }
        }
        let [scientists, engineers] = c.scottish_enlightenment;
        if scientists != 0 || engineers != 0 {
            let net = crate::economy::city_net_amenities(s, cid);
            let ticks = 256 * (i32::from(net >= 3) + i32::from(net >= 5));
            gains[Class::Scientist as usize] += ticks * i32::from(scientists);
            gains[Class::Engineer as usize] += ticks * i32::from(engineers);
        }
        // A level-two cultural alliance pays once per district point
        // source, regardless of how many routes lead to that ally.
        let allied = ally.is_some_and(|partner| {
            s.derived().trade.at(cid).iter().any(|&id| {
                s.trade_routes().get(id).is_some_and(|r| {
                    r.origin == cid
                        && s.cities()
                            .get(r.destination)
                            .is_some_and(|dest| dest.owner == partner)
                })
            })
        });
        for &did in &c.districts {
            if let Some(d) = s.districts().get(did)
                && d.completed
                && !d.pillaged
            {
                if p.leader == Some(c6_rules::Leader::BasilII)
                    && d.kind == c6_core::DistrictKind::HolySite
                {
                    local[Class::Prophet as usize] += 1;
                }
                for &(class, points) in &rules.district(d.kind).person_points {
                    local[class as usize] += i32::from(points)
                        + i32::from(allied)
                        + i32::from(divine_spark && class == Class::Prophet);
                }
            }
        }
        // Only the empire multiplier varies by class.
        let pct = ctx.sum_i32(TargetKind::City, Channel::GreatPersonPointsPercent);
        for class in Class::ALL {
            let base = local[class as usize];
            if base > 0 {
                gains[class as usize] += base * 256 * (100 + pct).max(0) / 100;
            }
        }
    }
    for class in Class::ALL {
        let mut ctx = crate::modifiers::Evaluation::for_player(s, actor);
        ctx.great_person = Some(class);
        gains[class as usize] += 256
            * ctx.sum_i32(
                c6_rules::TargetKind::Player,
                c6_rules::Channel::GreatPersonFlat,
            );
        let base = &mut gains[class as usize];
        if *base > 0 {
            if ctx.has_flag(RuleFlag::DisablePersonPoints) {
                *base = 0;
            } else {
                let pct = ctx.sum_i32(TargetKind::Player, Channel::GreatPersonPointsPercent);
                // The empire rate is quantized before multiplication.
                *base += *base * (pct.max(0) * 256 / 100) / 256;
            }
        }
    }
    Some(gains)
}

pub(crate) fn project_points(w: &mut WorldMut<'_>, actor: PlayerId, class: Class, points: i32) {
    let mut ctx = Evaluation::for_player(w.state(), actor);
    ctx.great_person = Some(class);
    if ctx.has_flag(RuleFlag::DisablePersonPoints) {
        return;
    }
    w.add_great_person_earned(actor, class, points);
    change_precise(w, actor, class, i64::from(points) * CENT);
}

pub use crate::economy::Currency;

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

fn spawn_plot(s: &GameState, actor: PlayerId, class: Class) -> Option<PlotId> {
    let rules = s.rules();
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
        // GetBestSpawnLocation tests the plot's domain mask. A submerged
        // lot retains its land domain until reacquired (Windows 52, 2005794).
        if (!s.board().terrain(d.plot).is_water()
            || s.board().submerged_land_domain.contains(d.plot.index()))
            && !crate::movement::infrastructure::dual_domain(s, d.plot)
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

pub(crate) fn can_earn_class(s: &GameState, actor: PlayerId, class: Class) -> bool {
    let rules = s.rules();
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
    let mut ctx = Evaluation::for_player(s, actor);
    ctx.great_person = Some(class);
    !ctx.has_flag(RuleFlag::ExcludeGreatPerson)
}

pub(crate) fn can_earn_here(s: &GameState, actor: PlayerId, class: Class) -> bool {
    can_earn_class(s, actor, class) && spawn_plot(s, actor, class).is_some()
}

fn eligible(s: &GameState, actor: PlayerId, class: Class, offer: Offer) -> bool {
    offer.claimant.is_none_or(|id| id == actor)
        && !s.great_people().rejections.contains(&(offer.person, actor))
        && can_earn_here(s, actor, class)
}

fn price(s: &GameState, actor: PlayerId, currency: Currency, missing: i32) -> i32 {
    match currency {
        Currency::Gold => 200 + 15 * missing.max(0),
        Currency::Faith => {
            let base = 150 + 10 * missing.max(0);
            let discount = Evaluation::for_player(s, actor)
                .sum_i32(TargetKind::Player, Channel::FaithPatronageDiscount)
                .max(0);
            (base - base * (discount * 256 / 100) / 256).max(1)
        }
    }
}

pub fn quote(s: &GameState, actor: PlayerId, class: Class) -> Option<Choice> {
    let offer = s.great_people().offer(class)?;
    let allowed = eligible(s, actor, class, offer);
    let points = s
        .players()
        .get(actor)?
        .person_points_at_speed(class, s.game_speed())
        / 100;
    let claimed_by_you = offer.claimant == Some(actor);
    let patronage = |currency| {
        (allowed && !claimed_by_you).then(|| price(s, actor, currency, offer.cost - points))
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
}

impl Order {
    fn person(self) -> IndividualId {
        match self {
            Self::Recruit(id) | Self::Pass(id) | Self::Patronize(id, _) => id,
        }
    }

    /// Whole points for recruitment and passing, whole currency for patronage.
    pub fn cost(self, s: &GameState, actor: PlayerId) -> Result<i32, &'static str> {
        let person = self.person();
        let unavailable = "individual no longer available";
        let class = person.definition().ok_or(unavailable)?.class;
        let choice = quote(s, actor, class)
            .filter(|c| c.person == person)
            .ok_or(unavailable)?;
        let player = s.players().get(actor).unwrap();
        match self {
            Self::Recruit(_) => choice.can_recruit.then_some(choice.points_cost),
            Self::Pass(_) => choice.pass_cost,
            Self::Patronize(_, Currency::Gold) => choice
                .gold_cost
                .filter(|&n| i64::from(n) * 100 <= player.gold),
            Self::Patronize(_, Currency::Faith) => choice
                .faith_cost
                .filter(|&n| i64::from(n) * 100 <= player.faith),
        }
        .ok_or("Great Person unavailable or insufficient balance")
    }
}

fn highest(s: &GameState, class: Class, offer: Offer) -> Option<PlayerId> {
    s.players()
        .iter()
        .filter(|(id, p)| {
            p.person_points_at_speed(class, s.game_speed()) / 100 >= offer.cost
                && eligible(s, *id, class, offer)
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

fn claim(w: &mut WorldMut<'_>, actor: PlayerId, class: Class, offer: Offer) {
    w.claim_great_person_offer(class, actor);
    if w.state()
        .players()
        .get(actor)
        .unwrap()
        .human_difficulty
        .is_none()
    {
        recruit(w, actor, offer, Recruitment::Points, offer.cost);
    }
}

pub(crate) fn change_points(w: &mut WorldMut<'_>, actor: PlayerId, class: Class, delta: i32) {
    change_precise(w, actor, class, i64::from(delta) * 64)
}

fn change_precise(w: &mut WorldMut<'_>, actor: PlayerId, class: Class, delta: i64) {
    initialize(w);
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
        && highest(w.state(), class, offer) == Some(actor)
    {
        claim(w, actor, class, offer);
    }
}

fn pass(w: &mut WorldMut<'_>, actor: PlayerId, class: Class, fee: i32) {
    let offer = w.reject_great_person(class, actor, fee);
    if let Some(other) = highest(w.state(), class, offer) {
        claim(w, other, class, offer);
    } else if !w
        .state()
        .players()
        .iter()
        .any(|(id, _)| eligible(w.state(), id, class, offer))
    {
        pool::replace(w, offer, None);
    }
}

pub(crate) fn begin_round(w: &mut WorldMut<'_>) {
    initialize(w);
    pool::check_guarantee(w);
    for class in Class::TIMELINE {
        if let Some(offer) = w.state().great_people().offer(class)
            && let Some(actor) = offer.claimant
            && quote(w.state(), actor, class).is_some_and(|c| c.can_recruit)
        {
            recruit(w, actor, offer, Recruitment::Points, offer.cost);
        }
    }
}

pub(crate) fn comandante(w: &mut WorldMut<'_>, actor: PlayerId) {
    if let Some(offer) = pool::draw(w, Class::Comandante, c6_rules::Era::Ancient, Some(actor)) {
        grant(w, actor, offer, Recruitment::Free);
    }
}

pub(crate) fn free_prophet(w: &mut WorldMut<'_>, actor: PlayerId) -> bool {
    free_person(w, actor, Class::Prophet)
}
pub(crate) fn free_person(w: &mut WorldMut<'_>, actor: PlayerId, class: Class) -> bool {
    initialize(w);
    if class == Class::Prophet && !can_earn_class(w.state(), actor, class) {
        return false;
    }
    let Some(offer) = w.state().great_people().offer(class) else {
        return false;
    };
    grant(w, actor, offer, Recruitment::Free)
}

impl Order {
    pub(crate) fn apply(self, w: &mut WorldMut<'_>, actor: PlayerId, cost: i32) {
        let class = self.person().definition().unwrap().class;
        let offer = w.state().great_people().offer(class).unwrap();
        match self {
            Order::Pass(_) => pass(w, actor, class, cost),
            Order::Recruit(_) => {
                recruit(w, actor, offer, Recruitment::Points, cost);
            }
            Order::Patronize(_, currency) => {
                let p = w.state().players().get(actor).unwrap();
                let points = p.person_points_at_speed(class, w.state().game_speed()) / 100;
                let missing = (offer.cost - points).max(0);
                let percent = if offer.cost > 0 {
                    (missing * 256 / offer.cost * 100 / 256) as u8
                } else {
                    0
                };
                let method = match currency {
                    Currency::Gold => Recruitment::Gold { percent },
                    Currency::Faith => Recruitment::Faith { percent },
                };
                let spent = points - p.free_person_points_at_speed(w.state().game_speed());
                if recruit(w, actor, offer, method, spent) {
                    let payment = i64::from(cost) * 100;
                    w.spend_currency(actor, currency, payment)
                }
            }
        }
    }
}
fn recruit(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    offer: Offer,
    method: Recruitment,
    spent: i32,
) -> bool {
    if !grant(w, actor, offer, method) {
        return false;
    }
    // RecruitPerson and PatronizePerson convert the refund on the
    // final offer price to Q8 before adding it to the point debit.
    let refund_percent = Evaluation::for_player(w.state(), actor)
        .sum_i32(TargetKind::Player, Channel::GreatPersonRefundPercent)
        .clamp(0, 100);
    let refund_q8 = i64::from(refund_percent) * i64::from(offer.cost) * 256 / 100;
    let class = offer.person.definition().unwrap().class;
    change_precise(w, actor, class, (refund_q8 - i64::from(spent) * 256) * TICK);
    true
}

/// XP2 changes the live charge counter when a qualifying wonder changes
/// hands. Losing the last charge does not by itself expend a Great Person.
pub(crate) fn adjust_charges(w: &mut WorldMut<'_>, owner: PlayerId, class: Class, gained: bool) {
    let Some(kind) = w.rules().great_people_units[class as usize] else {
        return;
    };
    for id in w.state().players().get(owner).unwrap().units.clone() {
        if w.state().units().get(id).is_some_and(|u| u.kind == kind) {
            w.set_unit_charges(
                id,
                if gained {
                    w.unit(id).charges.saturating_add(1)
                } else {
                    w.unit(id).charges.saturating_sub(1)
                },
            );
        }
    }
}

pub(crate) fn transfer_wonders(
    w: &mut WorldMut<'_>,
    city: c6_core::CityId,
    recipient: Option<PlayerId>,
) {
    let r = w.rules();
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
                crate::economy::wonders::change_existing(w, new, d.kind, true);
            }
            continue;
        }
        crate::economy::wonders::change_existing(w, old, d.kind, false);
        if let Some(new) = recipient {
            crate::economy::wonders::change_existing(w, new, d.kind, true);
        }
    }
}

fn grant(world: &mut WorldMut<'_>, actor: PlayerId, offer: Offer, method: Recruitment) -> bool {
    let rules = world.rules();
    let person = offer.person;
    let individual = person.definition().unwrap();
    let class = individual.class;
    let Some(kind) = rules.great_people_units[class as usize] else {
        return false;
    };
    let Some(plot) = spawn_plot(world.state(), actor, class) else {
        return false;
    };
    let def = rules.unit(kind);
    let mp = crate::movement::initial_movement(world.state(), actor, def);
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
    let unit = world.spawn_unit(Unit {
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
        last_trade_partner: c6_core::PlayerId::NONE,
        promotion_choices: None,
        formation: Default::default(),
        escort: None,
        fortified_turns: 0,
        embarked: false,
        fuel_penalty: 0,
        orders: UnitOrders::IDLE,
        acted_this_turn: false,
        eligible_to_heal: false,
        religion: None,
    });
    // Control::Manager::OnUnitCreated processes a computer player's
    // new recruit during its own activation, before placement. A later
    // unit refresh can still restore moves for an opening claim.
    if matches!(method, Recruitment::Gold { .. } | Recruitment::Faith { .. })
        || world.state().active_player() == actor
            && world
                .players()
                .get(actor)
                .unwrap()
                .computer_difficulty()
                .is_some()
    {
        crate::movement::finish_unit_moves(world, unit);
    }
    super::unit_created(world, unit);
    pool::replace(world, offer, Some((actor, unit)));
    // OnGreatPersonCreated runs after the successor draw. Retain the
    // recruited unit type even after this individual has been expended.
    crate::diplomacy::agendas::Comparison::GreatPeople.changed(world, actor);
    gossip::notify(world, Gossip::GreatPerson(kind, person), actor, None);
    crate::diplomacy::quests::recruited(world, actor, class);
    super::boosts::recruited(world, actor);
    let recipients: Vec<_> = world
        .state()
        .players()
        .iter()
        .filter_map(|(id, p)| {
            if id == actor || !p.alive {
                return None;
            }
            let mut ctx = Evaluation::for_player(world.state(), id);
            ctx.great_person = Some(class);
            ctx.has_flag(RuleFlag::ForeignRecruitmentEureka)
                .then_some(id)
        })
        .collect();
    for id in recipients {
        crate::movement::villages::eurekas(world, id, 1);
    }
    // OnGreatPersonCreated records only classes available in the
    // timeline. The dedication counts every earned Great Person.
    if class != Class::Comandante {
        super::ages::record(
            world,
            actor,
            super::ages::Moment::GreatPerson {
                person,
                plot,
                method,
            },
        );
    }
    super::ages::quests::award(world, actor, crate::state::EraQuest::GreatPerson);
    let bonus =
        Evaluation::for_player(world.state(), actor).sum_i32(TargetKind::Player, Channel::GpFavor);
    if bonus > 0 {
        let bonus = world.state().game_speed().adjust(bonus);
        world.change_diplomatic_favor(actor, bonus);
    }
    pool::check_guarantee(world);
    true
}
