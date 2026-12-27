//! Operations owned by city-states and Free Cities. Only the observer's
//! sightings persist between turns. Targets are checked again before action.
use super::{NpcOperation, NpcOperation::*};
use c6_core::{PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{AttackMode, Domain, UnitClass};
use c6_sim::MovementOrder;
use c6_sim::movement::{SpatialQueries, SpatialScratch};
use c6_state::{City, PlayerKind, Unit};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
mod retaliation;
pub(super) use retaliation::KnownCity;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sighting {
    pub(super) damage: i16,
    pub(super) formation: c6_rules::MilitaryFormation,
    pub(super) age: u8,
    pub(super) owner: PlayerId,
    pub(super) side: PlayerKind,
    pub(super) unit: UnitId,
    pub(super) kind: UnitKind,
    pub(super) plot: PlotId,
}

impl Sighting {
    /// Observed position and number of observer activations since the sighting.
    pub fn last_seen(&self) -> (PlotId, u8) {
        (self.plot, self.age)
    }
    pub fn owner(&self) -> PlayerId {
        self.owner
    }
    pub fn unit(&self) -> UnitId {
        self.unit
    }
    pub fn kind(&self) -> UnitKind {
        self.kind
    }
    fn key(&self) -> (PlayerId, UnitKind, UnitId) {
        (self.owner, self.kind, self.unit)
    }
}

/// ArmyKnowledge retains a separate entry for each observed type of
/// a unit. Seeing its old plot empty does not invalidate the report.
pub(super) fn observe(v: &PlayerView<'_>, memory: &mut Vec<Sighting>, activation: bool) {
    let observer = v.actor();
    if activation {
        memory.retain_mut(|s| {
            s.age = s.age.saturating_add(1);
            s.age <= 21
        });
    }
    let mut remember = |owner, side, unit, kind, plot, age, damage, formation| {
        let seen = Sighting {
            damage,
            formation,
            owner,
            side,
            unit,
            kind,
            plot,
            age,
        };
        match memory.binary_search_by_key(&seen.key(), Sighting::key) {
            Ok(i) => memory[i] = seen,
            Err(i) => memory.insert(i, seen),
        }
    };
    // Between activations, the damage signal is received before the
    // knowledge tick. A fresh visible sighting below supersedes the signal.
    if activation {
        for e in v.combat_contacts() {
            remember(
                e.owner,
                e.side,
                e.unit,
                e.kind,
                e.plot,
                1,
                e.damage,
                e.formation,
            );
        }
    }
    for (u, side) in v.iter_visible_forces() {
        let d = v.rules().unit(u.kind);
        if d.on_primary_layer() {
            remember(
                u.owner,
                side,
                u.id,
                u.kind,
                u.plot,
                0,
                Unit::MAX_HP - u.hp,
                u.formation,
            );
        }
    }
    for (id, u) in v.owned_units() {
        let d = v.rules().unit(u.kind);
        if d.on_primary_layer() {
            remember(
                observer,
                v.player().kind,
                id,
                u.kind,
                u.plot,
                0,
                Unit::MAX_HP - u.hp,
                u.formation,
            );
        }
    }
}

struct Home<'a> {
    city: &'a City,
    priority: i32,
    threat: Option<PlotId>,
    defenders: usize,
}

fn assess<'a>(v: &PlayerView<'_>, city: &'a City, army: &[Sighting]) -> Home<'a> {
    let capital = v.player().capital == city.id;
    let mut home = Home {
        city,
        priority: -1,
        threat: None,
        defenders: usize::from(!capital || city.population > 4)
            + usize::from(city.districts.len() > 3),
    };
    let mut forces = army
        .iter()
        .filter(|s| s.owner != v.actor() && s.age <= 2 && v.rules().unit(s.kind).is_combat())
        .peekable();
    if forces.peek().is_none() {
        return home;
    }
    let (defense, bonus) = v.own_city_defense_profile(city.id).unwrap();
    // CityBuild evaluates each army separately. Three nearby troops count
    // even when their individual strength falls short of the normal test.
    while let Some(first) = forces.next() {
        let owner = first.owner;
        let barbarian = first.side == PlayerKind::Barbarian;
        let war = v.is_at_war(owner) && !barbarian;
        let can_war = war || barbarian || v.denounced_either_way(owner);
        let major = first.side == PlayerKind::Major;
        let mut close = 0;
        let mut strength = 0;
        let mut nearest = None;
        let mut sighting = Some(first);
        while let Some(s) = sighting {
            sighting = forces.next_if(|other| other.owner == owner);
            let distance = v.distance(city.plot, s.plot);
            if distance > if major { 5 } else { 3 } {
                continue;
            }
            let def = v.rules().unit(s.kind);
            let combat = def.ranged.max(def.melee);
            if distance <= 2 && combat >= 5 {
                close += 1;
            }
            let rating = i32::from(if def.bombard > 0 {
                combat.max(def.bombard + 20)
            } else {
                combat
            });
            if def.promotion_class != UnitClass::Recon
                && !(barbarian && def.promotion_class == UnitClass::AntiCavalry)
                && (def.bombard > 0
                    || def.ranged > 0 && rating > defense - 15
                    || rating > defense - 5)
            {
                strength += rating;
            }
            nearest = Some(nearest.map_or((distance, s.plot), |best| {
                std::cmp::min(best, (distance, s.plot))
            }));
        }
        if (!major && !barbarian && !war) || v.relation(owner).is_some_and(|r| r.friendship) {
            continue;
        }
        if war && close > 2 || strength >= defense + if can_war { 5 } else { 20.max(bonus) } {
            let wonder = city
                .territory
                .iter()
                .any(|&plot| v.remembered_plot(plot).is_some_and(|p| p.wonder.is_some()));
            home.priority = if can_war {
                2 + i32::from(city.districts.len() > 2)
                    + 2 * i32::from(capital)
                    + i32::from(wonder)
                    + i32::from(city.population / 5)
            } else {
                1
            };
            home.threat = nearest.map(|(_, plot)| plot);
            break;
        }
    }
    home
}

// Planning::CanReach(target, 1, true, 1) accepts a stop on the
// adjacent ring only when some movement remains for the swap.
fn swap_approach(
    v: &PlayerView<'_>,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    guard: &Unit,
) -> Option<PlotId> {
    if u.escort.is_some()
        || guard.escort.is_some()
        || guard.movement.is_zero()
        || u.movement.is_zero()
    {
        return None;
    }
    if v.distance(guard.plot, u.plot) == 1 {
        return v.can_swap_units(u.id, guard.id).then_some(u.plot);
    }
    q.reach(u.id, 1)
        .iter()
        .find(|a| {
            a.can_stop
                && !a.remaining.is_zero()
                && v.distance(a.plot, guard.plot) == 1
                && v.can_step(guard.id, a.plot)
        })
        .map(|a| a.plot)
}

fn reserve_garrison(
    v: &PlayerView<'_>,
    home_plot: PlotId,
    available: &mut Vec<&Unit>,
    ops: &mut Vec<NpcOperation>,
    q: &mut SpatialQueries<'_>,
) {
    let guard = available.iter().position(|u| u.plot == home_plot);
    let (mut incumbent_melee, mut incumbent_ranged) = (0, 0);
    let (mut melee, mut ranged) = (0, 0);
    let mut best = None;
    for (i, u) in available.iter().enumerate() {
        let weapon = |mode| v.observed_weapon(u.id, mode).unwrap_or(0);
        let strength = weapon(AttackMode::Melee);
        let shot = weapon(AttackMode::Ranged);
        let bombard = weapon(AttackMode::Bombard) - 5;
        if Some(i) == guard {
            incumbent_melee = strength;
            incumbent_ranged = shot.max(bombard);
            continue;
        }
        let direct = shot > ranged && shot > incumbent_ranged;
        let siege = bombard > ranged && incumbent_ranged == 0;
        let stronger = strength > melee && strength > incumbent_melee;
        if !(direct || siege || stronger) || u.movement.is_zero() {
            continue;
        }
        if let Some(j) = guard {
            if swap_approach(v, q, u, available[j]).is_none() {
                continue;
            }
        } else if !q
            .reach(u.id, 1)
            .iter()
            .any(|a| a.can_stop && a.plot == home_plot)
        {
            continue;
        }
        if direct || siege {
            ranged = if direct { shot } else { bombard };
            best = Some(i);
        }
        // Record the strongest challenger, but the first eligible melee
        // unit keeps its assignment until a ranged weapon displaces it.
        if stronger {
            melee = strength;
            if best.is_none() && ranged == 0 && incumbent_ranged == 0 {
                best = Some(i);
            }
        }
    }
    if guard.is_some()
        && incumbent_ranged >= ranged
        && (incumbent_ranged > 0 || incumbent_melee >= melee)
    {
        best = guard;
    }
    if let Some(index) = best {
        let unit = available.remove(index).id;
        ops.push(Garrison { home_plot, unit });
    }
}

pub(super) fn plan(
    v: &PlayerView<'_>,
    ops: &mut Vec<NpcOperation>,
    memory: &mut Vec<Sighting>,
    defenses: &mut Vec<KnownCity>,
    activation: &super::Activation,
    scratch: &mut SpatialScratch,
) {
    let previous = if v.player().kind == PlayerKind::FreeCities {
        std::mem::take(ops)
    } else {
        ops.clear();
        Vec::new()
    };
    observe(v, memory, true);
    let mut homes: Vec<_> = v
        .owned_cities()
        .map(|(_, c)| assess(v, c, memory))
        .collect();
    if homes.is_empty() {
        return;
    }
    let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
    homes.sort_by_key(|h| Reverse((h.priority, h.defenders)));
    let mut troops: Vec<_> = v
        .owned_units()
        .filter_map(|(_, u)| {
            let d = v.rules().unit(u.kind);
            (d.domain == Domain::Land && d.is_combat() && !u.embarked && activation.available(u.id))
                .then_some(u)
        })
        .collect();
    if v.player().kind == PlayerKind::FreeCities {
        retaliation::recruit(v, ops, &previous, memory, defenses, &mut troops, &mut q);
    }
    for h in homes
        .iter()
        .filter(|h| h.threat.is_some() || h.defenders > 0)
    {
        reserve_garrison(v, h.city.plot, &mut troops, ops, &mut q);
    }
    for h in &homes {
        let home_plot = h.city.plot;
        let Some(threat) = h.threat else {
            continue;
        };
        let units = troops
            .extract_if(.., |u| {
                homes
                    .iter()
                    .filter(|other| other.threat.is_some())
                    .min_by_key(|other| v.distance(u.plot, other.city.plot))
                    .is_some_and(|other| other.city.id == h.city.id)
            })
            .map(|u| u.id)
            .collect::<Vec<_>>();
        if !units.is_empty() {
            ops.push(Relief {
                home_plot,
                threat,
                units,
            });
        }
    }
    for h in homes
        .iter()
        .filter(|h| h.threat.is_none() && h.defenders == 0)
    {
        reserve_garrison(v, h.city.plot, &mut troops, ops, &mut q);
    }
    for h in &homes {
        let units = troops
            .iter()
            .filter(|u| {
                homes
                    .iter()
                    .min_by_key(|other| v.distance(u.plot, other.city.plot))
                    .is_some_and(|other| other.city.id == h.city.id)
            })
            .map(|u| u.id)
            .collect::<Vec<_>>();
        if !units.is_empty() {
            ops.push(DefendHome {
                home_plot: h.city.plot,
                units,
            });
        }
    }
    *scratch = q.into_scratch(None);
}

pub(super) fn garrison_move(
    v: &PlayerView<'_>,
    ops: &[NpcOperation],
    scratch: &mut SpatialScratch,
    activation: &mut super::Activation,
) -> Option<MovementOrder> {
    while let super::tactics::Progress::Garrison(cursor) = &mut activation.progress {
        let op = ops.get(*cursor)?;
        *cursor += 1;
        let &Garrison { home_plot, unit } = op else {
            continue;
        };
        let Some(u) = v.own_unit(unit) else {
            continue;
        };
        if u.movement.is_zero() || u.plot == home_plot {
            continue;
        }
        if let Some((second, guard)) = v.owned_units().find(|(_, other)| {
            other.plot == home_plot
                && v.rules().unit(other.kind).stack_bit() == v.rules().unit(u.kind).stack_bit()
        }) {
            if v.can_swap_units(unit, second) {
                activation.done.extend([unit, second]);
                return Some(MovementOrder::SwapUnits {
                    first: unit,
                    second,
                });
            }
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            let stop = swap_approach(v, &mut q, u, guard);
            *scratch = q.into_scratch(None);
            if let Some(to) = stop {
                activation.approach_garrison(v, ops, unit, to, guard);
                return Some(MovementOrder::MoveTo {
                    unit,
                    destination: to,
                });
            }
            continue;
        }
        if v.can_step(unit, home_plot) {
            return Some(MovementOrder::MoveUnit {
                unit,
                to: home_plot,
            });
        }
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let reachable = q.reach(unit, 1).iter().any(|a| a.plot == home_plot);
        *scratch = q.into_scratch(None);
        if reachable {
            return Some(MovementOrder::MoveTo {
                unit,
                destination: home_plot,
            });
        }
    }
    None
}

pub(super) fn mobilize(
    v: &PlayerView<'_>,
    ops: &[NpcOperation],
    cursor: &mut usize,
) -> Option<c6_sim::RaidOrder> {
    ops[*cursor..].iter().find_map(|op| {
        *cursor += 1;
        let FreeCityAssault {
            home_city, units, ..
        } = op
        else {
            return None;
        };
        let city = v.own_city(*home_city)?;
        let raid = city.identity.independent.as_ref()?.retaliation.as_ref()?;
        raid.members
            .is_none()
            .then(|| c6_sim::RaidOrder::MobilizeFreeCity {
                city: *home_city,
                units: units.clone(),
            })
    })
}

/// FreeCities::OnTurnActivate repairs a district before a building and
/// only then builds the last eligible wall inherited from the prior owner.
pub(super) fn production(v: &PlayerView<'_>, city: &City) -> Option<c6_state::ProductionItem> {
    use c6_state::ProductionItem::*;
    let mut wall = None;
    for item in v.iter_city_construction(city.id) {
        match item {
            RepairDistrict(_) | RepairBuilding(_) => return Some(item),
            Building(b)
                if city
                    .identity
                    .independent
                    .as_ref()
                    .is_some_and(|f| f.walls.contains(&b)) =>
            {
                wall = Some(item)
            }
            _ => {}
        }
    }
    wall
}
