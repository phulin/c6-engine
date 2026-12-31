//! Coordinate visible targets and occupied or reachable firing positions.
//! Each order is checked again against the observer's current view.
mod city;
mod independent;
pub(super) use city::Pass as AssaultPass;
pub(super) use independent::IndependentPass;
mod assault;
mod camps;
mod raiders;
pub(super) use camps::{CampPass, camp_strike};
pub(super) mod occupation;
mod pillage;
mod stages;
mod support;
pub(super) use pillage::FieldOrders;
mod plans;
mod volley;
use super::*;
use crate::npc::{NpcOperation, RaidPhase};
use c6_sim::combat::strikes::Site;
use c6_sim::state::PlayerKind;
use c6_view::{AttackOption, VisibleThreat};
pub(super) use plans::Plans;
use plans::Prediction;
pub(in crate::npc) use plans::Stop;
pub(super) use volley::Volley;

mod events;
pub(super) use events::CityPass;

fn strike_target(
    v: &PlayerView<'_>,
    site: Site,
    units: impl Iterator<Item = UnitId>,
) -> Option<UnitId> {
    // Simple City Tree's siege preference locks in only after a siege
    // unit actually improves the running best damage.
    let mut best = None;
    let mut preferred = false;
    let mut total = 0;
    let mut ordered = units.filter_map(|id| v.npc_threat(id)).collect::<Vec<_>>();
    ordered.sort_by_key(|t| t.unit.plot.index());
    for t in ordered {
        let id = t.unit.id;
        let siege = v.rules().unit(t.unit.kind).class == c6_rules::UnitClass::Siege;
        if preferred && !siege {
            continue;
        }
        let Some(f) = v.npc_strike_bid(site, id) else {
            continue;
        };
        let damage = i32::from(Unit::MAX_HP - t.unit.hp) + f.defender_damage;
        if damage > total {
            preferred = siege;
            total = damage;
            best = (f.defender_damage > 0).then_some(id);
        }
    }
    best.filter(|&id| v.forecast_strike(site, id).is_some())
}

// Relative order of the attack and promotion rows in the tactical lists.
// Barbarians capture civilians before medium priority, minors afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Priority {
    Assault,
    High,
    MinorSafety,
    BarbarianCapture,
    Plunder,
    Medium,
    Safety,
    Capture,
    Promotion,
    Formation,
    Low,
    Siege,
    Improve,
}

impl MinorSeat {
    pub(super) fn homeland_plunder(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        self.next_occupation(v, targets, q)
            .or_else(|| self.occupy_target(v, targets, q, Priority::Plunder, None))
    }
}
fn near_site(v: &PlayerView<'_>, t: VisibleThreat, p: PlotId) -> bool {
    let barb = v.player().kind == PlayerKind::Barbarian;
    let enemy = t.unit;
    let distance = v.distance(enemy.plot, p);
    if barb {
        distance <= 4 || t.reach.is_some_and(|r| distance <= r + 1)
    } else if let Some(range) = t.reach {
        distance <= range
    } else {
        c6_core::MovementPoints::from_whole(distance).q8() < 2 * t.max_movement.q8()
    }
}
pub(super) fn high_priority(v: &PlayerView<'_>, t: VisibleThreat) -> bool {
    let barb = v.player().kind == PlayerKind::Barbarian;
    let near = |p| near_site(v, t, p);
    if barb {
        v.own_camps().any(near)
    } else {
        v.owned_district_plots().any(near)
    }
}

fn priority(v: &PlayerView<'_>, t: VisibleThreat) -> Priority {
    let barb = v.player().kind == PlayerKind::Barbarian;
    let enemy = t.unit;
    let def = v.rules().unit(enemy.kind);
    if !def.is_combat() && def.formation != c6_rules::FormationClass::Support {
        return if barb {
            Priority::BarbarianCapture
        } else {
            Priority::Capture
        };
    }
    if high_priority(v, t) {
        Priority::High
    } else if (!barb
        && v.visible_allied_district_plots()
            .any(|p| near_site(v, t, p)))
        || t.npc_escort_priority
    {
        Priority::Medium
    } else {
        Priority::Low
    }
}

#[derive(Clone, Copy)]
pub(super) struct Shot {
    attack_turn: u32,
    enter: bool,
    guard: bool,
    max_hp: i16,
    start: PlotId,
    origin: PlotId,
    unit: UnitId,
    hp: i16,
    pub(super) target: CombatTarget,
    target_plot: PlotId,
    target_hp: i16,
    mode: AttackMode,
    damage: i32,
    barbarian: bool,
    priority: Priority,
}

// Operation Attack Units precedes pillage in Raid City, and siege
// deployment in the Free Cities operation.
fn nearby_group<'a>(order: &TacticalOrder<'a>) -> Option<&'a [UnitId]> {
    match order {
        CityAssault(f) => Some(&f.units),
        FreeCityAssault { units, .. }
        | RaidCity {
            units,
            phase: RaidPhase::Pillage { .. },
            ..
        } => Some(*units),
        _ => None,
    }
}

pub(super) fn assault_fighter(v: &PlayerView<'_>, u: &Unit) -> bool {
    !u.movement.is_zero()
        && u.escort.is_none()
        && (v.rules().unit(u.kind).bombard == 0 || camps::designated(v, u))
        && !u
            .tribe
            .and_then(|id| v.own_tribe(id))
            .is_some_and(|t| t.scout == u.id && t.report.is_some())
}

fn evaluate(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    order: Option<&TacticalOrder<'_>>,
    attack: Prediction,
    target_hp: i16,
    defense: bool,
    camp: bool,
) -> Option<Shot> {
    let guard = matches!(order, Some(Garrison { .. }))
        || v.player().kind == PlayerKind::CityState && matches!(order, Some(DefendHome { .. }))
        || u.tribe
            .and_then(|t| v.own_tribe(t))
            .is_some_and(|t| t.defender == u.id);
    let origin = attack.origin;
    let melee = attack.mode == AttackMode::Melee;
    let mut damage = attack.damage;
    let mut barbarian = false;
    let mut max_hp = Unit::MAX_HP;
    let priority = if let CombatTarget::Unit(id) = attack.target {
        let t = v.npc_threat(id)?;
        // Only Barbarian City Attack designates an enemy. Civilians
        // are the exception, but support units are low-priority targets.
        if v.rules().unit(t.unit.kind).formation != c6_rules::FormationClass::Civilian
            && let Some(RaidCity { tribe, .. }) = order
            && v.own_tribe(*tribe)
                .and_then(|t| t.expedition.as_ref())
                .is_some_and(|e| e.assault && e.target.owner != t.unit.owner)
        {
            return None;
        }
        barbarian = t.barbarian;
        let priority = if support::is_support(v, t.unit.kind) {
            // Ordinary field entries use the movement planner. Expedition
            // attacks keep their own mission handling.
            if !camp
                && !matches!(
                    order,
                    Some(RaidCity { .. } | FreeCityAssault { .. } | CityAssault(_))
                )
            {
                return None;
            }
            if v.player().kind == PlayerKind::Barbarian {
                Priority::BarbarianCapture
            } else {
                Priority::Capture
            }
        } else {
            attack.priority?
        };
        if matches!(priority, Priority::Capture | Priority::BarbarianCapture) {
            if !camp
                && !matches!(
                    order,
                    Some(RaidCity { .. } | FreeCityAssault { .. } | CityAssault(_))
                )
                || !melee
                || v.player().kind == PlayerKind::FreeCities
                || targets.traders.contains(&t.unit.plot)
            {
                return None;
            }
            damage = 150;
        } else if priority != Priority::High {
            // Ordinary targets require both a favorable exchange and
            // survival, including the hypothetical reverse exchange.
            if melee
                && v.rules().unit(u.kind).range == 0
                && v.rules().unit(u.kind).bombard == 0
                && !camp
                && !matches!(
                    order,
                    Some(CityAssault(_) | RaidCity { .. } | FreeCityAssault { .. } | Relief { .. })
                )
                && v.in_defensible_district(u.id)
            {
                return None;
            }
            let loss = attack.self_damage + attack.reply;
            let equal_required = match order {
                Some(CityAssault(f)) => f
                    .units
                    .iter()
                    .filter_map(|&id| v.own_unit(id))
                    .filter(|m| {
                        v.rules().unit(u.kind).domain == v.rules().unit(m.kind).domain
                            && assault_fighter(v, m)
                    })
                    .nth(1)
                    .is_none(),
                Some(RaidCity { units, .. } | FreeCityAssault { units, .. }) => units
                    .iter()
                    .filter_map(|&id| v.own_unit(id))
                    .filter(|m| assault_fighter(v, m))
                    .nth(1)
                    .is_none(),
                _ => true,
            };
            if !defense && !camp && equal_required && loss > damage + attack.reply_cost
                || loss > i32::from(u.hp)
            {
                return None;
            }
        }
        priority
    } else {
        let site = v.assault_site(attack.target_plot)?;
        max_hp = site.max_hp;
        if attack.self_damage + attack.reply > i32::from(u.hp) {
            return None;
        }
        if matches!(
            order,
            Some(
                RaidCity {
                    phase: RaidPhase::Siege,
                    ..
                } | CityAssault(_)
            )
        ) {
            Priority::Assault
        } else {
            Priority::Siege
        }
    };
    if let Some(
        DefendHome { home_plot, .. } | Garrison { home_plot, .. } | Relief { home_plot, .. },
    ) = order
        && priority != Priority::High
        && guard
        && *home_plot == u.plot
        && v.player().kind != PlayerKind::CityState
    {
        if attack.self_damage >= i32::from(u.hp) {
            return None;
        }
        if melee
            && u.plot == *home_plot
            && damage >= i32::from(target_hp)
            && targets.enemies.iter().any(|other| {
                other.plot != attack.target_plot
                    && v.rules().unit(other.kind).is_combat()
                    && v.distance(*home_plot, other.plot) <= 2
            })
        {
            return None;
        }
    }
    (damage > 0).then_some(Shot {
        attack_turn: attack.turn,
        enter: camp && priority == Priority::Capture,
        guard,
        max_hp,
        start: u.plot,
        origin,
        unit: u.id,
        hp: u.hp,
        target: attack.target,
        target_plot: attack.target_plot,
        target_hp,
        mode: attack.mode,
        damage,
        barbarian,
        priority,
    })
}

fn eligible(
    v: &PlayerView<'_>,
    battle: &team::BattleLines,
    u: &Unit,
    order: Option<&TacticalOrder<'_>>,
    target: CombatTarget,
    plot: PlotId,
) -> bool {
    if matches!(
        order,
        Some(RaidCity { .. } | CityAssault(_) | FreeCityAssault { .. })
    ) && !battle.collected(v, target, plot)
    {
        return false;
    }
    // StartCityAttack names the enemy. Ordinary raiding and Free
    // City retaliation only set a target and rally. A named enemy
    // restricts military targets but never excludes a civilian.
    if let CombatTarget::Unit(id) = target {
        let enemy = match order {
            Some(CityAssault(f)) => Some(f.proposal.enemy),
            Some(RaidCity { tribe, .. }) => v
                .own_tribe(*tribe)
                .and_then(|t| t.expedition.as_ref())
                .filter(|e| e.assault)
                .map(|e| e.target.owner),
            _ => None,
        };
        if let Some(enemy) = enemy
            && !v.npc_threat(id).is_some_and(|t| {
                t.unit.owner == enemy
                    || v.rules().unit(t.unit.kind).formation == c6_rules::FormationClass::Civilian
            })
        {
            return false;
        }
    }
    match order {
        Some(
            EscortCaptive { .. }
            | Scout {
                report: Some(_), ..
            }
            | RaidCity {
                phase: RaidPhase::Assemble,
                ..
            },
        ) => false,
        Some(Relief { .. } | Garrison { .. } | DefendHome { .. })
            if v.player().kind == PlayerKind::CityState
                || matches!(order, Some(DefendHome { .. })) =>
        {
            matches!(target, CombatTarget::Unit(_))
        }
        Some(
            DefendHome { home_plot, .. } | Garrison { home_plot, .. } | Relief { home_plot, .. },
        ) => {
            matches!(target, CombatTarget::Unit(_))
                && (v.rules().unit(u.kind).domain == Domain::Sea
                    || v.distance(*home_plot, plot) <= 4)
        }
        _ if matches!(target, CombatTarget::City(_) | CombatTarget::District(_)) => {
            assault::objective(order, u, v).is_some_and(|p| v.distance(p, plot) <= 3)
                && v.assault_site(plot).is_some()
        }
        Some(group @ CityAssault(f)) => {
            battle.engaged(group) && assault_fighter(v, u) && team::nearby(v, &f.units, plot)
        }
        Some(group @ (RaidCity { units, .. } | FreeCityAssault { units, .. })) => {
            battle.engaged(group) && assault_fighter(v, u) && team::nearby(v, units, plot)
        }
        _ => matches!(target, CombatTarget::Unit(_)),
    }
}

impl MinorSeat {
    pub(in crate::npc) fn choose_action(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        let mut q = v.spatial_queries(std::mem::take(scratch));
        let cmd = self.next_shot(v, targets, &mut q);
        *scratch = q.into_scratch(None);
        cmd
    }
}

fn defense_nearby(v: &PlayerView<'_>, team: &[UnitId], plot: PlotId) -> bool {
    team.iter().filter_map(|&id| v.own_unit(id)).any(|u| {
        !u.movement.is_zero()
            && u.escort.is_none()
            && v.distance(u.plot, plot) <= (u.movement.q8() / 256).max(2)
    })
}

impl MinorSeat {
    // Simple City Defense passes all nearby targets to one team, including
    // bombard units at a friendly city. Allow Unequal Attacks is enabled.
    pub(super) fn defense_districts(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        members: &[UnitId],
        home: PlotId,
    ) -> Option<Command> {
        let mut shots = Vec::new();
        for &id in members {
            let Some(u) = v.own_unit(id) else { continue };
            if u.movement.is_zero() || u.attacks_remaining == 0 || !self.activation.available(id) {
                continue;
            }
            volley::collect(
                v,
                &self.activation.battle,
                targets,
                u,
                &self.operations,
                &mut shots,
                &mut Priority::Low,
                volley::Scope::DefendCity(home),
            );
        }
        self.activation.volley.plan_raid(v, shots);
        self.fire(v, targets, q)
    }
    pub(super) fn team_volley(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        members: &[UnitId],
        defense: bool,
        target: Option<CombatTarget>,
    ) -> Option<Command> {
        let mut shots = Vec::new();
        for &id in members {
            let Some(u) = v.own_unit(id) else { continue };
            if u.movement.is_zero()
                || u.attacks_remaining == 0
                || u.escort.is_some()
                || !self.activation.available(id)
                || !defense && target.is_none() && v.rules().unit(u.kind).bombard > 0
                || defense && !self.defense_reserved(v, id)
                || !v.rules().unit(u.kind).is_combat()
            {
                continue;
            }
            if let Some(role @ Relief { .. }) = TacticalOrder::for_unit(v, &self.operations, id) {
                raiders::entries(
                    v,
                    &self.activation.battle,
                    targets,
                    u,
                    &role,
                    true,
                    &mut shots,
                    Some(members),
                );
            }
            let mut tier = Priority::Low;
            volley::collect(
                v,
                &self.activation.battle,
                targets,
                u,
                &self.operations,
                &mut shots,
                &mut tier,
                if let Some(target) = target {
                    volley::Scope::Patrol(target, members)
                } else if defense {
                    volley::Scope::Defense(members)
                } else {
                    volley::Scope::Camp(members)
                },
            );
        }
        if target.is_none() {
            self.activation.battle.retain_targets(v, &mut shots);
        }
        shots.retain(|s| s.origin == s.start || !self.standing.contains(s.unit));
        self.activation.volley.plan_raid(v, shots);
        self.fire(v, targets, q)
    }
}

impl MinorSeat {
    // CanAlphaStrikeCity considers planner positions before the attack
    // node filters unfavorable exchanges. Each member contributes once.
    pub(super) fn alpha_ready(&self, v: &PlayerView<'_>, f: &crate::npc::AssaultForce) -> bool {
        let target = CombatTarget::City(f.proposal.target);
        let Some(hp) = v.assault_health(f.proposal.plot, target) else {
            return false;
        };
        let mut total = 0;
        for &id in &f.units {
            let Some(u) = v.own_unit(id) else { continue };
            if u.movement.is_zero() {
                continue;
            }
            let best = self
                .activation
                .battle
                .plans
                .attacks(id)
                .iter()
                .filter(|a| a.target == target && a.target_plot == f.proposal.plot)
                .map(|a| a.damage)
                .max()
                .unwrap_or(0);
            total += best;
        }
        total * 2 >= i32::from(hp)
    }
}
