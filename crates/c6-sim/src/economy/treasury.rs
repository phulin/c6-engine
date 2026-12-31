//! Resolve operating deficits before clamping the gold balance to zero.
use crate::WorldMut;
use crate::modifiers::Evaluation;
use crate::state::{GameState, income::CENT};
use crate::state::{Unit, UnitInstance};
use crate::{diplomacy, economy};
use c6_core::PlayerId;
use c6_core::Q8;
use c6_rules::CompiledRules;
use c6_rules::{Channel, TargetKind};

pub fn upkeep(rules: &CompiledRules, u: &Unit, discount: i32) -> i32 {
    maintenance(
        rules.unit(u.kind).maintenance,
        u.formation.cost_percent(),
        discount,
    )
}

// Elite Forces is a negative discount. XP2 skips free types before applying
// either the formation multiplier or the discount.
fn maintenance(base: i32, percent: i32, discount: i32) -> i32 {
    if base <= 0 {
        return 0;
    }
    ((base * percent + 50) / 100 - discount).max(0)
}

/// Losses are charged only against whole gold produced by the affected city.
/// City yields remain unchanged for all other consumers.
pub(crate) fn apply_siphon_losses(
    world: &mut WorldMut<'_>,
    cities: &[(c6_core::CityId, super::OpeningYields)],
) {
    for &(id, opening) in cities {
        let Some(city) = world.state().cities().get(id) else {
            continue;
        };
        if city.siphoned_gold > 0 {
            let amount = city.siphoned_gold.min((opening.income.gold / 256) as i32);
            if amount != 0 {
                world.add_city_siphoned_gold(id, -amount);
            }
        }
    }
}

pub fn settle(world: &mut WorldMut<'_>, actor: PlayerId, net_gold: i64, discount: i32) {
    settle_precise(world, actor, net_gold.saturating_mul(CENT), discount);
}

pub(crate) fn settle_precise(world: &mut WorldMut<'_>, actor: PlayerId, net: i64, discount: i32) {
    let rules = world.rules();
    let p = world.state().players().get(actor).unwrap();
    let balance = crate::state::income::balance_after(p.gold_precise(), net);
    let deficit = balance.saturating_neg().max(0).saturating_add(CENT - 1) / CENT;
    // AsInt floors the negative balance before comparing it with the
    // bankruptcy lines. A debt of 9.01 gold therefore reaches the -10 line.
    let disbands = (deficit.saturating_add(99) / 100) / 10;
    let penalty = if deficit > 0 {
        (1 + disbands).min(i64::from(u16::MAX)) as u16
    } else {
        0
    };
    world.set_treasury_precise(actor, balance.max(0), penalty);
    if deficit == 0 {
        return;
    }
    if disbands == 0 {
        return;
    }
    let spy = rules.units.iter().find(|u| u.flags.spy).map(|u| u.kind);
    for _ in 0..disbands {
        let state = world.state();
        // DisbandUnit tracks two independent minima in roster order.
        // Improving either record replaces the candidate, even if the
        // other metric is worse. A formation is one unit, not cargo.
        let mut children = usize::MAX;
        let mut promotions = u32::MAX;
        let mut candidate = None;
        // Delayed destruction leaves a candidate in the native list.
        // If it wins again nothing changes, so further rescans are identical.
        for (unit, kind, earned) in state
            .players()
            .get(actor)
            .unwrap()
            .disband_candidates(state, spy)
        {
            // Even a levied unit is eligible here. Unlike the bill, this
            // check uses the standard cost regardless of formation.
            if maintenance(rules.unit(kind).maintenance, 100, discount) == 0 {
                continue;
            }
            let aboard = if let Some(UnitInstance::Unit(id)) = unit {
                state
                    .flights()
                    .iter()
                    .filter(|f| f.base == crate::state::air::Base::Carrier(id))
                    .count()
            } else {
                0
            };
            if aboard < children || earned < promotions {
                candidate = unit;
                children = children.min(aboard);
                promotions = promotions.min(earned);
            }
        }
        match candidate {
            Some(UnitInstance::Unit(unit)) => {
                world.delay_unit_death(unit);
            }
            Some(UnitInstance::Spy(spy)) => {
                world.remove_spy(actor, spy as usize);
            }
            None => break,
        }
    }
}

/// Current rates in hundredths of gold. Siphoned gold reduces the deposit
/// but does not reduce the negotiating table's recurring offer limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoldBudget {
    pub income: i64,
    /// Total of unit, building, district, weapon and outgoing deal costs.
    pub maintenance: i64,
    pub units: i64,
    /// Actual building and district charges included in maintenance.
    pub buildings: i64,
    pub districts: i64,
    /// XP2's separate category queries use player stats. These include
    /// pillaged ordinary buildings and count intact districts individually.
    pub reported_buildings: i64,
    pub reported_districts: i64,
    pub weapons: i64,
    /// Contract amounts, even during anarchy when receipts are suppressed.
    pub incoming: i64,
    pub outgoing: i64,
    pub siphoned: i64,
}

impl GoldBudget {
    pub fn net(self) -> i64 {
        self.income - self.maintenance - self.siphoned
    }

    /// CalculateGoldYieldExcludingTrade at this instant. XP2 starts from
    /// gross yield and reverses each deal item, including outgoing costs.
    /// The result still includes Gold earned from city trade routes.
    pub fn income_excluding_trade(self) -> i64 {
        self.income - self.incoming + self.outgoing
    }

    pub fn tradable(self) -> u32 {
        ((self.income - self.maintenance) / 100).clamp(0, i64::from(u32::MAX)) as u32
    }
}

pub(crate) struct OpeningBudget {
    pub total: economy::IncomeQ8,
    pub gold: GoldBudget,
    pub unit_disc: i32,
}

impl OpeningBudget {
    pub(crate) fn sample(&self) -> crate::state::income::TreasuryIncome {
        crate::state::income::TreasuryIncome {
            net: self.net_precise(),
            excluding_trade: excluding_trade(
                self.total.gold,
                self.gold.incoming,
                self.gold.outgoing,
            ),
        }
    }

    pub(crate) fn net_precise(&self) -> i64 {
        Q8(self.total.gold).precise().0 - (self.gold.maintenance + self.gold.siphoned) * CENT
    }
}

fn base_income(
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, economy::OpeningYields),
) -> (economy::IncomeQ8, c6_core::Yields) {
    let player = state.players().get(actor).unwrap();
    let mut total = economy::IncomeQ8::flat(
        Evaluation::for_player(state, actor).sum_yields(TargetKind::Player, Channel::YieldFlat),
    );
    // TurnManager activates cities in this same order after settling income.
    for cid in player.cities_in_slot_order() {
        let opening = economy::opening_yields(state, cid);
        record(cid, opening);
        total += opening.income;
    }
    if player.leader == Some(c6_rules::Leader::Kupe) && player.cities.is_empty() {
        total.science += 2 * 256;
        total.culture += 2 * 256;
    }
    if player.leader == Some(c6_rules::Leader::Gandhi) {
        let peaceful = state
            .players()
            .iter()
            .filter(|(id, p)| {
                p.alive
                    && p.religion.is_some()
                    && (*id == actor || state.diplomacy().has_met(actor, *id))
                    && !state.players().iter().any(|(other, q)| {
                        other != *id
                            && q.alive
                            && q.kind == crate::state::PlayerKind::Major
                            && state.is_at_war(*id, other)
                    })
            })
            .count();
        total.faith += 5 * 256 * peaceful as i64;
    }
    let pct = Evaluation::for_player(state, actor)
        .sum_yields(TargetKind::Player, Channel::LocalYieldPercent);
    (total, pct)
}

/// Player::Techs::GetScienceYield samples current city and empire modifiers,
/// independent of the opening research credit, overflow and treasury costs.
pub(crate) fn science_rate_q8(state: &GameState, actor: PlayerId) -> i64 {
    if state.players().get(actor).unwrap().anarchy.is_some() {
        return 0;
    }
    let (mut total, pct) = base_income(state, actor, |_, _| {});
    total.modify(pct, 0, false);
    total.science
}

fn agreements(state: &GameState, actor: PlayerId) -> (i64, i64) {
    // Each side registers its own item. Anarchy suppresses incoming yield,
    // but leaves every outgoing obligation in maintenance.
    let mut outgoing = 0i64;
    let mut incoming = 0i64;
    for d in state.diplomacy().deals().iter().filter(|d| d.active) {
        let (pay, receive) = if d.from == actor {
            (&d.terms.give, &d.terms.request)
        } else if d.to == actor {
            (&d.terms.request, &d.terms.give)
        } else {
            continue;
        };
        outgoing += i64::from(pay.gold_per_turn) * 100;
        incoming += i64::from(receive.gold_per_turn) * 100;
    }
    (incoming, outgoing)
}

fn empire_gold(state: &GameState, actor: PlayerId, incoming: i64) -> i64 {
    let player = state.players().get(actor).unwrap();
    let envoy = diplomacy::congress::emergency::hostile::envoy_gold(state, actor);
    Q8::from_hundredths(incoming + envoy).0
        + i64::from(economy::luxuries::monopolies::bonus(state, player).gold) * 256
}

fn excluding_trade(gross_q8: i64, incoming: i64, outgoing: i64) -> i64 {
    Q8(gross_q8).precise().0 + (outgoing - incoming) * CENT
}

/// Gold::Enact and the payer's Gold::DoTurn refresh both parties at this
/// item, before subsequent exchanges. Neither settles a second tax.
pub(crate) fn agreement_changed(world: &mut WorldMut<'_>, parties: [PlayerId; 2]) {
    for actor in parties {
        let s = world.state();
        let Some(p) = s.players().get(actor) else {
            continue;
        };
        let (incoming, outgoing) = agreements(s, actor);
        let gross = if p.anarchy.is_some() {
            0
        } else {
            let (mut total, pct) = base_income(s, actor, |_, _| {});
            total.gold += empire_gold(s, actor, incoming);
            total.modify(pct, 0, false);
            total.gold
        };
        let mut sample = p.treasury_income;
        sample.excluding_trade = excluding_trade(gross, incoming, outgoing);
        world.set_treasury_income(actor, sample);
    }
}

/// Trade quotes and turn settlement share the same city, empire and upkeep inputs.
/// Only the opening turn needs to retain individual city yields for later settlement.
pub(crate) fn budget(
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, economy::OpeningYields),
) -> OpeningBudget {
    let rules = state.rules();
    let player = state.players().get(actor).expect("live treasury");
    let mut bldg_maint = 0i32;
    let mut district_maint = 0i32;
    let mut damaged_buildings = 0;
    let mut reported_districts = 0;
    let mut siphoned = 0;
    let (mut total, pct) = base_income(state, actor, |cid, opening| {
        record(cid, opening);
        if let Some(c) = state.cities().get(cid) {
            if c.siphoned_gold > 0 {
                siphoned +=
                    i64::from(c.siphoned_gold.min((opening.income.gold / 256) as i32)) * 100;
            }
            for bi in c.buildings.iter_ones() {
                let building = &rules.buildings[bi];
                if c.pillaged_buildings.contains(bi) {
                    if !building.blocks_coastal_flooding {
                        damaged_buildings += building.maintenance;
                    }
                } else if building.blocks_coastal_flooding {
                    bldg_maint += crate::climate::coast::multiplier(state, c);
                } else {
                    bldg_maint += building.maintenance;
                }
            }
            // HasDistrict and AreAllPillaged are independent predicates.
            // Different instances of one type can satisfy the two checks.
            let mut completed = c6_core::BitMask64::EMPTY;
            let mut intact = c6_core::BitMask64::EMPTY;
            for &did in &c.districts {
                let Some(d) = state.districts().get(did) else {
                    continue;
                };
                if d.completed {
                    completed.insert(d.kind.index());
                }
                if !d.pillaged {
                    intact.insert(d.kind.index());
                    if d.completed {
                        reported_districts += rules.district(d.kind).maintenance;
                    }
                }
            }
            completed.0 &= intact.0;
            for i in completed.iter_ones() {
                district_maint += rules.districts[i].maintenance;
            }
        }
    });
    let unit_disc = Evaluation::for_player(state, actor)
        .sum_i32(TargetKind::Player, Channel::MaintenanceDiscount);
    let unit_maint: i32 = player
        .units
        .iter()
        // Stats::GetNumUnitsOfType excludes levies, delayed deaths and
        // training orders. Levy replacements inherit the same contract.
        .filter(|&&uid| !state.diplomacy().is_levied(uid))
        .filter_map(|&uid| state.units().get(uid))
        .map(|u| economy::treasury::upkeep(rules, u, unit_disc))
        .sum();
    let agents = player
        .espionage
        .spies
        .iter()
        .flatten()
        .filter(|spy| spy.on_map())
        .count() as i32;
    let unit_maint = unit_maint
        + agents
            * maintenance(
                rules.unit(c6_core::UnitKind::Spy).maintenance,
                100,
                unit_disc,
            );

    let weapon_discount = Evaluation::for_player(state, actor)
        .sum_i32(TargetKind::Player, Channel::WeaponMaintenanceDiscount);
    let weapons = crate::combat::weapons::maintenance(player) * (100 - weapon_discount);

    let (incoming, outgoing) = agreements(state, actor);
    if player.anarchy.is_some() {
        total = Default::default();
    } else {
        total.gold += empire_gold(state, actor, incoming);
        total.faith += crate::progression::great_people::unused_faith_q8(state, player);
        diplomacy::alliances::add_yields(state, actor, &mut total, pct);
    }
    OpeningBudget {
        total,
        unit_disc,
        gold: GoldBudget {
            income: Q8(total.gold).trunc_hundredths(),
            maintenance: i64::from(bldg_maint + district_maint + unit_maint) * 100
                + i64::from(weapons)
                + outgoing,
            units: i64::from(unit_maint) * 100,
            buildings: i64::from(bldg_maint) * 100,
            districts: i64::from(district_maint) * 100,
            reported_buildings: i64::from(bldg_maint + damaged_buildings) * 100,
            reported_districts: i64::from(reported_districts) * 100,
            incoming,
            weapons: i64::from(weapons),
            outgoing,
            siphoned,
        },
    }
}

pub fn gold_budget(state: &GameState, actor: PlayerId) -> GoldBudget {
    budget(state, actor, |_, _| {}).gold
}

/// Maximum whole gold a player can offer each turn. The stock treasury counts
/// incoming recurring gold as yield and outgoing recurring gold as maintenance.
pub fn tradable_income(state: &GameState, actor: PlayerId) -> u32 {
    if !state
        .players()
        .get(actor)
        .is_some_and(|p| p.alive && p.anarchy.is_none())
    {
        return 0;
    }
    gold_budget(state, actor).tradable()
}

/// The two progression rates that would be credited on activation.
pub fn research_yields(state: &GameState, actor: PlayerId) -> c6_core::Yields {
    research_with_cities(state, actor, |_, _, _| {})
}

/// Report the opening city yields and net amenities used for the empire's research rates.
pub fn research_with_cities(
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, c6_core::Yields, i32),
) -> c6_core::Yields {
    research_with_production(state, actor, |id, y, amenities, _| record(id, y, amenities))
}

/// Include the Q8 production rate for construction forecasts.
pub fn research_with_production(
    state: &GameState,
    actor: PlayerId,
    record: impl FnMut(c6_core::CityId, c6_core::Yields, i32, i64),
) -> c6_core::Yields {
    income_with_production(state, actor, record).research()
}

/// Current gross empire rates in Q8, sampled with the city forecasts.
pub fn income_with_production(
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, c6_core::Yields, i32, i64),
) -> economy::IncomeQ8 {
    production_inputs(state, actor, |id, y, a, p, _| record(id, y, a, p))
}
pub fn production_inputs(
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, c6_core::Yields, i32, i64, [i32; 5]),
) -> economy::IncomeQ8 {
    budget(state, actor, |id, opening| {
        record(
            id,
            opening.yields,
            opening.amenities,
            opening.production_q8,
            opening.base_nonfood_q8,
        )
    })
    .total
}
