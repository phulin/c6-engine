//! XP2 Free Cities retain the previous city's build options through one
//! period of independence. Their reinforcement clock is per city.
use crate::WorldMut;
use crate::state::{GameState, PlayerKind, ProductionItem, entities::FreeCity};
use crate::{combat, economy, movement, visibility};
use c6_core::{CityId, PlayerId, UnitId};
use c6_rules::barbarians::RecruitTag;
use std::cmp::Reverse;

/// OnCityTransferred runs while the old districts and units still occupy
/// their plots. In particular, a removed district cannot host a defender.
pub(super) fn establish(w: &mut WorldMut<'_>, id: CityId, owner: PlayerId) {
    let r = w.rules();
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
            || !economy::inherited_option(s, id, ProductionItem::Unit(kind))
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
    for d in r.available_buildings() {
        if d.outer_defense_hp > 0
            && economy::inherited_option(s, id, ProductionItem::Building(d.kind))
        {
            f.walls.push(d.kind);
        }
    }
    spawn(w, owner, id, &mut f, 0, 2);
    w.set_city_identity_independent(id, Some(Box::new(f)));
}

fn spawn(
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
                    u.plot == p && w.rules().unit(u.kind).on_primary_layer()
                })
        })
        .take(count)
        .collect::<Vec<_>>();
    for plot in plots {
        f.roster
            .push(crate::world::spawn_unit(w, owner, kind, plot, None));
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
    let force = w.take_city_independent(city).unwrap();
    for id in force.roster {
        if w.state().units().get(id).is_some_and(|u| u.owner == owner) {
            w.delay_unit_death(id);
        }
    }
}

fn needs_repair(state: &crate::state::GameState, city: CityId) -> bool {
    let r = state.rules();

    let c = state.cities().get(city).unwrap();
    let b = state.board();
    let g = b.geometry();
    if !g
        .city_plots(c.plot)
        .any(|p| b.improvement(p).is_some() && b.is_improvement_pillaged(p))
    {
        return false;
    }
    // Targets::PrioritizeUnitsNearMyCities. Count combatants and unescorted support units
    // that threaten one of our cities, within five of the repair site.
    let player = state.players().get(c.owner).unwrap();
    !visibility::observed_units(state, player).any(|(u, plot)| {
        let d = r.unit(u.kind);
        let support = d.formation == c6_rules::FormationClass::Support
            && !state.units_at(plot).any(|id| {
                id != u.id
                    && r.unit(state.units().get(id).unwrap().kind)
                        .on_primary_layer()
            });
        if g.distance(c.plot, plot) >= 6
            || !(d.is_combat() || support)
            || !state.is_at_war(c.owner, u.owner)
        {
            return false;
        }
        player
            .cities
            .iter()
            .filter_map(|&id| state.cities().get(id))
            // Targets marks every owned district as TARGET_MY_CITY.
            .flat_map(|city| &city.districts)
            .filter_map(|&id| state.districts().get(id))
            .any(|district| {
                let distance = g.distance(district.plot, plot);
                if d.ranged > 0 || d.bombard > 0 {
                    distance
                        <= combat::observed_range(state, u, c6_rules::AttackMode::Ranged, c.owner)
                } else {
                    distance * 256 < 2 * movement::max_movement(state, u.id).q8()
                }
            })
    })
}

pub(crate) fn activate(w: &mut WorldMut<'_>, actor: PlayerId) {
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
                w.set_city_independent_retaliation_waiting(id, None);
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
            w.set_city_independent_retaliation_members(id, Some(live));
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
                let slot = if !builder && needs_repair(w.state(), id) {
                    3
                } else {
                    w.draw_gameplay_index(3)
                };
                // The periodic recruit arrives after unit refresh. Windows
                // finishes its moves during placement (Standard 43, 235833).
                // A missing recruit type or a crowded city may yield no unit.
                let first = f.roster.len();
                spawn(w, actor, id, &mut f, slot, 1);
                for &unit in &f.roster[first..] {
                    movement::finish_unit_moves(w, unit);
                }
                f.turns_since_unit = 0;
            }
        }
        w.set_city_identity_independent(id, Some(f));
        if let Some(order) = next_order(w.state(), id) {
            economy::queue::place_request(
                w,
                id,
                order,
                crate::state::QueuePlacement::Replace(0),
                None,
            );
        }
    }
}

// FreeCities::OnTurnActivate checks each queue before recruiting at the
// next city. Repair by definition order, then build the last inherited wall.
fn next_order(s: &GameState, id: CityId) -> Option<crate::state::ProductionOrder> {
    use ProductionItem::*;
    let city = s.cities().get(id)?;
    if !city.queue.is_empty() {
        return None;
    }
    let rules = s.rules();
    let districts = city.districts.iter().filter_map(|&d| s.districts().get(d));
    let allowed = |&item: &ProductionItem| economy::can_produce(s, id, item).is_ok();
    let item = districts
        .clone()
        .filter(|d| {
            d.pillaged
                && !districts
                    .clone()
                    .any(|other| other.kind == d.kind && !other.pillaged)
        })
        .filter(|d| allowed(&RepairDistrict(d.id)))
        .min_by_key(|d| rules.district(d.kind).collection_index)
        .map(|d| RepairDistrict(d.id))
        .or_else(|| {
            city.pillaged_buildings
                .iter_ones()
                .map(|i| &rules.buildings[i])
                .filter(|b| allowed(&RepairBuilding(b.kind)))
                .min_by_key(|b| b.collection_index)
                .map(|b| RepairBuilding(b.kind))
        })
        .or_else(|| {
            city.identity
                .independent
                .as_ref()?
                .walls
                .iter()
                .copied()
                .filter(|&k| allowed(&Building(k)))
                .max_by_key(|&k| rules.building(k).collection_index)
                .map(Building)
        })?;
    Some(crate::state::ProductionOrder {
        item,
        cost: economy::city_production_cost_hundredths(s, city, item),
        progress: 0,
        fraction: 0,
    })
}

pub(crate) fn can_mobilize(s: &GameState, actor: PlayerId, home: CityId, units: &[UnitId]) -> bool {
    let r = s.rules();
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
            < crate::state::entities::Retaliation::LIMIT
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
