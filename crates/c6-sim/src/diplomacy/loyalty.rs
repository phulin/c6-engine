//! Gathering Storm Loyalty pressure (9-tile population radius, amenities,
//! Monument, garrison, Governors) and Governor assignments.

use crate::economy;
use crate::runtime::SimRuntime;
use c6_core::{CityId, PlayerId};
use c6_rules::{CompiledRules, GovernorKind};
use c6_state::{GameState, WorldMut};

pub const LOYALTY_RADIUS: u32 = 9;

pub fn can_assign_governor(
    state: &GameState,
    actor: PlayerId,
    governor: GovernorKind,
    city: CityId,
) -> Result<(), &'static str> {
    let p = state.players().get(actor).ok_or("unknown player")?;
    let c = state.cities().get(city).ok_or("unknown city")?;
    if c.owner != actor {
        return Err("city not owned");
    }
    let already_hired = p.governor_assignments[governor as usize].is_some();
    if !already_hired && p.governor_titles == 0 {
        return Err("no governor titles available");
    }
    if p.governor_assignments[governor as usize] == city {
        return Err("governor already assigned to this city");
    }
    Ok(())
}

pub fn apply_assign_governor(
    world: &mut WorldMut<'_>,
    actor: PlayerId,
    governor: GovernorKind,
    city: CityId,
) {
    if let Some(mut p) = world.player_mut(actor) {
        if p.governor_assignments[governor as usize].is_none() {
            p.governor_titles = p.governor_titles.saturating_sub(1);
        }
        p.governor_assignments[governor as usize] = city;
    }
}

/// True if `city_id` has any assigned Governor.
#[inline]
pub fn city_has_governor(state: &GameState, city_id: CityId) -> bool {
    let Some(c) = state.cities().get(city_id) else {
        return false;
    };
    state
        .players()
        .get(c.owner)
        .is_some_and(|p| p.governor_assignments.contains(&city_id))
}

/// Compute per-turn Loyalty delta for `city_id` (capped to [-20, +20]).
pub fn loyalty_per_turn(
    rules: &CompiledRules,
    state: &GameState,
    runtime: &SimRuntime,
    city_id: CityId,
) -> i16 {
    let Some(city) = state.cities().get(city_id) else {
        return 0;
    };
    let owner = city.owner;
    let geom = state.board().geometry();

    // Verified GS citizen pressure: `pop * (10 - dist) / 10`, capital gets +1.0 per citizen.
    let mut own_pressure = 0.0f64;
    let mut foreign_pressure = 0.0f64;
    let mut work_pressure = 0;
    for (other_id, other) in state.cities().iter() {
        let dist = geom.distance(city.plot, other.plot);
        if dist <= LOYALTY_RADIUS {
            let is_cap = state
                .players()
                .get(other.owner)
                .is_some_and(|p| p.capital == other_id);
            let pct = crate::modifiers::sum_i32(
                rules,
                state,
                c6_rules::TargetKind::Player,
                c6_rules::Channel::CitizenPressurePercent,
                &crate::modifiers::EvalContext::for_player(other.owner),
            );
            // Capital pressure is an additional full point, independent of age.
            let per_cit = 1.0 + pct as f64 / 100.0 + if is_cap { 1.0 } else { 0.0 };
            let p = (other.population as f64) * per_cit * ((10 - dist) as f64) / 10.0;
            if other.owner == owner {
                own_pressure += p;
            } else if state.diplomacy().get(owner, other.owner).alliance_kind
                != Some(c6_rules::Alliance::Cultural)
            {
                let mut ctx = crate::modifiers::EvalContext::for_player(other.owner);
                ctx.plot = Some(city.plot);
                let bonus = crate::modifiers::sum_i32(
                    rules,
                    state,
                    c6_rules::TargetKind::Player,
                    c6_rules::Channel::ForeignPressurePercent,
                    &ctx,
                );
                foreign_pressure += p * f64::from(100 + bonus) / 100.0;
                if !other.works.is_empty() {
                    let works = other
                        .works
                        .iter()
                        .filter(|w| other.has_operating_building(w.slot.building))
                        .count();
                    work_pressure += works as i32
                        * crate::modifiers::sum_i32(
                            rules,
                            state,
                            c6_rules::TargetKind::Player,
                            c6_rules::Channel::ForeignWorkPressure,
                            &crate::modifiers::EvalContext::for_player(other.owner),
                        );
                }
            }
        }
    }
    let pressure_delta = if own_pressure <= 0.0 && foreign_pressure <= 0.0 {
        0
    } else if own_pressure <= 0.0 {
        -20
    } else if foreign_pressure <= 0.0 {
        20
    } else if own_pressure >= foreign_pressure {
        let ratio = (own_pressure / foreign_pressure).clamp(1.0, 3.0);
        ((10.0 * (ratio - 1.0)).round() as i32).clamp(0, 20)
    } else {
        let ratio = (foreign_pressure / own_pressure).clamp(1.0, 3.0);
        -(((10.0 * (ratio - 1.0)).round() as i32).clamp(0, 20))
    };

    let mut delta = pressure_delta - work_pressure;

    // Governor: +8 loyalty.
    if city_has_governor(state, city_id) {
        delta += 8;
    }
    delta += crate::modifiers::sum_i32(
        rules,
        state,
        c6_rules::TargetKind::City,
        c6_rules::Channel::LoyaltyPerTurn,
        &crate::modifiers::EvalContext::for_city(owner, city_id),
    );
    // Garrisoned friendly combat unit: +2 loyalty.
    let garrisoned = runtime.units_at(city.plot).any(|uid| {
        state.units().get(uid).is_some_and(|u| {
            u.owner == owner
                && rules.unit(u.kind).domain != c6_rules::Domain::Air
                && rules.unit(u.kind).is_combat()
        })
    });
    if garrisoned {
        delta += 2 + crate::modifiers::sum_i32(
            rules,
            state,
            c6_rules::TargetKind::City,
            c6_rules::Channel::GarrisonLoyalty,
            &crate::modifiers::EvalContext::for_city(owner, city_id),
        );
    }
    // Amenities influence loyalty (+3/+6 happy/ecstatic, -3/-6 unhappy).
    let net_amen = economy::city_net_amenities(rules, state, city_id);
    if net_amen >= 5 {
        delta += 6;
    } else if net_amen >= 3 {
        delta += 3;
    } else if net_amen <= -3 {
        delta -= 6;
    } else if net_amen <= -1 {
        delta -= 3;
    }

    delta.clamp(-20, 20) as i16
}

/// Settle Loyalty for a single city; returns true if city reached 0 loyalty.
pub fn settle_city_loyalty(
    rules: &CompiledRules,
    world: &mut WorldMut<'_>,
    runtime: &SimRuntime,
    city_id: CityId,
) -> bool {
    let delta = loyalty_per_turn(rules, world.state(), runtime, city_id);
    let Some(city) = world.state().cities().get(city_id) else {
        return false;
    };
    let floor = crate::modifiers::sum_i32(
        rules,
        world.state(),
        c6_rules::TargetKind::City,
        c6_rules::Channel::LoyaltyFloor,
        &crate::modifiers::EvalContext::for_city(city.owner, city_id),
    )
    .clamp(0, 100) as i16;
    let mut zeroed = false;
    world.edit_city(city_id, |c| {
        c.loyalty = (c.loyalty + delta).clamp(floor, 100);
        zeroed = c.loyalty == 0;
    });
    zeroed
}
