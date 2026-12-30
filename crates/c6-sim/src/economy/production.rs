//! Production accounting for turn yields, chops and harvests.
use crate::WorldMut;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::modifiers::{self, EvalContext};
use crate::state::{City, GameState, ProductionItem};
use c6_core::{CityId, EntityId, PlotId};
use c6_rules::{Channel, CompiledRules};

use c6_core::{Precise, Q8};
const ONE: i64 = Q8::ONE;

/// XP2 GetProgress excludes overflow and reports the entire building
/// account, including the initial credit seeded when a building is pillaged.
pub fn building_progress_q8(
    r: &CompiledRules,
    s: &GameState,
    city: &City,
    kind: c6_core::BuildingKind,
) -> i64 {
    let build = ProductionItem::Building(kind);
    let (item, credit) = if city.pillaged_buildings.contains(kind.index()) {
        let repair = ProductionItem::RepairBuilding(kind);
        let cost = |item| super::city_production_cost_hundredths(r, s, city, item);
        (repair, cost(build) - cost(repair))
    } else {
        (build, 0)
    };
    let paid = city
        .queue
        .iter()
        .chain(&city.suspended)
        .find(|o| o.item == item && o.has_balance())
        .map_or(0, |o| Precise::from_parts(o.progress, o.fraction).0);
    Precise(Precise::from_hundredths(credit).0 + paid)
        .trunc_q8()
        .0
}

// ComputeCostEscalation truncates the target before interpolation. The
// technology/civic progression model is shared by project prices and points.
pub(super) fn scaled_value(base: i32, percent: u16, progress: i32) -> i32 {
    let target = base * i32::from(percent) / 100;
    base + (target - base) * progress / 100
}

pub(super) fn award_points(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: c6_core::PlayerId,
    activity: &c6_rules::DistrictActivity,
    settlement: crate::progression::great_people::Settlement,
) {
    let progress = super::actions::progress_percent(rules, w.state(), owner) as i32;
    for &(class, base) in &activity.points {
        let points = scaled_value(i32::from(base), activity.points_target_percent, progress);
        crate::progression::great_people::project_points(
            rules,
            w,
            owner,
            class,
            points * 100,
            settlement,
        );
    }
}

/// The production bonus for a specific building also applies to a
/// conversion project that creates it. District-wide bonuses do not.
fn building_factor(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    kind: c6_core::BuildingKind,
) -> i64 {
    let mut ctx = EvalContext::for_city(city.owner, city.id);
    ctx.city.production = Some(ProductionItem::Building(kind));
    ONE + i64::from(modifiers::production_bonus_q8(
        rules,
        state,
        Channel::BuildingProductionPercent,
        &ctx,
    )) + ONE * super::congress::plant_percent(state, kind) / 100
}

fn zoning_plot(state: &GameState, item: ProductionItem) -> Option<PlotId> {
    match item {
        ProductionItem::District { plot, .. } => plot.into_option(),
        ProductionItem::RepairDistrict(id) => state.districts().get(id).map(|d| d.plot),
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Calculation {
    TurnsLeft { rate: i64, extra: i64 },
    Invest,
}

// Update*Progress computes a single Q8 multiplier before applying it
// to the credit. GetTurnsLeft instead scales the yield at every step.
fn production_scale(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    item: ProductionItem,
    calculation: Calculation,
) -> i64 {
    let mut ctx = EvalContext::for_city(city.owner, city.id);
    ctx.city.production = Some(item);
    ctx.unit.target = item.unit();
    let factor =
        |channel| ONE + i64::from(modifiers::production_bonus_q8(rules, state, channel, &ctx));
    let mut scale = ONE;
    let channel = match item {
        ProductionItem::Unit(_) | ProductionItem::Formation { .. } => {
            Channel::UnitProductionPercent
        }
        // Across-river, non-wonder, individual building, and district-wide
        // bonuses each multiply (and truncate) in sequence.
        ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) => {
            let river = city
                .construction_plot(k)
                .filter(|&p| state.board().crosses_river(city.plot, p))
                .map_or(ONE, |_| {
                    factor(Channel::RiverCrossingBuildingProductionPercent).max(ONE)
                });
            let general = factor(Channel::NonWonderProductionPercent);
            let building = building_factor(rules, state, city, k);
            let district = 100 + super::congress::production_percent(rules, state, item);
            return match calculation {
                Calculation::Invest => river * general / ONE * building / ONE * district / 100,
                Calculation::TurnsLeft { rate, extra } => {
                    rate * (building + extra) / ONE * district / 100 * river / ONE * general / ONE
                }
            }
            .max(0);
        }

        ProductionItem::District { .. } | ProductionItem::RepairDistrict(_) => {
            Channel::DistrictProductionPercent
        }
        ProductionItem::Wonder { .. } => Channel::WonderProductionPercent,
        ProductionItem::Project(k) => {
            scale += i64::from(city.project_rounding.all);
            // Public Works, Space Station rewards and ordinary project
            // modifiers all change the same BuildQueue multiplier.
            scale += ONE * super::congress::production_percent(rules, state, item) / 100;
            if rules.project(k).space.is_some() {
                scale += i64::from(city.project_rounding.space);
                if let Some(p) = state.players().get(city.owner) {
                    // Each 20% increment contributes 51 Q8 units, including
                    // the two increments in a top-tier (40%) award.
                    scale += 51 * i64::from(p.competition_rewards.space_production) / 20;
                }
                scale += i64::from(modifiers::production_bonus_q8(
                    rules,
                    state,
                    Channel::SpaceProductionPercent,
                    &ctx,
                ));
            }
            Channel::ProjectProductionPercent
        }
    };
    // AdjustWonderEraProduction changes each matching building's own
    // multiplier. General and riverside wonder bonuses have independent
    // accumulators in BuildQueue, even when all three affect this item.
    let mut building = if let ProductionItem::Wonder { kind, .. } = item {
        ONE + i64::from(city.construction_rounding.wonders[rules.wonder(kind).era as usize])
    } else {
        ONE
    };
    let mut riverside = ONE;
    if channel == Channel::WonderProductionPercent {
        use c6_rules::{ModifierOp, Predicate, TargetKind};
        // Heartbeat of Steam combines its era range with a Golden Age
        // requirement. The requirement gates the same per-building effect.
        fn era_bonus(predicate: &Predicate) -> bool {
            match predicate {
                Predicate::WonderEraAtMost(_) | Predicate::WonderEraBetween(..) => true,
                Predicate::All(rows) => rows.iter().any(era_bonus),
                _ => false,
            }
        }
        for m in modifiers::matching_modifiers(rules, state, TargetKind::City, channel, &ctx) {
            let ModifierOp::AddPercent(pct) = m.def.op else {
                continue;
            };
            let slot = match m.def.predicate {
                ref predicate if era_bonus(predicate) => &mut building,
                Predicate::ProducingNearRiver => &mut riverside,
                _ => &mut scale,
            };
            *slot += (i64::from(pct) * ONE).div_euclid(100);
        }
    } else {
        scale = (scale + factor(channel) - ONE).max(0);
    }
    // XP2 applies the government's flat production bonus as a separate
    // factor on investment only. GetTurnsLeft uses the city's modifiers.
    let government =
        if calculation == Calculation::Invest && !matches!(item, ProductionItem::Project(_)) {
            let pct = modifiers::sum_i32(rules, state, c6_rules::TargetKind::Player, channel, &ctx);
            ONE + i64::from(pct) * ONE / 100
        } else {
            ONE
        };
    let district_plot = zoning_plot(state, item);
    let plot = match item {
        ProductionItem::Wonder { kind, .. } if state.board().wonder_pillaged(kind) => {
            state.board().wonder_repair_plot(kind)
        }
        ProductionItem::Wonder { kind, plot } if !state.board().wonder_pillaged(kind) => Some(plot),
        _ => district_plot,
    };
    let mut adjacent = ONE;
    // Only an actual construction plot supplies a natural wonder
    // adjacency. The optional preview plot is used for river crossings.
    if let Some(plot) = plot.filter(|&p| {
        calculation == Calculation::Invest
            || match item {
                ProductionItem::Wonder { kind, .. } => state
                    .board()
                    .wonder_site(p)
                    .is_some_and(|site| site.city == city.id && site.kind == kind),
                ProductionItem::District { kind, .. } => state
                    .board()
                    .district(p)
                    .and_then(|id| state.districts().get(id))
                    .is_some_and(|d| d.city == city.id && d.kind == kind),
                _ => true,
            }
    }) {
        let b = state.board();
        for site in b
            .geometry()
            .neighbors_raw(plot)
            .into_iter()
            .filter_map(PlotId::into_option)
            .filter_map(|p| b.landmark(p))
        {
            adjacent = adjacent * (ONE + i64::from(site.construction_percent) * ONE / 100) / ONE;
        }
    }
    let river = if district_plot.is_some_and(|p| state.board().crosses_river(city.plot, p)) {
        factor(Channel::RiverCrossingDistrictProductionPercent).max(ONE)
    } else {
        ONE
    };
    // BuildQueue::GetProjectProductionMultiplier multiplies a conversion
    // project's own Q8 bonus by the resulting building's multiplier.
    if let ProductionItem::Project(k) = item
        && let Some(c6_rules::PlantProject::Convert { create, .. }) = rules.project(k).plant
    {
        scale = scale * building_factor(rules, state, city, create) / ONE;
    }
    match calculation {
        Calculation::Invest if matches!(item, ProductionItem::Wonder { .. }) => {
            scale * riverside / ONE * adjacent / ONE * (government * building / ONE) / ONE
        }
        Calculation::Invest => scale * government / ONE * adjacent / ONE * river / ONE,
        Calculation::TurnsLeft { rate, extra } => match item {
            ProductionItem::Unit(_) | ProductionItem::Formation { .. } => {
                rate * (scale + extra) / ONE
            }
            ProductionItem::Wonder { .. } => {
                rate * (building + extra) / ONE * scale / ONE * riverside / ONE * adjacent / ONE
            }
            ProductionItem::Project(_) => rate * scale / ONE * (ONE + extra) / ONE,
            // GetTurnsLeft(district) treats a nonzero extra modifier
            // as a factor after the district multiplier. Zero skips it.
            ProductionItem::District { .. } | ProductionItem::RepairDistrict(_) => {
                let base = rate * adjacent / ONE * river / ONE * scale / ONE;
                if extra == 0 { base } else { base * extra / ONE }
            }
            ProductionItem::Building(_) | ProductionItem::RepairBuilding(_) => unreachable!(),
        },
    }
}

/// BuildQueue::GetTurnsLeft shares the unit/rank account, district site
/// investment and city modifiers with the actual queue. Overflow
/// is credit already earned, so it does not increase the nominal rate.
pub fn production_turns(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    item: ProductionItem,
    production_hundredths: i32,
) -> Option<i32> {
    production_turns_with_bonus(rules, state, city, item, production_hundredths, 0)
}

/// For districts a nonzero preview percentage is the entire factor
/// (150 means 1.5x). Other orders take an additive bonus. Neither
/// operation scales existing investment or overflow.
pub fn production_turns_with_bonus(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    item: ProductionItem,
    production_hundredths: i32,
    bonus_percent: u8,
) -> Option<i32> {
    production_turns_q8(
        rules,
        state,
        city,
        item,
        Precise::from_hundredths(production_hundredths).trunc_q8().0,
        bonus_percent,
    )
}

/// Preview the city rate without first rounding it to display hundredths.
pub fn forecast_turns(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    item: ProductionItem,
    bonus_percent: u8,
) -> Option<i32> {
    let output = super::yields::forecast_output(rules, state, city.id, item);
    production_turns_q8(
        rules,
        state,
        city,
        item,
        output.production_q8,
        bonus_percent,
    )
}

/// The budget pass already has the exact production rate for cities
/// without production-kind bonuses.
pub fn production_turns_q8(
    rules: &CompiledRules,
    state: &GameState,
    city: &City,
    item: ProductionItem,
    production_q8: i64,
    bonus_percent: u8,
) -> Option<i32> {
    let item = super::zoning::forecast_site(rules, state, city, item);
    let rate = production_scale(
        rules,
        state,
        city,
        item,
        Calculation::TurnsLeft {
            rate: production_q8,
            extra: i64::from(bonus_percent) * ONE / 100,
        },
    );
    if rate <= 0 {
        return None;
    }
    let invested =
        if let Some((progress, fraction)) = super::zoning::forecast(rules, state, city, item) {
            Precise::from_parts(progress, fraction).0
        } else {
            city.queue
                .iter()
                .chain(&city.suspended)
                .find(|q| q.item.shares_progress(item) && q.has_balance())
                .map(|q| Precise::from_parts(q.progress, q.fraction).0)
                .or_else(|| {
                    let site = match item {
                        ProductionItem::District { kind, plot } => {
                            let site = state
                                .districts()
                                .get(state.board().district(plot.into_option()?)?)?;
                            if site.kind != kind {
                                return None;
                            }
                            site
                        }
                        ProductionItem::RepairDistrict(id) => state.districts().get(id)?,
                        _ => return None,
                    };
                    (site.city == city.id).then(|| {
                        Precise::from_parts(site.suspended_progress, site.suspended_fraction).0
                    })
                })
                .unwrap_or(0)
        };
    let cost = super::city_production_cost_hundredths(rules, state, city, item);
    let done =
        Precise(invested + Precise::from_parts(city.production_overflow, city.overflow_fraction).0)
            .trunc_q8()
            .0;
    let left = Precise::from_hundredths(cost).trunc_q8().0 - done;
    // Utilities::ComputeTurnsLeft always needs one turn to finish an order.
    Some(((left.max(1) + rate - 1) / rate).min(i64::from(i32::MAX)) as i32)
}

/// The owner projection may fund one specific power order. It never
/// resolves random annexations or the leader's random wonder boosts.
#[derive(Clone, Copy)]
pub(super) enum CityTurn {
    Live,
    Forecast { funded: Option<ProductionItem> },
}

pub(super) enum Credit<'a> {
    Yield(i32),
    /// GrantProductionInCity supplies whole production without overflow.
    Grant(i32),
    /// DoBuilds caps overflow at the city yield without production-kind effects.
    Turn {
        turn: CityTurn,
        production_q8: i64,
        overflow_cap_q8: i64,
        receipt: &'a mut Option<crate::GameEvent>,
    },
    /// DistrictProduction uses a fixed-point fraction of the locked cost
    /// and explicitly limits new overflow to zero.
    Charge {
        cost: i32,
        percent: i32,
    },
}

pub(super) struct Completion {
    pub item: ProductionItem,
    district_overflow: Option<(i32, u8)>,
}

impl Completion {
    /// CheckIfDistrictFinished pops the zoning order after PostCreateDistrict
    /// or the repair. AddProgress then publishes overflow before the next front.
    pub fn pop_district(self, w: &mut WorldMut<'_>, city: CityId) {
        if let Some(overflow) = self.district_overflow {
            let previous = crate::state::PreviousProduction::from_item(w.state(), self.item);
            w.edit_city(city, |c| {
                c.queue.remove(0);
                c.previous_production = previous;
                (c.production_overflow, c.overflow_fraction) = overflow;
            });
        }
    }
}

/// AddProgress applies item bonuses to the current credit plus any previous
/// overflow. Only this credit, before item bonuses, can overflow again.
pub(super) fn invest(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: CityId,
    gain: Credit<'_>,
) -> Option<Completion> {
    use super::successors::{Progress, update_front};
    let replacement = match update_front(rules, w, id) {
        Progress::Normal => None,
        Progress::Upgrade(target) => Some(target),
        Progress::NoCredit => {
            w.edit_city(id, |c| {
                c.production_overflow = 0;
                c.overflow_fraction = 0;
            });
            return None;
        }
    };
    let state = w.state();
    let city = state.cities().get(id)?;
    let (incoming, overflow) = match gain {
        Credit::Turn {
            production_q8,
            overflow_cap_q8,
            ..
        } => (
            Q8(production_q8.max(0)).precise().0,
            Q8(overflow_cap_q8.max(0)).precise().0,
        ),
        Credit::Grant(amount) => (Q8(i64::from(amount.max(0)) * ONE).precise().0, 0),
        Credit::Yield(cents) => {
            let value = Precise::from_hundredths(cents.max(0)).0;
            (value, value)
        }
        Credit::Charge { cost, percent } => (
            Q8(i64::from(cost) * ONE * i64::from(percent) / 100)
                .precise()
                .0,
            0,
        ),
    };
    let available =
        incoming + Precise::from_parts(city.production_overflow, city.overflow_fraction).0;
    let Some(order) = city.active_order() else {
        if overflow > 0 {
            w.edit_city(id, |c| {
                (c.production_overflow, c.overflow_fraction) = Precise(
                    Precise::from_parts(c.production_overflow, c.overflow_fraction).0 + overflow,
                )
                .clamped_parts(0)
            });
        }
        return None;
    };
    let old_price = order.cost;
    let order = replacement.as_ref().unwrap_or(order);
    let item = order.item;
    let repair =
        matches!(item, ProductionItem::Project(k) if rules.project(k).repair_outer_defenses);
    let variable = repair
        || match item {
            ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) => {
                rules.building(k).blocks_coastal_flooding
            }
            ProductionItem::Project(k) => rules.project(k).progress_target_percent.is_some(),
            ProductionItem::Unit(k) => {
                rules.unit(k).cost_progression != 0
                    || rules.unit(k).progress_target_percent.is_some()
            }
            ProductionItem::Formation { .. } => true,
            _ => false,
        };
    let cost = if variable {
        super::city_production_cost_hundredths(rules, state, city, item)
    } else {
        order.cost
    };
    let scale = production_scale(rules, state, city, item, Calculation::Invest);
    let credit = if scale == ONE {
        available
    } else {
        Q8(Precise(available).trunc_q8().0 * scale / ONE)
            .precise()
            .0
    };
    let conversion = project_conversion(rules, city, available, cost);
    let progress = Precise::from_parts(order.progress, order.fraction).0;
    let owner = city.owner;
    // UpdateDistrictProgress pops an occupied zoning order, but the
    // current credit still enters that district's progress account.
    let district_plot = zoning_plot(state, item);
    if district_plot.is_some_and(|plot| super::wonder_sites::occupied(rules, state, owner, plot)) {
        pause_after_credit(rules, w, id, *order, progress + credit);
        return None;
    }
    let funded = match gain {
        Credit::Turn {
            turn: CityTurn::Forecast { funded },
            ..
        } => funded,
        _ => None,
    };
    if let Credit::Turn {
        turn: CityTurn::Live,
        receipt,
        ..
    } = gain
    {
        *receipt = Some(crate::GameEvent::ProductionCredited {
            city: id,
            item,
            added: credit,
            progress: progress + credit,
            cost_hundredths: cost,
        });
    }
    // XP2 charges ordinary orders before adding production. A zero
    // credit leaves them uninvested and chargeable again. The replacement
    // path instead tests the new unit's carryover after adding this credit.
    let front = if let Some(mut target) = replacement {
        // UpdateUnitProgress assigns the entire carryover to the new
        // type and subtracts that same amount from the old account.
        let mut source = *city.active_order().unwrap();
        (source.progress, source.fraction) = Precise(-credit).clamped_parts(i32::MIN);
        (target.progress, target.fraction) = Precise(progress + credit).clamped_parts(i32::MIN);
        super::successors::upgrade(rules, w, id, source, target)
    } else {
        Some(*order)
    };
    let charge = if replacement.is_some() {
        progress + credit > 0
    } else {
        progress <= 0
    };
    if charge {
        super::stockpile::spend(
            rules,
            w,
            owner,
            id,
            item,
            super::stockpile::Funding::FirstCredit,
        );
        // Only a first investment starts a MaxPlayerInstances project.
        if let ProductionItem::Project(kind) = item
            && rules.project(kind).once_per_player
        {
            gossip::notify(w, Gossip::Project(kind), owner, None);
        }
    }
    let Some(front) = front else {
        w.edit_city(id, |c| {
            c.production_overflow = 0;
            c.overflow_fraction = 0;
        });
        return None;
    };
    let item = front.item;
    let cost = if replacement.is_some() {
        front.cost
    } else {
        cost
    };
    let remaining = (Precise::from_hundredths(cost).0 - progress).max(0);
    let completed = if repair {
        super::defenses::repair(w, id, Precise(progress + credit).trunc_q8().0)
    } else {
        credit >= remaining || funded == Some(item)
    };
    if completed && matches!(item, ProductionItem::Project(_)) {
        // CheckIfProjectFinished clears the project account before
        // JustPopFront, so the major's removal release applies again.
        super::stockpile::release(rules, w, id, item);
    }
    let cost = if repair && !completed {
        super::defenses::cost(w.state(), w.state().cities().get(id).unwrap())
    } else {
        cost
    };
    // The queue records the finished definition even if a queued successor
    // immediately starts. Direct purchases bypass this production step.
    let zoning = district_plot.is_some();
    let previous = (completed && !zoning)
        .then(|| crate::state::PreviousProduction::from_item(w.state(), item));
    let carry = if completed {
        let required = replacement.map_or(remaining, |_| {
            (Precise::from_hundredths(old_price).0 - progress).max(0)
        });
        Precise(overflow.min(incoming) - required).clamped_parts(0)
    } else {
        (0, 0)
    };
    // Repair credits are converted to HP immediately, including
    // fractional production. Unspent sub-HP ticks do not carry forward.
    w.edit_city(id, |c| {
        if let Some((kind, amount)) = conversion {
            let slot = &mut c.project_yields_q8[kind as usize];
            *slot = slot.saturating_add(amount);
        }
        // Keep the funded district at the front while its construction
        // signals run. They must not see the successor or the new overflow.
        (c.production_overflow, c.overflow_fraction) = if zoning { (0, 0) } else { carry };
        if let Some(previous) = previous {
            c.previous_production = previous;
            c.queue.remove(0);
        } else {
            let order = &mut c.queue[0];
            order.cost = cost;
            (order.progress, order.fraction) = if repair {
                (0, 0)
            } else {
                Precise(progress + credit).clamped_parts(i32::MIN)
            };
        }
    });
    if completed {
        let (progress, fraction) = Precise(progress + credit).clamped_parts(0);
        Some(Completion {
            item: super::zoning::completion(w, id, item, cost, progress, fraction),
            district_overflow: zoning.then_some(carry),
        })
    } else {
        None
    }
}

fn pause_after_credit(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    id: CityId,
    mut paused: crate::state::ProductionOrder,
    total: i64,
) {
    (paused.progress, paused.fraction) = Precise(total).clamped_parts(0);
    super::queue::suspend(w, id, paused);
    w.edit_city(id, |c| {
        c.queue.remove(0);
        c.production_overflow = 0;
        c.overflow_fraction = 0;
    });
    super::queue::activate_front(rules, w, id);
}

fn project_conversion(
    rules: &CompiledRules,
    city: &City,
    available: i64,
    cost: i32,
) -> Option<(c6_rules::ProjectYield, i32)> {
    // Conversion uses this credit including overflow before production
    // bonuses, capped by the entire project price, even on the final turn.
    city.district_activity(rules)
        .and_then(|a| a.conversion)
        .map(|(kind, pct)| {
            let usable = Precise(available.min(Precise::from_hundredths(cost).0))
                .trunc_q8()
                .0;
            let rate = i64::from(pct) * ONE / 100;
            (
                kind,
                (usable * rate / ONE).clamp(0, i64::from(i32::MAX)) as i32,
            )
        })
}

#[cfg(test)]
mod oil_training;

#[cfg(test)]
pub(super) mod construction_218;
