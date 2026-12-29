//! XP2 Free Cities retain the previous city's build options through one
//! period of independence. Their reinforcement clock is per city.
use crate::{combat, economy, movement, visibility};
use c6_core::{CityId, PlayerId, UnitId};
use c6_rules::{CompiledRules, barbarians::RecruitTag};
use c6_state::{GameState, PlayerKind, ProductionItem, WorldMut, entities::FreeCity};
use std::cmp::Reverse;

/// OnCityTransferred runs while the old districts and units still occupy
/// their plots. In particular, a removed district cannot host a defender.
pub(super) fn establish(r: &CompiledRules, w: &mut WorldMut<'_>, id: CityId, owner: PlayerId) {
    let s = w.state();
    let mut f = FreeCity::default();
    let city = s.cities().get(id).unwrap();
    let p = s.players().get(city.owner).unwrap();
    let leader = r.leader(p.leader);
    // Evaluate the unit that the old owner could train. A replacement
    // unlocks its standard counterpart for the independent city.
    for d in &r.units {
        if d.flags.unique {
            continue;
        }
        let tag = |tag| d.recruit_tags.contains(tag);
        let slot = if tag(RecruitTag::Melee) {
            0
        } else if tag(RecruitTag::Ranged) {
            1
        } else if tag(RecruitTag::LightCavalry) {
            2
        } else if d.flags.can_improve && !d.flags.major_civ_only {
            3
        } else {
            continue;
        };
        let kind = leader.map_or(d.kind, |l| l.unit(d.kind));
        if r.unit(kind).flags.major_civ_only
            || !economy::inherited_option(r, s, id, ProductionItem::Unit(kind))
        {
            continue;
        }
        if f.recruits[slot].is_none_or(|k| {
            let old = r.unit(k);
            (d.melee, Reverse(d.collection_index)) > (old.melee, Reverse(old.collection_index))
        }) {
            f.recruits[slot] = Some(d.kind);
        }
    }
    for d in &r.buildings {
        if d.outer_defense_hp > 0
            && economy::inherited_option(r, s, id, ProductionItem::Building(d.kind))
        {
            f.walls.push(d.kind);
        }
    }
    spawn(r, w, owner, id, &mut f, 0, 2);
    w.edit_city(id, |c| c.identity.independent = Some(Box::new(f)));
}

fn spawn(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    owner: PlayerId,
    city: CityId,
    f: &mut FreeCity,
    slot: usize,
    count: usize,
) {
    let Some(kind) = f.recruits[slot] else { return };
    let c = w.state().cities().get(city).unwrap();
    let b = w.state().board();
    let plots = b
        .geometry()
        .neighborhood(c.plot, 3)
        .filter(|&p| {
            b.is_passable_land(p)
                // Both wonder sites and completed wonders have internal districts.
                && !b.has_structure(p)
                // Plot::GetUnitCount tracks layer zero. A passing trader or
                // religious unit can share the new defender's plot.
                && !w.state().units().iter().any(|(_, u)| {
                    u.plot == p && r.unit(u.kind).on_primary_layer()
                })
        })
        .take(count)
        .collect::<Vec<_>>();
    for plot in plots {
        f.roster
            .push(crate::world::spawn_unit(r, w, owner, kind, plot, None));
    }
}

pub(crate) fn disband(w: &mut WorldMut<'_>, city: CityId) {
    let Some(c) = w.state().cities().get(city) else {
        return;
    };
    let owner = c.owner;
    if c.identity.independent.is_none() {
        return;
    }
    let mut force = None;
    w.edit_city(city, |c| force = c.identity.independent.take());
    for id in force.unwrap().roster {
        if w.state().units().get(id).is_some_and(|u| u.owner == owner) {
            w.delay_unit_death(id);
        }
    }
}

fn needs_repair(r: &CompiledRules, s: &GameState, rt: &crate::SimRuntime, city: CityId) -> bool {
    let c = s.cities().get(city).unwrap();
    let b = s.board();
    let g = b.geometry();
    if !g
        .city_plots(c.plot)
        .any(|p| b.improvement(p).is_some() && b.is_improvement_pillaged(p))
    {
        return false;
    }
    // Targets::PrioritizeUnitsNearMyCities. Count only known combatants
    // that threaten one of our cities, within five of the repair site.
    let player = s.players().get(c.owner).unwrap();
    !visibility::observed_units(r, s, rt, player).any(|(u, plot)| {
        let d = r.unit(u.kind);
        if g.distance(c.plot, plot) >= 6 || !d.is_combat() || !s.is_at_war(c.owner, u.owner) {
            return false;
        }
        player
            .cities
            .iter()
            .filter_map(|&id| s.cities().get(id))
            // Targets marks every owned district as TARGET_MY_CITY.
            .flat_map(|city| &city.districts)
            .filter_map(|&id| s.districts().get(id))
            .any(|district| {
                let distance = g.distance(district.plot, plot);
                if d.ranged > 0 || d.bombard > 0 {
                    distance
                        <= combat::observed_range(
                            r,
                            s,
                            rt,
                            u,
                            c6_rules::AttackMode::Ranged,
                            c.owner,
                        )
                } else {
                    distance * 256 < 2 * movement::max_movement(r, s, u.id).q8()
                }
            })
    })
}

pub(crate) fn activate(
    r: &CompiledRules,
    w: &mut WorldMut<'_>,
    rt: &crate::SimRuntime,
    actor: PlayerId,
) {
    // A retaliation controller can recruit across the player's cities.
    // Resolve losses before counting idle units at ANY source city.
    let cities = w.state().players().get(actor).unwrap().cities.clone();
    let mut deployed = Vec::new();
    for &id in &cities {
        let s = w.state();
        let Some(raid) = s
            .cities()
            .get(id)
            .and_then(|c| c.identity.independent.as_ref())
            .and_then(|f| f.retaliation.as_ref())
        else {
            continue;
        };
        if let Some(uid) = raid.waiting {
            if s.units().get(uid).is_some_and(|u| u.owner == actor) {
                deployed.push(uid);
            } else {
                w.edit_city(id, |c| {
                    c.identity
                        .independent
                        .as_mut()
                        .unwrap()
                        .retaliation
                        .as_mut()
                        .unwrap()
                        .waiting = None;
                });
            }
            continue;
        }
        let Some(members) = &raid.members else {
            continue;
        };
        let live = members
            .iter()
            .copied()
            .filter(|&uid| s.units().get(uid).is_some_and(|u| u.owner == actor))
            .collect::<Vec<_>>();
        deployed.extend_from_slice(&live);
        if members.len() != live.len() {
            w.edit_city(id, |c| {
                c.identity
                    .independent
                    .as_mut()
                    .unwrap()
                    .retaliation
                    .as_mut()
                    .unwrap()
                    .members = Some(live)
            });
        }
    }
    for id in cities {
        let Some(mut f) = w
            .state()
            .cities()
            .get(id)
            .and_then(|c| c.identity.independent.clone())
        else {
            continue;
        };
        let s = w.state();
        f.roster
            .retain(|&uid| s.units().get(uid).is_some_and(|u| u.owner == actor));
        // The native post-increment compares with 4 before resetting.
        f.turns_since_unit = f.turns_since_unit.saturating_add(1);
        if f.turns_since_unit > 4 {
            let mut builder = false;
            let mut idle = 0;
            for &uid in &f.roster {
                if deployed.contains(&uid) {
                    continue;
                }
                if s.units().get(uid).unwrap().charges > 0 {
                    builder = true;
                } else {
                    idle += 1;
                }
            }
            if idle < 6 {
                let slot = if !builder && needs_repair(r, s, rt, id) {
                    3
                } else {
                    w.gameplay_rng().draw_index(3)
                };
                // The periodic recruit arrives after unit refresh. Windows
                // finishes its moves during placement (Standard 43, 235833).
                // A missing recruit type or a crowded city may yield no unit.
                let first = f.roster.len();
                spawn(r, w, actor, id, &mut f, slot, 1);
                for &unit in &f.roster[first..] {
                    movement::finish_unit_moves(w, unit);
                }
                f.turns_since_unit = 0;
            }
        }
        w.edit_city(id, |c| c.identity.independent = Some(f));
    }
}

pub(crate) fn can_mobilize(
    r: &CompiledRules,
    s: &GameState,
    actor: PlayerId,
    home: CityId,
    units: &[UnitId],
) -> bool {
    let Some(f) = s
        .cities()
        .get(home)
        .filter(|c| c.owner == actor)
        .and_then(|c| c.identity.independent.as_ref())
    else {
        return false;
    };
    let Some(raid) = &f.retaliation else {
        return false;
    };
    let Some(p) = s.players().get(actor) else {
        return false;
    };
    p.kind == PlayerKind::FreeCities
        && !raid.cancelled
        && raid.members.is_none()
        && p.cities
            .iter()
            .filter_map(|&id| {
                s.cities()
                    .get(id)?
                    .identity
                    .independent
                    .as_ref()?
                    .retaliation
                    .as_ref()
                    .filter(|r| !r.cancelled && r.members.is_some())
            })
            .count()
            < c6_state::entities::Retaliation::LIMIT
        && s.is_at_war(actor, raid.attacker)
        && s.cities()
            .get(raid.city)
            .is_some_and(|c| c.owner == raid.attacker)
        && !units.is_empty()
        && raid
            .waiting
            .is_none_or(|id| units.len() >= 2 && units[0] == id)
        && units.iter().enumerate().all(|(i, &id)| {
            !p.cities.iter().any(|&city| {
                s.cities()
                    .get(city)
                    .and_then(|c| c.identity.independent.as_ref())
                    .and_then(|f| f.retaliation.as_ref())
                    .is_some_and(|r| {
                        (city != home && r.waiting == Some(id))
                            || r.members.as_ref().is_some_and(|m| m.contains(&id))
                    })
            }) && !units[..i].contains(&id)
                && s.units().get(id).is_some_and(|u| {
                    u.owner == actor
                        && u.hp > 0
                        && (raid.waiting == Some(id) || p.can_recruit_assault(r.unit(u.kind)))
                })
        })
}
