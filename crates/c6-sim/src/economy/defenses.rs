//! Outer defense capacity and Repair Outer Defenses (XP2 City Combat).
use crate::WorldMut;
use crate::state::{City, GameState, PlayerKind};
use c6_core::{CityId, PlayerId};
use c6_rules::CompiledRules;

/// Every stock defensible district outside the city center has 100 HitPoints.
/// Garrison capacity belongs to the district definition, even after conversion.
pub(crate) fn district_garrison(def: &c6_rules::DistrictDef) -> i16 {
    if def.defensible { 100 } else { 0 }
}

pub(crate) fn player_capacity(r: &CompiledRules, s: &GameState, owner: PlayerId) -> i16 {
    let p = s.players().get(owner).unwrap();
    r.urban_defenses
        .filter(|&(tech, _)| p.kind != PlayerKind::FreeCities && p.has_tech(tech))
        .map_or(0, |(_, hp)| hp)
}

pub(crate) fn urban(r: &CompiledRules, s: &GameState, city: &City) -> i16 {
    if s.players().get(city.owner).unwrap().kind == PlayerKind::FreeCities {
        city.identity.inherited_urban_defenses
    } else {
        player_capacity(r, s, city.owner)
    }
}

pub(crate) fn research(w: &mut WorldMut<'_>, owner: PlayerId) {
    let r = w.rules();
    let capacity = player_capacity(r, w.state(), owner);
    if capacity > 0 {
        let cities = w.state().players().get(owner).unwrap().cities.clone();
        for city in cities {
            resize(w, city, capacity);
        }
    }
}

pub(crate) fn acquired(w: &mut WorldMut<'_>, city: CityId, previous: PlayerId) {
    let r = w.rules();
    let c = w.state().cities().get(city).unwrap();
    let free = w.state().players().get(c.owner).unwrap().kind == PlayerKind::FreeCities;
    let inherited = if free {
        player_capacity(r, w.state(), previous)
    } else {
        0
    };
    let urban = if free {
        inherited
    } else {
        player_capacity(r, w.state(), c.owner)
    };
    let capacity = if urban > 0 {
        urban
    } else {
        c.buildings
            .iter_ones()
            .map(|i| r.buildings[i].outer_defense_hp as i16)
            .sum()
    };
    w.edit_city(city, |c| c.identity.inherited_urban_defenses = inherited);
    // Manager::Transfer sets damage on the new center and each completed
    // district before CopyBuildings. SetDamage clamps to the capacity at
    // that instant. Only urban defenses are already in place. Copied walls
    // therefore start intact, even on a gift or rebellion.
    resize(w, city, urban);
    if urban > 0 {
        crate::combat::strikes::restore_created(w, city);
    } else if capacity > 0 {
        resize(w, city, capacity);
    }
    // SetDamage does not carry the former owner's repair cooldown.
    for id in w.state().cities().get(city).unwrap().districts.clone() {
        w.edit_district(id, |d| d.last_damage_turn = None);
    }
}

// XP2 reads the city's current capacity for every defensible district.
// Keep the same values in the district records exposed by PlayerView,
// retaining absolute damage independently for each site.
pub(super) fn resize(w: &mut WorldMut<'_>, city: CityId, capacity: i16) {
    let r = w.rules();
    w.edit_city(city, |c| {
        let damage = c.outer_max_hp - c.outer_hp;
        c.outer_max_hp = capacity;
        c.outer_hp = (capacity - damage).max(0);
    });
    let c = w.state().cities().get(city).unwrap();
    let plot = c.plot;
    for id in c.districts.clone() {
        if let Some(d) = w.state().districts().get(id)
            && d.plot != plot
            && r.district(d.kind).defensible
        {
            w.edit_district(id, |d| {
                d.outer_hp = crate::combat::district_outer_hp(d, capacity);
                d.outer_max_hp = capacity;
            });
        }
    }
}

const REPAIR_RATE: i32 = 10;

pub(super) fn damage(s: &GameState, c: &City) -> i16 {
    c.districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .filter(|d| d.completed && d.plot != c.plot && d.max_hp > 0)
        .map(|d| d.outer_max_hp - d.outer_hp)
        .fold(c.outer_max_hp - c.outer_hp, i16::max)
}

pub(super) fn cost(s: &GameState, c: &City) -> i32 {
    s.game_speed().adjust(i32::from(damage(s, c)) / REPAIR_RATE) * 100
}

pub(super) fn eligible(s: &GameState, c: &City) -> Result<(), &'static str> {
    if c.outer_max_hp == 0 || damage(s, c) == 0 {
        return Err("no damaged outer defenses");
    }
    if c.districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .filter(|d| d.completed)
        .filter_map(|d| d.last_damage_turn)
        .any(|turn| s.turn().saturating_sub(turn) < 3)
    {
        return Err("district recently damaged");
    }
    Ok(())
}

pub(super) fn repair(w: &mut WorldMut<'_>, city: CityId, production_q8: i64) -> bool {
    let amount = (production_q8 * i64::from(REPAIR_RATE) / 256).min(i64::from(i16::MAX)) as i16;
    let c = w.state().cities().get(city).unwrap();
    let capacity = c.outer_max_hp;
    let plot = c.plot;
    let districts = c.districts.clone();
    w.edit_city(city, |c| {
        c.outer_hp = c.outer_hp.saturating_add(amount).min(capacity)
    });
    for id in districts {
        let Some(d) = w.state().districts().get(id) else {
            continue;
        };
        if d.completed && d.plot != plot && d.max_hp > 0 && d.outer_hp < d.outer_max_hp {
            w.edit_district(id, |d| {
                let damage = (d.outer_max_hp - d.outer_hp - amount).max(0);
                d.outer_max_hp = capacity;
                d.outer_hp = (capacity - damage).max(0);
            });
        }
    }
    damage(w.state(), w.state().cities().get(city).unwrap()) == 0
}
