//! BuildQueue and city growth add each signed change in Q8.
//! Reconstruct active bonuses normally and keep only the uncancelled ticks.
use crate::modifiers::{self, EvalContext};
use c6_core::{BuildingKind, CityId, PlayerId};
use c6_rules::{Channel, CompiledRules, ModifierDef, ModifierOp, ModifierSource, TargetKind};
use c6_state::{GameState, WorldMut};

fn remainder(row: &ModifierDef) -> i32 {
    let ModifierOp::AddPercent(percent) = row.op else {
        return 0;
    };
    let ticks = percent * 256;
    ticks.div_euclid(100) + (-ticks).div_euclid(100)
}

// A modifier changes every matching entry, even in cities that cannot
// start any of those projects yet. Weapon-only bonuses are exact in Q8.
pub(crate) fn retract(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    rows: &[ModifierDef],
) {
    for row in rows {
        if !matches!(
            row.channel,
            Channel::SpaceProductionPercent
                | Channel::ProjectProductionPercent
                | Channel::GrowthPercent
        ) {
            continue;
        }
        let ticks = remainder(row);
        if ticks == 0 {
            continue;
        }
        let count = w.state().players().get(actor).unwrap().cities.len();
        for i in 0..count {
            let id = w.state().players().get(actor).unwrap().cities[i];
            if modifiers::predicate_matches(
                r,
                w.state(),
                &EvalContext::for_city(actor, id),
                &row.predicate,
            ) {
                w.edit_city(id, |c| match row.channel {
                    Channel::SpaceProductionPercent => c.project_rounding.space += ticks,
                    Channel::GrowthPercent => c.growth_rounding_q8 += ticks,
                    _ => c.project_rounding.all += ticks,
                });
            }
        }
    }
}

// CityHasBuilding is invalidated on pillage and destruction. Integrated
// Space Cell has one TEST_ANY set, so losing one of two sites does nothing.
fn space_policy(r: &CompiledRules, s: &GameState, city: CityId) -> i32 {
    let ctx = EvalContext::for_city(s.cities().get(city).unwrap().owner, city);
    modifiers::matching_modifiers(
        r,
        s,
        TargetKind::City,
        Channel::SpaceProductionPercent,
        &ctx,
    )
    .filter(|m| matches!(m.source, ModifierSource::Policy(_)))
    .map(|m| remainder(&m.def))
    .sum()
}

fn site_loss(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    change: impl FnOnce(&mut WorldMut<'_>),
) {
    let before = space_policy(r, w.state(), city);
    change(w);
    if before != 0 {
        let lost = before - space_policy(r, w.state(), city);
        if lost != 0 {
            w.edit_city(city, |c| c.project_rounding.space += lost);
        }
    }
}

pub(crate) fn pillage_building(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    k: BuildingKind,
) {
    site_loss(r, w, city, |w| {
        if w.state()
            .cities()
            .get(city)
            .unwrap()
            .has_operating_building(k)
        {
            w.pillage_building_with_rules(r, city, k);
            let b = r.building(k);
            if b.power_demand > 0 {
                w.edit_city(city, |c| c.power_consumer_changed(k));
            }
            if b.modifiers
                .iter()
                .any(|m| m.channel == c6_rules::Channel::CityPower)
            {
                crate::economy::power::free_source_changed(r, w, city);
            }
        }
    });
}

pub(crate) fn remove_building(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    city: CityId,
    k: BuildingKind,
) {
    site_loss(r, w, city, |w| w.remove_city_building(city, k));
}
