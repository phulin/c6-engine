//! Resolve operating deficits before clamping the gold balance to zero.
use crate::modifiers::EvalContext;
use crate::{GameEvent, diplomacy, economy, modifiers};
use c6_core::PlayerId;
use c6_rules::CompiledRules;
use c6_rules::{Channel, StockIds, TargetKind};
use c6_state::GameState;
use c6_state::{Unit, WorldMut};

pub fn upkeep(rules: &CompiledRules, u: &Unit, discount: i32) -> i32 {
    ((rules.unit(u.kind).maintenance * u.formation.cost_percent() + 50) / 100 - discount).max(0)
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
            let amount = city.siphoned_gold.min(opening.yields.gold / 100);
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
    let p = world.state().players().get(actor).unwrap();
    let balance = p.gold.saturating_add(net_gold);
    let deficit = balance.saturating_neg().max(0);
    // AsInt floors the negative balance before comparing it with the
    // bankruptcy lines. A debt of 9.01 gold therefore reaches the -10 line.
    let disbands = (deficit.saturating_add(99) / 100) / 10;
    let penalty = if deficit > 0 {
        (1 + disbands).min(i64::from(u16::MAX)) as u16
    } else {
        0
    };
    world.set_treasury(actor, balance.max(0), penalty);
    if deficit == 0 {
        return;
    }
    events.push(GameEvent::Bankruptcy {
        player: actor,
        deficit,
        amenity_loss: penalty,
    });
    for _ in 0..disbands {
        let state = world.state();
        // DisbandUnit tracks two independent minima in roster order.
        // Improving either record replaces the candidate, even if the
        // other metric is worse. A formation is one unit, not cargo.
        let mut children = usize::MAX;
        let mut promotions = u32::MAX;
        let mut candidate = None;
        for unit in state
            .players()
            .get(actor)
            .unwrap()
            .units
            .iter()
            .filter_map(|&id| state.units().get(id))
            .filter(|u| rules.unit(u.kind).maintenance > discount)
        {
            let aboard = state
                .flights()
                .iter()
                .filter(|f| f.base == c6_state::air::Base::Carrier(unit.id))
                .count();
            let earned = unit.promotions.count();
            if aboard < children || earned < promotions {
                candidate = Some(unit.id);
                children = children.min(aboard);
                promotions = promotions.min(earned);
            }
        }
        let Some(id) = candidate else {
            break;
        };
        world.remove_unit(id);
        events.push(GameEvent::UnitDisbanded {
            player: actor,
            unit: id,
        });
    }
}

/// Current rates in hundredths of gold. Siphoned gold reduces the deposit
/// but does not reduce the negotiating table's recurring offer limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GoldBudget {
    pub income: i64,
    pub maintenance: i64,
    pub siphoned: i64,
}

impl GoldBudget {
    pub fn net(self) -> i64 {
        self.income - self.maintenance - self.siphoned
    }

    pub fn tradable(self) -> u32 {
        ((self.income - self.maintenance) / 100).clamp(0, i64::from(u32::MAX)) as u32
    }
}

pub(crate) struct OpeningBudget {
    pub total: c6_core::Yields,
    pub gold: GoldBudget,
    pub unit_disc: i32,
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
    let mut batch = modifiers::YieldBatch::new(rules, state);
    let mut total = batch.sum(
        TargetKind::Player,
        Channel::YieldFlat,
        &EvalContext::for_player(actor),
    );
    let mut bldg_maint = 0i32;
    let mut siphoned = 0;
    for &cid in &player.cities {
        let opening = economy::opening_yields(&mut batch, cid);
        record(cid, opening);
        total += opening.yields;
        if let Some(c) = state.cities().get(cid) {
            if c.siphoned_gold > 0 {
                siphoned += i64::from(c.siphoned_gold.min(opening.yields.gold / 100)) * 100;
            }
            for bi in c.buildings.iter_ones() {
                if !c.pillaged_buildings.contains(bi) {
                    let building = &rules.buildings[bi];
                    bldg_maint += if building.blocks_coastal_flooding {
                        crate::climate::coast::multiplier(state, c)
                    } else {
                        building.maintenance
                    };
                }
            }
            for &did in &c.districts {
                if let Some(d) = state.districts().get(did)
                    && d.completed
                    && !d.pillaged
                {
                    bldg_maint += rules.district(d.kind).maintenance;
                }
            }
        }
    }
    let pct = batch.sum(
        TargetKind::Player,
        Channel::LocalYieldPercent,
        &EvalContext::for_player(actor),
    );
    total.science = total.science * (100 + pct.science) / 100;
    total.culture = total.culture * (100 + pct.culture) / 100;
    diplomacy::alliances::add_yields(rules, state, actor, &mut total);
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
        .filter_map(|&uid| state.units().get(uid))
        .map(|u| economy::treasury::upkeep(rules, u, unit_disc))
        .sum();
    let agents = player.espionage.spies.iter().flatten().count() as i32;
    let unit_maint = unit_maint + agents * (rules.unit(ids.spy).maintenance - unit_disc).max(0);

    let weapon_discount = modifiers::sum_i32(
        rules,
        state,
        TargetKind::Player,
        Channel::WeaponMaintenanceDiscount,
        &EvalContext::for_player(actor),
    );
    let weapons = crate::combat::weapons::maintenance(player) * (100 - weapon_discount);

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
    if player.anarchy.is_some() {
        incoming = 0;
        total.gold = 0;
        total.science = 0;
        total.faith = 0;
        total.culture = 0;
    } else {
        incoming += diplomacy::congress::emergency::hostile::envoy_gold(state, actor);
    }
    OpeningBudget {
        total,
        unit_disc,
        gold: GoldBudget {
            income: i64::from(total.gold) + incoming,
            maintenance: i64::from(bldg_maint + unit_maint) * 100 + i64::from(weapons) + outgoing,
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
    mut record: impl FnMut(c6_core::CityId, c6_core::Yields, i32, i64),
) -> c6_core::Yields {
    let y = budget(rules, ids, state, actor, |id, opening| {
        record(id, opening.yields, opening.amenities, opening.production_q8)
    })
    .total;
    c6_core::Yields {
        science: y.science,
        culture: y.culture,
        ..c6_core::Yields::ZERO
    }
}
