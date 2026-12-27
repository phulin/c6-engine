//! Congress price and production rules. Currency-specific discounts are
//! applied before purchase rounding and independently of production cost.
use c6_core::{BuildingKind, PlayerId};
use c6_rules::{CompiledRules, FormationClass, UnitDef};
use c6_state::{
    GameState, PlayerKind, ProductionItem, WorldMut,
    congress::{Resolution, Target, UnitCost},
};

pub(super) fn price(
    s: &GameState,
    actor: PlayerId,
    unit: &UnitDef,
    source: UnitCost,
    cost: i64,
) -> i64 {
    if unit.formation == FormationClass::Civilian {
        return cost;
    }
    let Some(congress) = crate::diplomacy::congress::major_effects(s, actor) else {
        return cost;
    };
    // Purchases start from the current (rounded) production price. Undo
    // the production modifier only after applying purchase discounts.
    if source != UnitCost::Production {
        match congress.outcome(Target::Cost(UnitCost::Production)) {
            Some(true) => return cost / 2,
            Some(false) => return 2 * cost,
            None => {}
        }
    }
    match congress.outcome(Target::Cost(source)) {
        Some(true) => 2 * cost,
        Some(false) => cost - cost / 2,
        None => cost,
    }
}

pub(super) fn banned(r: &CompiledRules, s: &GameState, id: PlayerId, b: BuildingKind) -> bool {
    s.players()
        .get(id)
        .is_some_and(|p| p.kind == PlayerKind::Major)
        && (s.congress().outcome(Target::PowerPlant(b)) == Some(true)
            || s.congress()
                .outcome(Target::District(r.building(b).district))
                == Some(false))
}

pub(super) fn plant_percent(s: &GameState, b: BuildingKind) -> i64 {
    100 * i64::from(s.congress().outcome(Target::PowerPlant(b)) == Some(false))
}

pub(super) fn production_percent(r: &CompiledRules, s: &GameState, item: ProductionItem) -> i64 {
    let c = s.congress();
    match item {
        ProductionItem::Building(b) | ProductionItem::RepairBuilding(b) => {
            100 * i64::from(c.outcome(Target::District(r.building(b).district)) == Some(true))
        }
        ProductionItem::Project(k) => match c.outcome(Target::Project(k)) {
            Some(true) => 100,
            Some(false) => -50,
            None => 0,
        },
        _ => 0,
    }
}

/// XP2 SetCityProductionBanned only visits cities constructing this
/// building now. RemoveBuilding clears the site and the entire progress
/// account, including the initial repair credit on a pillaged plant.
pub(crate) fn ban_plant(r: &CompiledRules, w: &mut WorldMut<'_>, plant: BuildingKind) {
    let matches_plant = |item| matches!(item, ProductionItem::Building(k) | ProductionItem::RepairBuilding(k) if k == plant);
    let cities: Vec<_> = w
        .state()
        .cities()
        .iter()
        .filter_map(|(id, c)| {
            (c.active_order().is_some_and(|o| matches_plant(o.item))
                && banned(r, w.state(), c.owner, plant))
            .then_some(id)
        })
        .collect();
    for id in cities {
        w.edit_city(id, |c| {
            if c.has_building(plant) {
                c.repair_plots.retain(|&(k, _)| k != plant);
                c.full_cost_repairs.insert(plant.index());
            } else {
                c.building_plots.retain(|&(k, _)| k != plant);
            }
        });
        super::queue::retain_orders(w, id, |o| !matches_plant(o.item));
        super::queue::activate_front(r, w, id);
    }
}

/// A change to the favored production yield reprices units, preserving invested work.
pub(crate) fn update_orders(r: &CompiledRules, w: &mut WorldMut<'_>, previous: &[Resolution]) {
    let changed = previous
        .iter()
        .chain(&w.state().congress().resolutions)
        .any(|x| matches!(x.target, Target::Cost(UnitCost::Production)));
    if !changed {
        return;
    }
    let cities: Vec<_> = w
        .state()
        .cities()
        .iter()
        .filter_map(|(id, c)| (!c.queue.is_empty()).then_some(id))
        .collect();
    for id in cities {
        let city = w.state().cities().get(id).unwrap();
        let mut prices = Vec::new();
        for (index, o) in city.queue.iter().enumerate() {
            if o.item.unit().is_some() {
                let cost = super::city_production_cost_hundredths(r, w.state(), city, o.item);
                if cost != o.cost {
                    prices.push((index, cost))
                }
            }
        }
        if !prices.is_empty() {
            w.edit_city(id, |c| {
                for (i, cost) in prices {
                    c.queue[i].cost = cost;
                }
            });
        }
    }
}

/// RemoveSpecialAllowedProject clears the entire progress account when
/// the final grant lapses, before the city's next production tick. Aid
/// requests share a single project, independent of the beneficiary.
pub(crate) fn revoke_projects(
    rules: &CompiledRules,
    w: &mut WorldMut<'_>,
    player: PlayerId,
    competition: Option<c6_rules::CompetitionKind>,
) {
    let lost = |order: &c6_state::ProductionOrder| {
        let ProductionItem::Project(kind) = order.item else {
            return false;
        };
        let def = rules.project(kind);
        match competition {
            Some(event) => def.competition.is_some_and(|(k, _)| k == event),
            None => def.aid_score != 0,
        }
    };
    let s = w.state();
    let cities: Vec<_> = s
        .players()
        .get(player)
        .unwrap()
        .cities
        .iter()
        .copied()
        .filter(|&id| {
            let city = s.cities().get(id).unwrap();
            city.queue.iter().chain(&city.suspended).any(lost)
        })
        .collect();
    for id in cities {
        if w.state()
            .cities()
            .get(id)
            .unwrap()
            .active_order()
            .is_some_and(lost)
        {
            super::stockpile::remove_front(rules, w, id);
        }
        if super::queue::retain_orders(w, id, |o| !lost(o)) {
            super::queue::activate_front(rules, w, id);
        }
    }
}
