//! Coordinate visible targets and occupied or reachable firing positions.
//! Each order is checked again against the observer's current view.
mod assault;
mod camps;
mod raiders;
pub(super) use camps::{CampPass, camp_strike};
mod occupation;
mod pillage;
mod stages;
mod support;
pub(super) use occupation::act;
pub(super) use pillage::{FieldOrders, Site as PillageSite, site};
mod volley;
use super::*;
use crate::npc::{NpcOperation, RaidPhase};
use c6_sim::combat::strikes::Site;
use c6_state::PlayerKind;
use c6_view::{AttackOption, VisibleThreat};
pub(super) use volley::Volley;

pub(in crate::npc) fn defensive_strike(v: &PlayerView<'_>) -> Option<Command> {
    for (city, c) in v.owned_cities() {
        if let Some(target) = strike_target(v, Site::City(city), v.iter_legal_city_strikes(city)) {
            return Some(Command::Combat(CombatOrder::CityStrike { city, target }));
        }
        for &district in &c.districts {
            if let Some(target) = strike_target(
                v,
                Site::District(district),
                v.iter_legal_district_strikes(district),
            ) {
                return Some(Command::Combat(CombatOrder::DistrictStrike {
                    district,
                    target,
                }));
            }
        }
    }
    None
}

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
    let mut ordered = units
        .filter_map(|id| v.visible_threat(id))
        .collect::<Vec<_>>();
    ordered.sort_by_key(|t| t.unit.plot.index());
    for t in ordered {
        let id = t.unit.id;
        let siege = v.rules().unit(t.unit.kind).class == c6_rules::UnitClass::Siege;
        if preferred && !siege {
            continue;
        }
        if v.visible_target(AttackMode::Ranged, t.unit.plot) != Some(CombatTarget::Unit(id)) {
            continue;
        }
        let Some(f) = v.forecast_strike(site, id) else {
            continue;
        };
        let damage = i32::from(Unit::MAX_HP - t.unit.hp) + f.defender_damage;
        if damage > total {
            preferred = siege;
            total = damage;
            best = (f.defender_damage > 0).then_some(id);
        }
    }
    best
}

// Relative order of the attack and promotion rows in the tactical lists.
// Barbarians capture civilians before medium priority, minors afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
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

pub(super) fn low_priority(v: &PlayerView<'_>, targets: &Targets, id: UnitId) -> bool {
    v.visible_threat(id).is_some_and(|t| {
        (!support::is_support(v, t.unit.kind) || targets.support.iter().any(|e| e.id == id))
            && priority(v, targets, t) == Priority::Low
    })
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

fn priority(v: &PlayerView<'_>, targets: &Targets, t: VisibleThreat) -> Priority {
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
        || targets.enemies.iter().any(|other| {
            let def = v.rules().unit(other.kind);
            other.id != enemy.id
                && other.plot == enemy.plot
                && def.on_primary_layer()
                && !def.is_combat()
        })
    {
        Priority::Medium
    } else {
        Priority::Low
    }
}

#[derive(Clone, Copy)]
struct Shot {
    can_anchor: bool,
    mission: Option<Mission>,
    next_turn: bool,
    occupant: Option<UnitId>,
    guard: bool,
    max_hp: i16,
    start: PlotId,
    origin: PlotId,
    unit: UnitId,
    hp: i16,
    target: CombatTarget,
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
        && v.rules().unit(u.kind).bombard == 0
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
    attack: AttackOption,
    origin: PlotId,
    defense: bool,
) -> Option<Shot> {
    let guard = matches!(order, Some(Garrison { .. }))
        || v.player().kind == PlayerKind::CityState && matches!(order, Some(DefendHome { .. }))
        || u.tribe
            .and_then(|t| v.own_tribe(t))
            .is_some_and(|t| t.defender == u.id);
    let f = attack.forecast;
    let melee = attack.mode == AttackMode::Melee;
    let mut damage = f.defender_damage.max(f.wall_damage);
    let mut barbarian = false;
    let mut max_hp = Unit::MAX_HP;
    let priority = if let CombatTarget::Unit(id) = attack.target {
        let t = v.visible_threat(id)?;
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
        if let Some(CityAssault(f)) = order
            && t.unit.owner != f.proposal.enemy
            && v.rules().unit(t.unit.kind).formation != c6_rules::FormationClass::Civilian
        {
            return None;
        }
        barbarian = t.barbarian;
        let priority = if support::is_support(v, t.unit.kind) {
            // Ordinary field entries use the movement planner. Expedition
            // attacks keep their own mission handling.
            if !matches!(
                order,
                Some(RaidCity { .. } | FreeCityAssault { .. } | CityAssault(_))
            ) {
                return None;
            }
            if v.player().kind == PlayerKind::Barbarian {
                Priority::BarbarianCapture
            } else {
                Priority::Capture
            }
        } else {
            priority(v, targets, t)
        };
        if matches!(priority, Priority::Capture | Priority::BarbarianCapture) {
            if !matches!(
                order,
                Some(RaidCity { .. } | FreeCityAssault { .. } | CityAssault(_))
            ) || !melee
                || v.player().kind == PlayerKind::FreeCities
                || targets.traders.contains(&t.unit.plot)
            {
                return None;
            }
            damage = 150;
        } else if priority != Priority::High {
            // Ordinary targets require both a favorable exchange and
            // survival, including the hypothetical reverse exchange.
            if melee && v.in_defensible_district(u.id) {
                return None;
            }
            let counter = v.forecast_return_at(u.id, id, origin)?;
            let loss = f.attacker_damage + counter.defender_damage;
            let equal_required = match order {
                Some(CityAssault(f)) => f
                    .units
                    .iter()
                    .filter_map(|&id| v.own_unit(id))
                    .filter(|m| assault_fighter(v, m))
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
            if !defense && equal_required && loss > damage + counter.attacker_damage
                || loss > i32::from(u.hp)
            {
                return None;
            }
        }
        priority
    } else {
        let site = v.assault_site(attack.target_plot)?;
        max_hp = site.max_hp;
        let reply = v
            .projected_site_return_at(u.id, attack.target_plot, origin)
            .map_or(0, |r| r.defender_damage);
        if f.attacker_damage + reply > i32::from(u.hp) {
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
        && *home_plot == u.plot
        && v.player().kind != PlayerKind::CityState
    {
        if f.attacker_damage >= i32::from(u.hp) {
            return None;
        }
        if melee
            && u.plot == *home_plot
            && damage >= i32::from(attack.target_hp)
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
        can_anchor: true,
        mission: order.and_then(TacticalOrder::key),
        next_turn: false,
        occupant: None,
        guard,
        max_hp,
        start: u.plot,
        origin,
        unit: u.id,
        hp: u.hp,
        target: attack.target,
        target_plot: attack.target_plot,
        target_hp: attack.target_hp,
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
    match order {
        Some(
            EscortCaptive { .. }
            | Scout { .. }
            | RaidCity {
                phase: RaidPhase::Assemble,
                ..
            },
        ) => false,
        Some(Relief { .. } | Garrison { .. } | DefendHome { .. })
            if v.player().kind == PlayerKind::CityState =>
        {
            matches!(target, CombatTarget::Unit(_))
        }
        Some(
            DefendHome { home_plot, .. } | Garrison { home_plot, .. } | Relief { home_plot, .. },
        ) => matches!(target, CombatTarget::Unit(_)) && v.distance(*home_plot, plot) <= 4,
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
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let cmd = self.next_shot(v, targets, &mut q);
        *scratch = q.into_scratch(None);
        cmd
    }

    // Free Cities Assault runs nearby attacks before siege deployment.
    // The threat-conditional node and the unconditional attack both use
    // Nearby. The attack node gives it precedence over AlongLineOfMarch.
    fn assault_units(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        if targets.enemies.is_empty() {
            return None;
        }
        let mut shots = Vec::new();
        let mut tier = Priority::Low;
        for op in TacticalOrder::groups(v, &self.operations) {
            let Some(units) = nearby_group(&op).filter(|_| self.activation.battle.engaged(&op))
            else {
                continue;
            };
            for &id in units {
                let Some(u) = v.own_unit(id) else { continue };
                if u.attacks_remaining == 0
                    || !self.activation.available(id)
                    || !assault_fighter(v, u)
                {
                    continue;
                }
                if self.activation.can_reposition() {
                    volley::collect(
                        v,
                        &self.activation.battle,
                        targets,
                        q,
                        u,
                        &self.operations,
                        &mut shots,
                        &mut tier,
                        volley::Scope::Nearby,
                    );
                } else if targets.in_range(v, u) {
                    let role = TacticalOrder::for_unit(v, &self.operations, id);
                    for attack in v.iter_attacks_matching(id, |p| {
                        matches!(p.target, CombatTarget::Unit(_))
                            && eligible(
                                v,
                                &self.activation.battle,
                                u,
                                role.as_ref(),
                                p.target,
                                p.target_plot,
                            )
                    }) {
                        if let Some(shot) =
                            evaluate(v, targets, u, role.as_ref(), attack, u.plot, false)
                            && shot.priority <= tier
                        {
                            tier = shot.priority;
                            shots.push(shot);
                        }
                    }
                }
            }
        }
        if shots.is_empty() {
            return None;
        }
        self.activation.volley.plan(v, None, shots, tier);
        self.activation.volley.next(
            v,
            &self.activation.battle,
            targets,
            &self.operations,
            q,
            &mut self.activation.done,
        )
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
    pub(super) fn defense_volley(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        members: &[UnitId],
    ) -> Option<Command> {
        let mut shots = Vec::new();
        for &id in members {
            let Some(u) = v.own_unit(id) else { continue };
            if u.movement.is_zero()
                || u.attacks_remaining == 0
                || u.escort.is_some()
                || !self.activation.available(id)
                || !self.defense_reserved(v, id)
                || !v.rules().unit(u.kind).is_combat()
            {
                continue;
            }
            if let Some(role @ Relief { .. }) = TacticalOrder::for_unit(v, &self.operations, id) {
                raiders::entries(
                    v,
                    &self.activation.battle,
                    targets,
                    q,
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
                q,
                u,
                &self.operations,
                &mut shots,
                &mut tier,
                volley::Scope::Defense(members),
            );
        }
        shots.retain(|s| s.origin == s.start || !self.standing.contains(s.unit));
        self.activation.volley.plan_raid(v, shots);
        self.fire(v, targets, q)
    }
}

impl MinorSeat {
    /// Priority three follows City Defense and runs before field orders.
    /// Resuming a movement command must not run recruitment or siege again.
    pub(in crate::npc) fn attack_cities(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        if !self.activation.assaults_started {
            self.activation.assaults_started = true;
            if self
                .operations
                .iter()
                .any(|o| matches!(o, NpcOperation::Assault(_)))
            {
                self.find_battle_lines(v, targets, scratch);
            }
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            targets.observe(v);
            self.prepare_assault_protection(v, targets, &mut q);
            self.muster(v, &mut q);
            *scratch = q.into_scratch(None);
        }
        if !self
            .operations
            .iter()
            .any(|o| matches!(o, NpcOperation::Assault(_)))
        {
            return None;
        }
        targets.observe(v);
        if let Some(cmd) = self.protect_assaults(v, targets, scratch) {
            return Some(cmd);
        }
        if self.activation.movement().orders.is_none() {
            let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
            let command = self
                .fire(v, targets, &mut q)
                .or_else(|| self.attack_districts(v, targets, &mut q, true))
                .or_else(|| self.assault_units(v, targets, &mut q))
                .or_else(|| self.siege_formations(v, &mut q))
                .or_else(|| self.operation_pillage(v, targets, &mut q, false))
                .or_else(|| {
                    self.activation.volley.siege.next(
                        v,
                        &self.operations,
                        &mut q,
                        None,
                        &self.activation.done,
                    )
                })
                .or_else(|| self.attack_districts(v, targets, &mut q, false))
                .or_else(|| self.operation_pillage(v, targets, &mut q, true))
                .or_else(|| {
                    v.owned_units().find_map(|(id, u)| {
                        (u.has_pending_operation()
                            && v.can_cancel(id)
                            && matches!(
                                TacticalOrder::for_unit(v, &self.operations, id),
                                Some(CityAssault(_))
                            ))
                        .then_some(Command::Movement(MovementOrder::Cancel { unit: id }))
                    })
                });
            if command.is_none() {
                self.routes.prune(v);
                self.activation.movement().orders = Some(Vec::new());
                self.plan_expeditions(v, &mut q, &mut Vec::new(), &mut targets.influence);
                self.assign_steps(v);
                self.finish_batch();
            }
            *scratch = q.into_scratch(None);
            if command.is_some() {
                return command;
            }
        }
        if let Some(cmd) = self.next_move(v) {
            return Some(cmd);
        }
        for op in &self.operations {
            if let NpcOperation::Assault(f) = op {
                for &id in &f.units {
                    if self.activation.available(id) {
                        self.activation.done.push(id)
                    }
                }
            }
        }
        None
    }

    fn attack_districts(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        alpha: bool,
    ) -> Option<Command> {
        for op in TacticalOrder::groups(v, &self.operations) {
            let CityAssault(f) = op else { continue };
            if f.stage != crate::npc::AssaultStage::Attack {
                continue;
            }
            if alpha && !self.alpha_ready(v, q, f) {
                continue;
            }
            let shots = self.district_shots(v, targets, q, f);
            if !shots.is_empty() {
                self.activation.volley.plan_raid(v, shots);
                return self.activation.volley.next(
                    v,
                    &self.activation.battle,
                    targets,
                    &self.operations,
                    q,
                    &mut self.activation.done,
                );
            }
        }
        None
    }

    fn district_shots(
        &self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        f: &crate::npc::AssaultForce,
    ) -> Vec<Shot> {
        let mut shots = Vec::new();
        for &id in &f.units {
            let Some(u) = v.own_unit(id) else { continue };
            if !self.activation.available(id)
                || u.movement.is_zero()
                || u.attacks_remaining == 0
                || !v.rules().unit(u.kind).is_combat()
            {
                continue;
            }
            let mut tier = Priority::Low;
            volley::collect(
                v,
                &self.activation.battle,
                targets,
                q,
                u,
                &self.operations,
                &mut shots,
                &mut tier,
                volley::Scope::Districts,
            );
        }

        shots
    }

    // CanAlphaStrikeCity considers planner positions before the attack
    // node filters unfavorable exchanges. Each member contributes once.
    pub(super) fn alpha_ready(
        &self,
        v: &PlayerView<'_>,
        q: &mut SpatialQueries<'_>,
        f: &crate::npc::AssaultForce,
    ) -> bool {
        let Some(city) = v
            .iter_visible_foreign_cities()
            .find(|c| c.id == f.proposal.target && c.owner == f.proposal.enemy)
        else {
            return false;
        };
        let mut total = 0;
        for &id in &f.units {
            let Some(u) = v.own_unit(id) else { continue };
            if !self.activation.available(id) || u.movement.is_zero() || u.attacks_remaining == 0 {
                continue;
            }
            let def = v.rules().unit(u.kind);
            let best = [AttackMode::Bombard, AttackMode::Ranged, AttackMode::Melee]
                .into_iter()
                .filter(|&mode| {
                    def.supports_attack_mode(mode)
                        && !q.attack_positions(id, mode, city.plot).is_empty()
                })
                .filter_map(|mode| v.projected_attack(id, mode, city.plot))
                .map(|a| a.forecast.defender_damage.max(a.forecast.wall_damage))
                .max()
                .unwrap_or(0);
            total += best;
        }
        total * 2 >= i32::from(city.hp)
    }
}
