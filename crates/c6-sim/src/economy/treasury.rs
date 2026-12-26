//! Resolve operating deficits before clamping the gold balance to zero.
use crate::GameEvent;
use c6_core::PlayerId;
use c6_rules::CompiledRules;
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
