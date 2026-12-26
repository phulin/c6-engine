//! A defensible district has its own garrison and damage counters. Its
//! outer defense capacity follows the city, even when walls are added later.
use super::*;
use c6_core::DistrictId;
use c6_state::{District, PlayerKind};

pub(super) struct Defenses {
    pub strength: i32,
    pub hp: i16,
    pub max_hp: i32,
    pub outer_hp: i16,
    pub mitigation: i32,
}

fn outer_hp(d: &District, capacity: i16) -> i16 {
    let damage = d.outer_max_hp - d.outer_hp;
    (capacity - damage).clamp(0, capacity)
}

pub(super) fn defenses(
    rules: &CompiledRules,
    s: &GameState,
    rt: &SimRuntime,
    target: CombatTarget,
) -> Defenses {
    let (city, plot, hp, max_hp, outer_hp) = match target {
        CombatTarget::City(id) => {
            let c = s.cities().get(id).unwrap();
            (c, c.plot, c.hp, c.max_hp, c.outer_hp)
        }
        CombatTarget::District(id) => {
            let d = s.districts().get(id).unwrap();
            let c = s.cities().get(d.city).unwrap();
            (c, d.plot, d.hp, d.max_hp, outer_hp(d, c.outer_max_hp))
        }
        _ => unreachable!("district defenses require a district or city"),
    };
    let owner = s.players().get(city.owner).unwrap();
    let militia = if owner.kind == PlayerKind::FreeCities {
        s.players().get(city.original_owner).unwrap_or(owner)
    } else {
        owner
    };
    let mut base = 256 * (i32::from(militia.highest_melee_strength) - 10);
    // Selection compares combat ratings first. Wounds affect only the
    // chosen garrison's contribution. Aircraft cannot supply that rating.
    let garrison = rt
        .units_at(plot)
        .filter_map(|id| s.units().get(id))
        .filter(|u| {
            let def = rules.unit(u.kind);
            def.domain != Domain::Air && def.is_combat() && def.on_primary_layer()
        })
        .min_by_key(|u| std::cmp::Reverse(air::combat_base(rules, s, u)));
    let mut discount = 0;
    if let Some(u) = garrison {
        let rating = air::combat_base(rules, s, u) * 256
            - strength::wound_q8(rules, s, u, i32::from(Unit::MAX_HP - u.hp));
        base = base.max(rating);
        discount = modifiers::unit_bonus(rules, s, u, Channel::WoundPenaltyDiscount);
    }
    let ctx = EvalContext::for_city(city.owner, city.id);
    let mut bonus = strength::terrain_defense_bonus(rules, s, plot);
    if outer_hp > 0 {
        let walls = city
            .buildings
            .iter_ones()
            .map(|i| rules.buildings[i].defense)
            .sum::<i32>();
        if walls > 0 {
            bonus += walls
                + modifiers::sum_i32(
                    rules,
                    s,
                    TargetKind::City,
                    Channel::OuterDefenseStrength,
                    &ctx,
                );
        }
    }
    for d in city
        .districts
        .iter()
        .filter_map(|&id| s.districts().get(id))
        .filter(|d| d.completed && !d.pillaged)
    {
        bonus += i32::from(rules.district(d.kind).city_strength);
    }
    if owner.kind == PlayerKind::CityState {
        bonus += s
            .players()
            .iter()
            .map(|(id, _)| i32::from(s.diplomacy().get(id, city.owner).envoys_sent))
            .max()
            .unwrap_or(0);
    }
    bonus += modifiers::sum_i32(rules, s, TargetKind::City, Channel::CombatStrength, &ctx);
    let percent = i32::from(max_hp - hp) * 100 / i32::from(max_hp);
    let wound =
        strength::damage_fraction_q8(percent) * 10 * (256 - strength::damage_fraction_q8(discount))
            / 256;
    let mitigation = if city.outer_max_hp > 0 {
        i32::from(outer_hp) * 256 / i32::from(city.outer_max_hp)
    } else {
        0
    };
    Defenses {
        strength: base + bonus * 256 - wound,
        hp,
        max_hp: i32::from(max_hp),
        outer_hp,
        mitigation,
    }
}

pub(super) fn apply(w: &mut WorldMut<'_>, id: DistrictId, damage: &CombatForecast) {
    let d = w.state().districts().get(id).unwrap();
    let capacity = w.state().cities().get(d.city).unwrap().outer_max_hp;
    w.edit_district(id, |d| {
        d.outer_hp = (outer_hp(d, capacity) - damage.wall_damage as i16).max(0);
        d.outer_max_hp = capacity;
        d.hp = (d.hp - damage.defender_damage as i16).max(0);
    });
}
