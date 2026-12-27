//! Coordinate visible targets and occupied or reachable firing positions.
//! Each order is checked again against the observer's current view.
mod assault;
mod camps;
pub(super) use camps::{CampPass, camp_strike};
mod occupation;
mod pillage;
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
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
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
) -> Option<Shot> {
    let guard = matches!(order, Some(Garrison { .. }))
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
        barbarian = t.barbarian;
        let priority = if support::is_support(v, t.unit.kind) {
            // Ordinary field entries use the movement planner. Expedition
            // attacks keep their own mission handling.
            if !matches!(order, Some(RaidCity { .. } | FreeCityAssault { .. })) {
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
            if !matches!(order, Some(RaidCity { .. } | FreeCityAssault { .. }))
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
            if melee && v.in_defensible_district(u.id) {
                return None;
            }
            let counter = v.forecast_return_at(u.id, id, origin)?;
            let loss = f.attacker_damage + counter.defender_damage;
            let equal_required = match order {
                Some(RaidCity { units, .. } | FreeCityAssault { units, .. }) => units
                    .iter()
                    .filter_map(|&id| v.own_unit(id))
                    .filter(|m| assault_fighter(v, m))
                    .nth(1)
                    .is_none(),
                _ => true,
            };
            if equal_required && loss > damage + counter.attacker_damage || loss > i32::from(u.hp) {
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
            Some(RaidCity {
                phase: RaidPhase::Siege,
                ..
            })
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
            Scout { .. }
            | RaidCity {
                phase: RaidPhase::Assemble,
                ..
            },
        ) => false,
        Some(
            DefendHome { home_plot, .. } | Garrison { home_plot, .. } | Relief { home_plot, .. },
        ) => matches!(target, CombatTarget::Unit(_)) && v.distance(*home_plot, plot) <= 4,
        _ if matches!(target, CombatTarget::City(_) | CombatTarget::District(_)) => {
            assault::objective(order, u, v).is_some_and(|p| v.distance(p, plot) <= 3)
                && v.assault_site(plot).is_some()
        }
        Some(group @ (RaidCity { units, .. } | FreeCityAssault { units, .. })) => {
            battle.engaged(group) && assault_fighter(v, u) && team::nearby(v, units, plot)
        }
        _ => matches!(target, CombatTarget::Unit(_)),
    }
}

impl MinorSeat {
    pub(super) fn choose_action(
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
                if self.activation.batch == super::MovementBatch::PlanMovement {
                    volley::collect(
                        v,
                        &self.activation.battle,
                        targets,
                        q,
                        u,
                        &self.operations,
                        &mut shots,
                        &mut tier,
                        None,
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
                        if let Some(shot) = evaluate(v, targets, u, role.as_ref(), attack, u.plot)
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

    fn next_shot(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        if let Some(cmd) = self.next_occupation(v, targets, q) {
            return Some(cmd);
        }
        if let Some(cmd) = self.activation.volley.next(
            v,
            &self.activation.battle,
            targets,
            &self.operations,
            q,
            &mut self.activation.done,
        ) {
            return Some(cmd);
        }
        if v.player().kind == PlayerKind::Barbarian
            && let Some(cmd) = self.assault_units(v, targets, q)
        {
            return Some(cmd);
        }
        if let Some(cmd) = self.operation_pillage(v, targets, q, false) {
            return Some(cmd);
        }
        if v.player().kind == PlayerKind::FreeCities
            && let Some(cmd) = self.assault_units(v, targets, q)
        {
            return Some(cmd);
        }
        if let Some(cmd) = self.activation.volley.siege.next(v, &self.operations, q) {
            return Some(cmd);
        }
        let minor = v.player().kind == PlayerKind::CityState;
        if minor && let Some(cmd) = self.support(v, q) {
            return Some(cmd);
        }
        let mut shots = Vec::new();
        let mut alternative = None;
        let mut tier = Priority::Improve;
        let mut recruits = volley::Recruitment::default();
        for (id, u) in v.owned_units() {
            if u.movement.is_zero() || !self.activation.available(id) {
                continue;
            }
            let def = v.rules().unit(u.kind);
            if def.flags.can_improve
                && !minor
                && alternative.is_none()
                && let Some(&improvement) = v.legal_improvements(id).first()
            {
                alternative = Some((
                    id,
                    Command::Unit(UnitOrder::ImproveTile {
                        builder: id,
                        improvement,
                    }),
                ));
            }
            let role = TacticalOrder::for_unit(v, &self.operations, id);
            let order = role.as_ref();
            if !def.is_combat()
                || minor && !refuge::tactical(v, u)
                || matches!(
                    order,
                    Some(
                        Scout { .. }
                            | RaidCity {
                                phase: super::super::RaidPhase::Assemble,
                                ..
                            }
                    )
                )
            {
                continue;
            }
            if minor
                && tier > Priority::Promotion
                && let Some(promotion) = self.promotion(v, u)
            {
                tier = Priority::Promotion;
                alternative = Some((
                    id,
                    Command::Unit(UnitOrder::PromoteUnit {
                        unit: id,
                        promotion,
                    }),
                ));
            }

            if minor
                && tier > Priority::Formation
                && let Some(cmd) = field::merge(v, u)
            {
                tier = Priority::Formation;
                alternative = Some((id, cmd));
            }
            let start = shots.len();
            if !targets.support.is_empty()
                && self.activation.batch == super::MovementBatch::PlanMovement
            {
                support::collect(v, targets, q, u, &self.operations, &mut shots, &mut tier);
            }
            // XP2 plans turn-one movement only for sources that have not
            // moved. Scouts, home garrisons and aircraft never reposition here.
            if self.activation.batch == super::MovementBatch::PlanMovement
                && u.attacks_remaining > 0
                && def.domain != Domain::Air
                && !matches!(order, Some(Garrison { .. }))
                && !matches!(order,Some(DefendHome{home_plot,..}|Relief{home_plot,..}) if *home_plot==u.plot)
            {
                volley::collect(
                    v,
                    &self.activation.battle,
                    targets,
                    q,
                    u,
                    &self.operations,
                    &mut shots,
                    &mut tier,
                    Some(&mut recruits),
                );
            } else if targets.in_range(v, u) || assault::objective(order, u, v).is_some() {
                for attack in v.iter_attacks_matching(id, |p| {
                    !(order.and_then(nearby_group).is_some()
                        && matches!(p.target, CombatTarget::Unit(_)))
                        && eligible(
                            v,
                            &self.activation.battle,
                            u,
                            order,
                            p.target,
                            p.target_plot,
                        )
                }) {
                    if let Some(shot) = evaluate(v, targets, u, order, attack, u.plot)
                        && shot.priority <= tier
                    {
                        if !shot.guard
                            && matches!(order, Some(RaidCity { .. } | FreeCityAssault { .. }))
                        {
                            tier = shot.priority;
                        }
                        shots.push(shot);
                    }
                }
            }
            recruits.finish_source(v, targets, q, u, &mut shots[start..], &mut tier);
        }
        let barbarian = v.player().kind == PlayerKind::Barbarian;
        if barbarian
            && tier > Priority::High
            && self.activation.phase == crate::npc::ActivationPhase::Combat
            && let Some(cmd) = self.defend_camps(v, targets, q)
        {
            return Some(cmd);
        }
        if barbarian
            && tier >= Priority::BarbarianCapture
            && let Some(order) = self.capture_on_entry(v, targets, q)
        {
            return Some(order.issue(&mut self.activation));
        }
        if v.player().kind == PlayerKind::Barbarian
            && tier >= Priority::Plunder
            && let Some(cmd) = self.occupy_target(v, targets, q, Priority::Plunder, None)
        {
            return Some(cmd);
        }
        if let Some(cmd) = self.loot(v, targets, q, tier) {
            return Some(cmd);
        }
        let safety = if minor {
            Priority::MinorSafety
        } else {
            Priority::Safety
        };
        if self.activation.batch == super::MovementBatch::PlanMovement
            && tier > safety
            && let Some(cmd) = self.shelter(v, targets, q)
        {
            return Some(cmd);
        }
        if minor
            && tier >= Priority::Capture
            && let Some(order) = self.capture_on_entry(v, targets, q)
        {
            return Some(order.issue(&mut self.activation));
        }
        if tier >= Priority::Low
            && let Some(cmd) = self.occupy_target(
                v,
                targets,
                q,
                Priority::Low,
                volley::anchor(&shots, Priority::Low).map(|p| p.index()),
            )
        {
            return Some(cmd);
        }
        self.activation.volley.plan(v, Some(&recruits), shots, tier);
        if let Some(cmd) = self.activation.volley.next(
            v,
            &self.activation.battle,
            targets,
            &self.operations,
            q,
            &mut self.activation.done,
        ) {
            return Some(cmd);
        }
        if let Some(cmd) = self
            .operation_pillage(v, targets, q, true)
            .or_else(|| self.protect_raiders(v, q, &mut targets.influence))
        {
            return Some(cmd);
        }
        let (unit, cmd) = alternative?;
        self.activation.done.push(unit);
        // Only clear the selected candidate. Earlier priorities may have
        // superseded a possible promotion during the scan.
        if let Command::Unit(UnitOrder::PromoteUnit { promotion, .. }) = &cmd
            && v.can_cancel(unit)
        {
            self.activation.queue(PendingStep::Promote {
                unit: PendingActor::for_unit(v, &self.operations, unit),
                from: v.own_unit(unit)?.plot,
                promotion: *promotion,
            });
            return Some(Command::Movement(MovementOrder::Cancel { unit }));
        }
        Some(cmd)
    }
}
