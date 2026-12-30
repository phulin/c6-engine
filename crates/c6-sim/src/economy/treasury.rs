//! Resolve operating deficits before clamping the gold balance to zero.
use crate::WorldMut;
use crate::modifiers::EvalContext;
use crate::{GameEvent, diplomacy, economy, modifiers};
use c6_core::PlayerId;
use c6_core::Q8;
use c6_rules::CompiledRules;
use c6_rules::{Channel, StockIds, TargetKind};
use crate::state::{GameState, income::CENT};
use crate::state::{Unit, UnitInstance};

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
                world.edit_city(id, |c| c.siphoned_gold -= amount);
            }
        }
    }
}

pub fn settle(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    net_gold: i64,
    discount: i32,
    events: &mut Vec<GameEvent>,
) {
    settle_precise(
        rules,
        world,
        actor,
        net_gold.saturating_mul(CENT),
        discount,
        events,
    );
}

pub(crate) fn settle_precise(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    net: i64,
    discount: i32,
    events: &mut Vec<GameEvent>,
) {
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
    events.push(GameEvent::Bankruptcy {
        player: actor,
        deficit,
        amenity_loss: penalty,
    });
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
                events.push(GameEvent::UnitDisbanded {
                    player: actor,
                    unit,
                });
            }
            Some(UnitInstance::Spy(spy)) => {
                world.edit_spies(actor, |roster| roster[spy as usize] = None);
                events.push(GameEvent::SpyDisbanded { player: actor, spy });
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
    pub unused_faith_q8: i64,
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
    rules: &CompiledRules,
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, economy::OpeningYields),
) -> (economy::IncomeQ8, c6_core::Yields) {
    let player = state.players().get(actor).unwrap();
    let mut batch = modifiers::YieldBatch::new(rules, state);
    let mut total = economy::IncomeQ8::flat(batch.sum(
        TargetKind::Player,
        Channel::YieldFlat,
        &EvalContext::for_player(actor),
    ));
    // TurnManager activates cities in this same order after settling income.
    for cid in player.cities_in_slot_order() {
        let opening = economy::opening_yields(&mut batch, cid);
        record(cid, opening);
        total += opening.income;
    }
    let pct = batch.sum(
        TargetKind::Player,
        Channel::LocalYieldPercent,
        &EvalContext::for_player(actor),
    );
    (total, pct)
}

/// Player::Techs::GetScienceYield samples current city and empire modifiers,
/// independent of the opening research credit, overflow and treasury costs.
pub(crate) fn science_rate_q8(rules: &CompiledRules, state: &GameState, actor: PlayerId) -> i64 {
    if state.players().get(actor).unwrap().anarchy.is_some() {
        return 0;
    }
    let (mut total, pct) = base_income(rules, state, actor, |_, _| {});
    total.modify(pct, 0);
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

fn empire_gold(rules: &CompiledRules, state: &GameState, actor: PlayerId, incoming: i64) -> i64 {
    let player = state.players().get(actor).unwrap();
    let envoy = diplomacy::congress::emergency::hostile::envoy_gold(state, actor);
    Q8::from_hundredths(incoming + envoy).0
        + i64::from(economy::luxuries::monopolies::bonus(rules, state, player).gold) * 256
}

fn excluding_trade(gross_q8: i64, incoming: i64, outgoing: i64) -> i64 {
    Q8(gross_q8).precise().0 + (outgoing - incoming) * CENT
}

/// Gold::Enact and the payer's Gold::DoTurn refresh both parties at this
/// item, before subsequent exchanges. Neither settles a second tax.
pub(crate) fn agreement_changed(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    parties: [PlayerId; 2],
) {
    for actor in parties {
        let s = world.state();
        let Some(p) = s.players().get(actor) else {
            continue;
        };
        let (incoming, outgoing) = agreements(s, actor);
        let gross = if p.anarchy.is_some() {
            0
        } else {
            let (mut total, pct) = base_income(rules, s, actor, |_, _| {});
            total.gold += empire_gold(rules, s, actor, incoming);
            total.modify(pct, 0);
            total.gold
        };
        let mut sample = p.treasury_income;
        sample.excluding_trade = excluding_trade(gross, incoming, outgoing);
        world.player_mut(actor).unwrap().set_treasury_income(sample);
    }
}

/// Trade quotes and turn settlement share the same city, empire and upkeep inputs.
/// Only the opening turn needs to retain individual city yields for later settlement.
pub(crate) fn budget(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, economy::OpeningYields),
) -> OpeningBudget {
    let player = state.players().get(actor).expect("live treasury");
    let mut bldg_maint = 0i32;
    let mut district_maint = 0i32;
    let mut damaged_buildings = 0;
    let mut reported_districts = 0;
    let mut siphoned = 0;
    let (mut total, pct) = base_income(rules, state, actor, |cid, opening| {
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
    let unit_disc = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        Channel::MaintenanceDiscount,
        &EvalContext::for_player(actor),
    );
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
    let unit_maint =
        unit_maint + agents * maintenance(rules.unit(ids.spy).maintenance, 100, unit_disc);

    let weapon_discount = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        Channel::WeaponMaintenanceDiscount,
        &EvalContext::for_player(actor),
    );
    let weapons = crate::combat::weapons::maintenance(player) * (100 - weapon_discount);

    let (incoming, outgoing) = agreements(state, actor);
    let mut unused_faith_q8 = 0;
    if player.anarchy.is_some() {
        total = Default::default();
    } else {
        total.gold += empire_gold(rules, state, actor, incoming);
        unused_faith_q8 = crate::progression::great_people::unused_faith_q8(rules, state, player);
        total.faith += unused_faith_q8;
        diplomacy::alliances::add_yields(rules, state, actor, &mut total, pct);
    }
    OpeningBudget {
        unused_faith_q8,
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

pub fn gold_budget(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
) -> GoldBudget {
    budget(rules, ids, state, actor, |_, _| {}).gold
}

/// Maximum whole gold a player can offer each turn. The stock treasury counts
/// incoming recurring gold as yield and outgoing recurring gold as maintenance.
pub fn tradable_income(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
) -> u32 {
    if !state
        .players()
        .get(actor)
        .is_some_and(|p| p.alive && p.anarchy.is_none())
    {
        return 0;
    }
    gold_budget(rules, ids, state, actor).tradable()
}

/// The two progression rates that would be credited on activation.
pub fn research_yields(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
) -> c6_core::Yields {
    research_with_cities(rules, ids, state, actor, |_, _, _| {})
}

/// Report the opening city yields and net amenities used for the empire's research rates.
pub fn research_with_cities(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, c6_core::Yields, i32),
) -> c6_core::Yields {
    research_with_production(rules, ids, state, actor, |id, y, amenities, _| {
        record(id, y, amenities)
    })
}

/// Include the Q8 production rate for construction forecasts.
pub fn research_with_production(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
    record: impl FnMut(c6_core::CityId, c6_core::Yields, i32, i64),
) -> c6_core::Yields {
    income_with_production(rules, ids, state, actor, record).research()
}

/// Current gross empire rates in Q8, sampled with the city forecasts.
pub fn income_with_production(
    rules: &CompiledRules,
    ids: StockIds,
    state: &GameState,
    actor: PlayerId,
    mut record: impl FnMut(c6_core::CityId, c6_core::Yields, i32, i64),
) -> economy::IncomeQ8 {
    budget(rules, ids, state, actor, |id, opening| {
        record(id, opening.yields, opening.amenities, opening.production_q8)
    })
    .total
}
