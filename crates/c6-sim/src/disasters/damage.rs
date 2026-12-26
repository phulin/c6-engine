//! XP2 rolls each damage row across all plots before advancing to the next.
//! The extended eruption ring instead rolls the whole table on each plot.
use c6_core::{ImprovementKind, PlotId};
use c6_rules::{
    CompiledRules, DistrictRole, Domain, FormationClass, GovernorPromotion,
    disasters::{Event, Severity, Source},
};
use c6_state::{GameState, StandingOrder, WorldMut, disasters::Occurrence};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Effect {
    Destroy,
    Improvement,
    District,
    Building,
    Population,
    Civilians,
    Land,
    Garrison,
    Walls,
}
use Effect::*;

pub(super) fn resolve(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    event: Event,
    targets: &[PlotId],
    record: &mut Occurrence,
) {
    let rows = [
        (Destroy, event.destruction),
        (Improvement, 100),
        (District, event.destruction),
        (Building, 100),
        (Population, event.casualties),
        (Civilians, event.casualties),
        (Land, 100),
        (Garrison, 100),
        (Walls, 100),
    ];
    let included =
        |kind| event.severity != Severity::Minor || matches!(kind, Improvement | Building);
    for (kind, chance) in rows {
        if !included(kind) {
            continue;
        }
        for &p in targets {
            let s = w.state();
            if event.source == Source::River
                && s.board()
                    .owner(p)
                    .and_then(|id| s.players().get(id))
                    .and_then(|p| r.leader(p.leader))
                    .is_some_and(|l| l.avoids_floods)
            {
                continue;
            }
            if w.gameplay_rng().below(100) < chance {
                apply(r, w, p, kind, event.damage, record);
            }
        }
    }
    if event.source != Source::Volcano || !w.state().climate().disasters.intensity.extra_range() {
        return;
    }
    for p in second_ring(w.state(), record.plot) {
        for (kind, chance) in rows {
            if !included(kind) {
                continue;
            }
            let chance = if event.severity == Severity::Extreme {
                chance * 30 / 100
            } else {
                0
            };
            if w.gameplay_rng().below(100) < chance {
                apply(r, w, p, kind, event.damage, record);
            }
        }
        if let Some(city) = w.state().board().city_owner(p) {
            crate::economy::reassign_citizens(r, w, city);
        }
    }
}

fn second_ring(s: &GameState, center: PlotId) -> Vec<PlotId> {
    let b = s.board();
    let g = b.geometry();
    let origin = g.coord(center);
    let mut plots = Vec::with_capacity(12);
    for dx in -2_i32..=2 {
        for dy in -2_i32..=2 {
            let y = i32::from(origin.y) + dy;
            if (dx + dy).abs() > 2 || !(0..i32::from(g.height())).contains(&y) {
                continue;
            }
            let mut x = i32::from(origin.x) - i32::from(origin.y) / 2 + dx + y / 2;
            if g.wrap_x() {
                x = x.rem_euclid(i32::from(g.width()));
            }
            if let Some(p) = g.plot_at(x as u16, y as u16)
                && g.distance(center, p) == 2
                && (b.is_passable_land(p) || b.is_navigable_water(p))
            {
                plots.push(p);
            }
        }
    }
    plots
}

fn apply(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    p: PlotId,
    kind: Effect,
    base: i16,
    record: &mut Occurrence,
) {
    if matches!(kind, Land | Civilians) {
        record.units_lost += units(r, w, p, kind == Civilians, base);
        return;
    }
    let s = w.state();
    let b = s.board();
    let Some(city) = b.city_owner(p).and_then(|id| s.cities().get(id)) else {
        return;
    };
    let id = city.id;
    if kind == Population {
        if city.population > 1 {
            crate::progression::religion::benefits::change(r, w, id, |c| c.population -= 1);
            record.population_lost += 1;
        }
        return;
    }
    if s.players().get(city.owner).is_some_and(|owner| {
        owner.has_established_promotion(id, GovernorPromotion::ReinforcedMaterials)
    }) {
        return;
    }
    if matches!(kind, Destroy | Improvement) {
        if let Some(k) = b.improvement(p) {
            if kind == Destroy && !r.improvement(k).disaster_resistant {
                w.set_improvement(p, ImprovementKind::NONE);
            } else {
                w.set_improvement_pillaged(p, true);
            }
        }
        return;
    }
    let Some(d) = b.district(p).and_then(|id| s.districts().get(id)) else {
        return;
    };
    let district = d.id;
    let center = r.district(d.kind).role == DistrictRole::Center;
    match kind {
        Building => {
            if let Some(k) = crate::economy::actions::pillageable_building(r, city, d)
                && r.building(k).pillageable
            {
                w.pillage_building(id, k);
            }
        }
        District if b.wonder_site(p).is_none() && b.wonder(p).is_none() => {
            super::pillage_district(r, w, district)
        }
        Garrison | Walls if d.completed => {
            let wall = kind == Walls;
            let eligible = match (wall, center) {
                (true, true) => city.outer_hp > 0,
                (false, true) => city.max_hp > 0,
                (true, false) => d.outer_hp > 0,
                (false, false) => d.max_hp > 0,
            };
            if eligible {
                let loss = base + w.gameplay_rng().below(20) as i16;
                let reduce = |hp: &mut i16| *hp = (*hp - loss).max(0);
                if center {
                    w.edit_city(id, |c| {
                        reduce(if wall { &mut c.outer_hp } else { &mut c.hp })
                    });
                } else {
                    w.edit_district(district, |d| {
                        reduce(if wall { &mut d.outer_hp } else { &mut d.hp })
                    });
                }
            }
        }
        _ => {}
    }
}

fn units(r: &CompiledRules, w: &mut WorldMut<'_>, p: PlotId, civilians: bool, base: i16) -> u32 {
    let mut targets: Vec<_> = w
        .state()
        .units()
        .iter()
        .filter_map(|(id, u)| {
            if u.plot != p {
                return None;
            }
            let def = r.unit(u.kind);
            let civilian = def.formation == FormationClass::Civilian;
            let hit = if civilians {
                civilian && !def.great_person
            } else {
                !civilian && def.domain == Domain::Land
            };
            hit.then_some((id, u.hp))
        })
        .collect();
    targets.sort_unstable_by_key(|&(id, _)| w.state().arrival_order(id));
    let mut killed = 0;
    for (id, hp) in targets {
        let damage = if civilians {
            hp
        } else {
            base + w.gameplay_rng().below(20) as i16
        };
        if damage >= hp {
            w.remove_unit(id);
            killed += 1;
        } else {
            w.take_waypoints(id);
            w.edit_unit(id, |u| {
                u.hp -= damage;
                u.standing_order = StandingOrder::None;
                u.fortified_turns = 0;
            });
        }
    }
    killed
}
