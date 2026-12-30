//! Economic::Manager chooses a new global Product definition, then prefers
//! the origin city to the owner's remaining cities in slot order.
use crate::WorldMut;
use crate::progression::works::receiving_slots;
use crate::state::{
    City, GameState,
    works::{Slot, Venue, Work},
};
use c6_core::{CityId, ResourceKind, UnitId};
use c6_rules::{
    CompiledRules, WorkKind,
    works::{Collection, Product},
};

fn destination(r: &CompiledRules, s: &GameState, c: &City) -> Option<Slot> {
    let others = s
        .players()
        .get(c.owner)?
        .cities_in_slot_order()
        .filter(|&id| id != c.id);
    std::iter::once(c.id).chain(others).find_map(|id| {
        let host = s.cities().get(id)?;
        receiving_slots(r, s, host).find(|slot| {
            matches!(slot.venue, Venue::Building(k) if r.building(k).collection == Collection::Products)
                && !host.works.iter().any(|w| w.slot == *slot)
        })
    })
}

pub(super) fn eligible(
    r: &CompiledRules,
    s: &GameState,
    c: &City,
    k: ResourceKind,
    product: Product,
) -> Result<(), &'static str> {
    let mode = r.industry.as_ref().ok_or("Corporations unavailable")?;
    let b = s.board();
    if !c.territory.iter().any(|&site| {
        b.improvement(site) == Some(mode.corporation)
            && b.resource(site) == Some(k)
            && !b.is_improvement_pillaged(site)
    }) {
        return Err("requires the matching active Corporation");
    }
    if s.available_products(product) == 0 {
        return Err("all Products of this luxury have been created");
    }
    destination(r, s, c)
        .ok_or("requires a free Product slot")
        .map(|_| ())
}

pub(super) fn finish(w: &mut WorldMut<'_>, city: CityId, product: Product) {
    let r = w.rules();
    let s = w.state();
    let Some(slot) = s.cities().get(city).and_then(|c| destination(r, s, c)) else {
        return;
    };
    let pool = s.available_products(product);
    if pool == 0 {
        return;
    }
    let turn = s.turn();
    let index = w.gameplay_rng().draw_index(pool.count_ones() as usize);
    let ordinal = (0..5).filter(|i| pool & (1 << i) != 0).nth(index).unwrap();
    w.edit_works(slot.city, |works| {
        works.push(Work {
            authorship: None,
            relic: None,
            artifact: None,
            kind: WorkKind::Product(product, ordinal),
            creator: UnitId::NONE,
            slot,
            movable_on: turn,
        })
    });
}
