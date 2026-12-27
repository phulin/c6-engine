//! Operations owned by city-states and Free Cities. Only the observer's
//! sightings persist between turns. Targets are checked again before action.
use super::{NpcOperation, NpcOperation::*};
use c6_core::{CityId, PlayerId, PlotId, UnitId, UnitKind};
use c6_rules::{AttackMode, Domain, MilitaryFormation, barbarians::RecruitTag};
use c6_sim::MovementOrder;
use c6_sim::movement::{SpatialQueries, SpatialScratch};
use c6_state::{City, PlayerKind, Unit};
use c6_view::PlayerView;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;
mod defense;
mod threat;
pub(super) use threat::{Assessment, Reviews};
mod standing;
pub(super) use defense::Controllers;
pub(super) use standing::StandingArmy;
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
    for (id, u) in v.units_in_slot_order() {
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

pub(super) fn strength(v: &PlayerView<'_>, s: &Sighting) -> i32 {
    let d = v.rules().unit(s.kind);
    let bonus = match s.formation {
        MilitaryFormation::Single => 0,
        MilitaryFormation::Corps => 10,
        MilitaryFormation::Army => 17,
    };
    i32::from(d.melee.max(d.ranged)) + bonus - (f32::from(s.damage) * 10.0 * 0.01) as i32
}

pub(super) struct Home<'a> {
    city: &'a City,
    priority: i32,
    threat: Option<PlotId>,
    defenders: usize,
    under_attack: bool,
}

impl Home<'_> {
    pub(super) fn priority(&self) -> Option<i32> {
        self.threat.map(|_| self.priority)
    }
    pub(super) fn defensive(&self) -> bool {
        self.threat.is_some() && (self.city.hp < self.city.max_hp || self.under_attack)
    }
}

/// CityBuild::CalculateIsUnderThreat supplies both the defense tree and
/// queue review. Reports are sorted by player, type and unit ID.
pub(super) fn assess<'a>(v: &PlayerView<'_>, city: &'a City, army: &[Sighting]) -> Home<'a> {
    assess_with_operations(v, city, army, &[])
}

fn assess_with_operations<'a>(
    v: &PlayerView<'_>,
    city: &'a City,
    army: &[Sighting],
    operations: &[NpcOperation],
) -> Home<'a> {
    let capital = v.player().capital == city.id;
    let mut home = Home {
        city,
        priority: -1,
        threat: None,
        defenders: usize::from(!capital || city.population > 4)
            + usize::from(city.districts.len() > 3),
        under_attack: false,
    };
    let mut profile = None;
    for reports in army.chunk_by(|a, b| a.owner == b.owner) {
        let owner = reports[0].owner;
        let side = reports[0].side;
        let barbarian = side == PlayerKind::Barbarian;
        let major = side == PlayerKind::Major;
        let war = v.is_at_war(owner) && !barbarian;
        if owner == v.actor()
            || !(major || barbarian || war)
            // Military::HasActiveOperationAgainst accepts recruiting
            // operations, but ignores those with no designated enemy.
            || city.hp == city.max_hp && operations.iter().any(|op|
                matches!(op, Assault(f) if f.proposal.enemy == owner && v.distance(city.plot, f.proposal.plot) <= 5))
            || v.relation(owner).is_some_and(|r| r.friendship)
            || v.has_met(owner) && !v.iter_known_players().any(|(id, _, _)| id == owner)
        {
            continue;
        }
        let mut close = 0;
        let mut pressure = 0;
        let mut total = 0;
        let mut nearest = None;
        for s in reports.iter().filter(|s| s.age <= 2) {
            let distance = v.distance(city.plot, s.plot);
            if distance > if major { 5 } else { 3 } {
                continue;
            }
            // GetArmyAt includes wounds and formation in its positive
            // strength gate. The subsequent pressure uses type counts.
            total += strength(v, s);
            let def = v.rules().unit(s.kind);
            if !def.is_combat() {
                continue;
            }
            let combat = def.ranged.max(def.melee);
            if distance <= 2 && combat >= 5 {
                close += 1;
            }
            let (defense, _) =
                *profile.get_or_insert_with(|| v.own_city_threat_profile(city.id).unwrap());
            let rating = i32::from(if def.bombard > 0 {
                combat.max(def.bombard + 20)
            } else {
                combat
            });
            if !def.flags.explorer
                && !(barbarian && def.recruit_tags.contains(RecruitTag::AntiCavalry))
                && (def.bombard > 0
                    || def.ranged > 0 && rating > defense - 15
                    || rating > defense - 5)
            {
                pressure += rating;
            }
            nearest = Some(nearest.map_or((distance, s.plot), |best| {
                std::cmp::min(best, (distance, s.plot))
            }));
        }
        if total <= 0 || nearest.is_none() {
            continue;
        }
        let (defense, bonus_q8) = profile.unwrap();
        let can_war = war || barbarian || v.denounced_either_way(owner);
        // The attack flag persists across armies during this city review.
        home.under_attack |= close > 2;
        if war && home.under_attack
            || (pressure - defense) * 256
                >= if can_war {
                    5 * 256
                } else {
                    (20 * 256).max(bonus_q8)
                }
        {
            home.priority = if can_war {
                2 + i32::from(city.districts.len() > 2)
                    + 2 * i32::from(capital)
                    + i32::from(v.owns_wonder_in(city.id))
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
    let mut guard = None;
    let (mut incumbent_melee, mut incumbent_ranged) = (0, 0);
    let (mut melee, mut ranged) = (0, 0);
    let mut best = None;
    for (i, u) in available.iter().enumerate() {
        let weapon = |mode| v.observed_weapon(u.id, mode).unwrap_or(0);
        let strength = weapon(AttackMode::Melee);
        let shot = weapon(AttackMode::Ranged);
        let bombard = weapon(AttackMode::Bombard) - 5;
        if u.plot == home_plot {
            guard = Some(i);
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
        // The planner admits transit through an occupied center. It
        // checks the approach and reciprocal swap only during execution.
        if !q.reach(u.id, 1).iter().any(|a| a.plot == home_plot)
            && !v.units_in_slot_order().any(|(_, occupant)| {
                occupant.plot == home_plot
                    && v.rules().unit(occupant.kind).stack_bit()
                        == v.rules().unit(u.kind).stack_bit()
                    && swap_approach(v, q, u, occupant).is_some()
            })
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
    standing: &StandingArmy,
    v: &PlayerView<'_>,
    ops: &mut Vec<NpcOperation>,
    memory: &mut Vec<Sighting>,
    defenses: &mut Vec<KnownCity>,
    priorities: &mut Controllers,
    activation: &super::Activation,
    scratch: &mut SpatialScratch,
) {
    observe(v, memory, true);
    retaliation::observe_cities(v, defenses);
    allocate(
        standing, v, ops, memory, defenses, priorities, activation, scratch, None,
    );
}

pub(super) fn allocate(
    standing: &StandingArmy,
    v: &PlayerView<'_>,
    ops: &mut Vec<NpcOperation>,
    memory: &[Sighting],
    defenses: &[KnownCity],
    priorities: &mut Controllers,
    activation: &super::Activation,
    scratch: &mut SpatialScratch,
    reviews: Option<&Reviews>,
) {
    let previous = std::mem::take(ops);
    let mut homes: Vec<_> = v
        .cities_in_slot_order()
        .filter_map(|(_, c)| {
            if let Some(reviews) = reviews {
                return reviews.get(c).map(|r| r.home(c));
            }
            let home = assess_with_operations(v, c, memory, &previous);
            if v.player().kind == PlayerKind::CityState {
                priorities.check_threat(v, c, home.priority());
            }
            Some(home)
        })
        .collect();
    if homes.is_empty() {
        // Losing every city does not reset the player-local allocator.
        return;
    }
    let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));

    let mut troops: Vec<_> = v
        .units_in_slot_order()
        .filter_map(|(_, u)| (!u.movement.is_zero() && activation.available(u.id)).then_some(u))
        .collect();
    if v.player().kind == PlayerKind::CityState {
        defense::allocate(
            v,
            &homes,
            memory,
            defenses,
            &previous,
            priorities,
            &mut troops,
            ops,
            &mut q,
        );
        standing.available(v, &troops, ops);
        *scratch = q.into_scratch(None);
        return;
    }
    homes.sort_by_key(|h| Reverse((h.priority, h.defenders)));
    if v.player().kind == PlayerKind::FreeCities {
        retaliation::recruit(
            v,
            ops,
            &previous,
            memory,
            defenses,
            priorities,
            &mut troops,
            &mut q,
        );
    }
    troops.retain(|u| {
        let d = v.rules().unit(u.kind);
        d.domain == Domain::Land && d.is_combat() && !u.embarked
    });
    if v.player().kind == PlayerKind::FreeCities {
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
    loop {
        let super::tactics::Progress::Garrison(cursor) = &mut activation.progress else {
            return None;
        };
        let op = ops.get(*cursor)?;
        *cursor += 1;
        let &Garrison { home_plot, unit } = op else {
            continue;
        };
        if v.player().kind == PlayerKind::CityState && NpcOperation::defender(ops, unit) {
            continue;
        }
        if let Some(order) = place(v, ops, scratch, activation, home_plot, unit) {
            return Some(order);
        }
    }
}

/// Protection or another city's move may have changed which member is
/// in the center. Revisit the controller's units in player order before
/// consulting the plot for a guard assigned to a different controller.
pub(super) fn station(
    standing: &mut StandingArmy,
    v: &PlayerView<'_>,
    ops: &mut Vec<NpcOperation>,
    scratch: &mut SpatialScratch,
    activation: &mut super::Activation,
    home: PlotId,
    fortify: bool,
) -> Option<MovementOrder> {
    let old = ops.iter().find_map(|op| match op {
        Garrison { home_plot, unit } if *home_plot == home => Some(*unit),
        _ => None,
    });
    let units = ops.iter().find_map(|op| match op {
        Relief {
            home_plot, units, ..
        } if *home_plot == home => Some(units),
        _ => None,
    })?;
    let mut members = v
        .units_in_slot_order()
        .filter_map(|(id, u)| (Some(id) == old || units.contains(&id)).then_some(u))
        .collect::<Vec<_>>();
    if members.is_empty() {
        return None;
    }
    let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
    ops.retain(|op| !matches!(op,Garrison{home_plot,..} if *home_plot==home));
    let index = ops.len();
    reserve_garrison(v, home, &mut members, ops, &mut q);
    *scratch = q.into_scratch(None);
    let chosen = match ops.get(index) {
        Some(Garrison { unit, .. }) => Some(*unit),
        _ => None,
    };
    if let Some(Relief { units, .. }) = ops
        .iter_mut()
        .find(|op| matches!(op,Relief{home_plot,..} if *home_plot==home))
    {
        units.clear();
        units.extend(members.iter().map(|u| u.id));
    }
    let incumbent = v.units_in_slot_order().find_map(|(id, u)| {
        (u.plot == home
            && v.rules().unit(u.kind).is_combat()
            && v.rules().unit(u.kind).on_primary_layer())
        .then_some(id)
    });
    if let Some(old) = incumbent {
        standing.station(old, chosen.unwrap_or(old));
    }
    if let Some(unit) = chosen
        && v.own_unit(unit)?.plot != home
    {
        return place(v, ops, scratch, activation, home, unit);
    }
    let unit = chosen.or(incumbent)?;
    let u = v.own_unit(unit)?;
    if fortify
        && v.rules().unit(u.kind).range == 0
        && activation.available(unit)
        && !u.movement.is_zero()
    {
        activation.done.push(unit);
        if u.standing_order != c6_state::StandingOrder::Fortify && v.can_fortify(unit) {
            return Some(MovementOrder::FortifyUnit { unit });
        }
    }
    None
}

fn place(
    v: &PlayerView<'_>,
    ops: &[NpcOperation],
    scratch: &mut SpatialScratch,
    activation: &mut super::Activation,
    home_plot: PlotId,
    unit: UnitId,
) -> Option<MovementOrder> {
    let u = v.own_unit(unit)?;
    if u.movement.is_zero()
        || u.plot == home_plot
        || !activation.available(unit)
        || !v.cities_in_slot_order().any(|(_, c)| c.plot == home_plot)
    {
        return None;
    }
    if let Some((second, guard)) = v.units_in_slot_order().find(|(_, other)| {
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
        return None;
    }
    // OperationGarrisonCity finishes a non-ranged unit's moves on
    // arrival. An archer entering an empty city can still fire.
    let finish = v.observed_weapon(unit, AttackMode::Ranged).unwrap_or(0) == 0;
    if v.can_step(unit, home_plot) {
        if finish {
            activation.done.push(unit);
        }
        return Some(MovementOrder::MoveUnit {
            unit,
            to: home_plot,
        });
    }
    let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
    let reachable = q
        .reach(unit, 1)
        .iter()
        .any(|a| a.can_stop && a.plot == home_plot);
    *scratch = q.into_scratch(None);
    if reachable && v.can_queue_move_to(unit, home_plot) {
        if finish {
            activation.done.push(unit);
        }
        return Some(MovementOrder::MoveTo {
            unit,
            destination: home_plot,
        });
    }
    None
}

pub(super) fn mobilize(
    v: &PlayerView<'_>,
    ops: &[NpcOperation],
    cursor: &mut usize,
) -> Option<c6_sim::RaidOrder> {
    ops.iter().skip(*cursor).find_map(|op| {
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
    // The queue and entity IDs are in creation order. The XP2 checks
    // walk definition collections, independent of placement order.
    v.iter_city_construction(city.id)
        .filter_map(|item| {
            let key = match item {
                RepairDistrict(id) => (
                    0,
                    u16::from(
                        v.rules()
                            .district(v.own_district(id)?.kind)
                            .collection_index,
                    ),
                ),
                RepairBuilding(b) => (1, v.rules().building(b).collection_index),
                Building(b) if city.identity.independent.as_ref()?.walls.contains(&b) => {
                    (2, u16::MAX - v.rules().building(b).collection_index)
                }
                _ => return None,
            };
            Some((key, item))
        })
        .min_by_key(|&(key, _)| key)
        .map(|(_, item)| item)
}
