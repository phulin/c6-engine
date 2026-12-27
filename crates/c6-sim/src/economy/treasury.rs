//! Resolve operating deficits before clamping the gold balance to zero.
use crate::modifiers::EvalContext;
use crate::{GameEvent, diplomacy, economy, modifiers};
use c6_core::PlayerId;
use c6_rules::CompiledRules;
use c6_rules::{Channel, StockIds, TargetKind};
use c6_state::GameState;
use c6_state::{Unit, WorldMut};

pub fn upkeep(rules: &CompiledRules, u: &Unit, discount: i32) -> i32 {
    (rules.unit(u.kind).maintenance * u.formation.cost_percent() / 100 - discount).max(0)
}

/// Losses are charged only against whole gold produced by the affected city.
/// City yields remain unchanged for all other consumers.
pub(crate) fn apply_siphon_losses(
    world: &mut WorldMut<'_>,
    cities: &[(c6_core::CityId, super::OpeningYields)],
) -> i64 {
    let mut losses = 0i64;
    for &(id, opening) in cities {
        let Some(city) = world.state().cities().get(id) else {
            continue;
        };
        if city.siphoned_gold > 0 {
            let amount = city.siphoned_gold.min(opening.yields.gold / 100);
            if amount != 0 {
                world.edit_city(id, |c| c.siphoned_gold -= amount);
                losses += i64::from(amount) * 100;
            }
        }
    }
    losses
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
    let disbands = deficit / 1000;
    let penalty = if deficit >= 100 {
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
        let Some(id) = state
            .players()
            .get(actor)
            .unwrap()
            .units
            .iter()
            .filter_map(|&id| state.units().get(id))
            .filter(|u| upkeep(rules, u, discount) > 0)
            .min_by_key(|u| u.promotions.count())
            .map(|u| u.id)
        else {
            break;
        };
        world.remove_unit(id);
        events.push(GameEvent::UnitDisbanded {
            player: actor,
            unit: id,
        });
    }
}

pub(crate) struct OpeningBudget {
    pub total: c6_core::Yields,
    pub maintenance: i64,
    pub unit_disc: i32,
    pub has_siphon: bool,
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
    let mut has_siphon = false;
    for &cid in &player.cities {
        let opening = economy::opening_yields(&mut batch, cid);
        record(cid, opening);
        total += opening.yields;
        if let Some(c) = state.cities().get(cid) {
            has_siphon |= c.siphoned_gold > 0;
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

    if player.anarchy.is_some() {
        total.gold = 0;
        total.science = 0;
        total.faith = 0;
        total.culture = 0;
    }
    OpeningBudget {
        total,
        unit_disc,
        has_siphon,
        maintenance: i64::from(bldg_maint + unit_maint) * 100 + i64::from(weapons),
    }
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
    let opening = budget(rules, ids, state, actor, |_, _| {});
    let mut net = i64::from(opening.total.gold) - opening.maintenance
        + diplomacy::congress::emergency::hostile::envoy_gold(state, actor);
    for d in state.diplomacy().deals().iter().filter(|d| d.active) {
        let diff = i64::from(d.terms.give.gold_per_turn) - i64::from(d.terms.request.gold_per_turn);
        if d.from == actor {
            net -= 100 * diff;
        } else if d.to == actor {
            net += 100 * diff;
        }
    }
    (net / 100).clamp(0, i64::from(u32::MAX)) as u32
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
