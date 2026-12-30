//! BuildQueue and city growth add each signed change in Q8.
//! Reconstruct active bonuses normally and keep only the uncancelled ticks.
use crate::WorldMut;
use crate::modifiers::{self, EvalContext};
use c6_core::{BuildingKind, CityId, PlayerId};
use c6_rules::{Channel, CompiledRules, ModifierDef, ModifierOp, ModifierSource, TargetKind};
use crate::state::GameState;

fn remainder(row: &ModifierDef) -> i32 {
    let ModifierOp::AddPercent(percent) = row.op else {
        return 0;
    };
    let ticks = percent * 256;
    ticks.div_euclid(100) + (-ticks).div_euclid(100)
}

// AdjustWonderEraProduction covers the inclusive era range. Retract
// even if a wonder is already built or has yet to be unlocked.
fn wonder_loss(
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    start: c6_rules::Era,
    end: c6_rules::Era,
    ticks: i32,
) {
    let cities = w.state().players().get(actor).unwrap().cities.clone();
    for city in cities {
        w.edit_city(city, |c| {
            for slot in &mut c.construction_rounding.wonders[start as usize..=end as usize] {
                *slot += ticks;
            }
        });
    }
}

pub(crate) fn expire_dedications(r: &CompiledRules, w: &mut WorldMut<'_>, actor: PlayerId) {
    use c6_rules::Predicate;
    let ctx = EvalContext::for_player(actor);
    for row in &r.global_modifiers {
        let Predicate::All(conditions) = &row.predicate else {
            continue;
        };
        let [age @ Predicate::GoldenDedication(_), effect] = conditions.as_slice() else {
            continue;
        };
        if !modifiers::predicate_matches(r, w.state(), &ctx, age) {
            continue;
        }
        let ticks = remainder(row);
        match (row.channel, effect) {
            (Channel::WonderProductionPercent, Predicate::WonderEraBetween(start, end)) => {
                wonder_loss(w, actor, *start, *end, ticks);
            }
            // To Arms changes BuildQueue, separately from player-wide
            // training cards. Newly acquired cities start with fresh queues.
            (Channel::UnitProductionPercent, Predicate::MilitaryUnit) => {
                for city in w.state().players().get(actor).unwrap().cities.clone() {
                    w.edit_city(city, |c| c.construction_rounding.military += ticks);
                }
            }
            _ => {}
        }
    }
}

// A modifier changes every matching entry, even in cities that cannot
// start any of those projects yet. Weapon-only bonuses are exact in Q8.
pub(crate) fn retract(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    actor: PlayerId,
    rows: &[ModifierDef],
) {
    use c6_rules::Predicate;
    use crate::state::entities::ConstructionRounding;
    for row in rows {
        let ticks = remainder(row);
        if ticks == 0 {
            continue;
        }
        match (&row.channel, &row.predicate) {
            (Channel::WonderProductionPercent, Predicate::WonderEraAtMost(end)) => {
                wonder_loss(w, actor, c6_rules::Era::Ancient, *end, ticks);
                continue;
            }
            (Channel::DistrictProductionPercent, Predicate::ProducingDistrict(role))
            | (Channel::BuildingProductionPercent, Predicate::ProducingBuildingIn(role)) => {
                // AdjustDistrictProduction resolves the owner's replacement.
                // AdjustBuildingProduction matches the original prerequisite,
                // even for buildings that this player cannot produce.
                let player = w.state().players().get(actor).unwrap();
                let Some(base) = r
                    .districts
                    .iter()
                    .find(|d| d.role == *role && d.replaces.is_none())
                else {
                    continue;
                };
                let kind = if row.channel == Channel::DistrictProductionPercent {
                    r.leader(player.leader)
                        .map_or(base.kind, |l| l.district(base.kind))
                } else {
                    base.kind
                };
                for id in player.cities.clone() {
                    w.edit_city(id, |c| {
                        let data = &mut c.construction_rounding;
                        let rows = if row.channel == Channel::DistrictProductionPercent {
                            &mut data.districts
                        } else {
                            &mut data.buildings
                        };
                        ConstructionRounding::record(rows, kind, ticks);
                    });
                }
                continue;
            }
            (
                Channel::SpaceProductionPercent
                | Channel::ProjectProductionPercent
                | Channel::GrowthPercent,
                _,
            ) => {}
            _ => continue,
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
    crate::economy::power::building_change(r, w, city, change);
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
            crate::diplomacy::agendas::structure(r, w, city);
            let b = r.building(k);
            if b.power_demand > 0 {
                w.edit_city(city, |c| c.power_consumer_changed(k));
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
    crate::diplomacy::agendas::structure(r, w, city);
    site_loss(r, w, city, |w| w.remove_city_building(city, k));
}
