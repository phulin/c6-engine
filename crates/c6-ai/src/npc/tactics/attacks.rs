//! Legal attacks from occupied positions. Rebuild assignments after every
//! command so a kill, retreat, reveal or capture cannot leave a stale target.
use super::*;
use c6_sim::combat::strikes::Site;
use c6_state::PlayerKind;
use c6_view::{AttackOption, VisibleThreat};
use std::cmp::Reverse;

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
    High,
    BarbarianCapture,
    Medium,
    Capture,
    Promotion,
    Low,
    Siege,
    Improve,
}

fn priority(v: &PlayerView<'_>, targets: &Targets, t: VisibleThreat) -> Priority {
    let barb = v.player().kind == PlayerKind::Barbarian;
    let enemy = t.unit;
    if !v.rules().unit(enemy.kind).is_combat() {
        return if barb {
            Priority::BarbarianCapture
        } else {
            Priority::Capture
        };
    }
    let near = |p| {
        let distance = v.distance(enemy.plot, p);
        if barb {
            distance <= 4 || t.reach.is_some_and(|r| distance <= r + 1)
        } else if let Some(range) = t.reach {
            distance <= range
        } else {
            c6_core::MovementPoints::from_whole(distance).q8() < 2 * t.max_movement.q8()
        }
    };
    if if barb {
        v.own_camps().any(near)
    } else {
        v.owned_district_plots().any(near)
    } {
        Priority::High
    } else if (!barb && v.visible_allied_district_plots().any(near))
        || targets.enemies.iter().any(|other| {
            let def = v.rules().unit(other.kind);
            other.plot == enemy.plot && def.on_primary_layer() && !def.is_combat()
        })
    {
        Priority::Medium
    } else {
        Priority::Low
    }
}

struct Shot {
    unit: UnitId,
    hp: i16,
    attack: AttackOption,
    damage: i32,
    barbarian: bool,
    priority: Priority,
}

fn evaluate(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    order: Option<&super::super::NpcOperation>,
    attack: AttackOption,
) -> Option<Shot> {
    let f = attack.forecast;
    let melee = attack.mode == AttackMode::Melee;
    let mut damage = f.defender_damage.max(f.wall_damage);
    let mut barbarian = false;
    let priority = if let CombatTarget::Unit(id) = attack.target {
        let t = v.visible_threat(id)?;
        barbarian = t.barbarian;
        let priority = priority(v, targets, t);
        if matches!(priority, Priority::Capture | Priority::BarbarianCapture) {
            if !melee {
                return None;
            }
            damage = 150;
        } else if priority != Priority::High {
            // Ordinary targets require both a favorable exchange and
            // survival, including the hypothetical reverse exchange.
            if melee && v.in_defensible_district(u.id) {
                return None;
            }
            let counter = v.forecast_return(u.id, id)?;
            let loss = f.attacker_damage + counter.defender_damage;
            if loss > damage + counter.attacker_damage || loss > i32::from(u.hp) {
                return None;
            }
        }
        priority
    } else {
        if f.attacker_damage >= i32::from(u.hp) {
            return None;
        }
        Priority::Siege
    };
    if let Some(DefendHome { home_plot, .. }) = order {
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
        unit: u.id,
        hp: u.hp,
        attack,
        damage,
        barbarian,
        priority,
    })
}

// With the attackers already in position each source has a single
// available firing tile. Reserve expected damage by target before
// sequencing the chosen attacks by weapon, wounds and stable source ID.
fn first_order(v: &PlayerView<'_>, shots: &[Shot], tier: Priority) -> Option<Command> {
    let anchor = shots
        .iter()
        .filter(|s| s.priority == tier)
        .map(|s| s.attack.target_plot)
        .min_by_key(|p| p.index())?;
    let mut reserved: Vec<(CombatTarget, i32)> = Vec::new();
    let mut first: Option<&Shot> = None;
    let sequence = |s: &Shot| {
        let weapon = match s.attack.mode {
            AttackMode::Bombard => 0,
            AttackMode::Ranged => 1,
            _ => 2,
        };
        (weapon, Reverse(s.hp), s.unit.index())
    };
    for options in shots.chunk_by(|a, b| a.unit == b.unit) {
        let mut best = None;
        let mut profit = 0;
        for shot in options {
            if shot.priority != tier || v.distance(anchor, shot.attack.target_plot) >= 6 {
                continue;
            }
            let assigned = reserved
                .iter()
                .find(|(target, _)| *target == shot.attack.target)
                .map_or(0, |&(_, n)| n);
            // XP2 uses 1.1 in Q8 multiplied by maximum HP, less wounds.
            let threshold = i32::from(shot.attack.target_hp) + (i32::from(Unit::MAX_HP) * 25 / 256);
            let mut gain = if assigned < threshold {
                shot.damage
            } else {
                100 - assigned + threshold
            };
            if shot.barbarian {
                gain = gain * 4 / 5
            }
            if gain > profit {
                profit = gain;
                best = Some(shot);
            }
        }
        let Some(shot) = best else { continue };
        if let Some((_, n)) = reserved
            .iter_mut()
            .find(|(target, _)| *target == shot.attack.target)
        {
            *n += shot.damage;
        } else {
            reserved.push((shot.attack.target, shot.damage));
        }
        if first.is_none_or(|other| sequence(shot) < sequence(other)) {
            first = Some(shot)
        }
    }
    let shot = first?;
    Some(Command::Combat(CombatOrder::Attack {
        attacker: shot.unit,
        mode: shot.attack.mode,
        plot: shot.attack.target_plot,
    }))
}

impl NpcAiState {
    pub(super) fn choose_action(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
    ) -> Option<Command> {
        let mut shots = Vec::new();
        let mut alternative = None;
        let mut tier = Priority::Improve;
        for (id, u) in v.owned_units() {
            if u.movement.is_zero() || !self.activation.available(id) {
                continue;
            }
            let def = v.rules().unit(u.kind);
            if def.flags.can_improve
                && !(v.player().kind == c6_state::PlayerKind::CityState
                    && u.kind == v.stock_ids().builder)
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
            let order = targets
                .orders
                .get(id.index())
                .and_then(|&i| self.operations.get(i));
            if !def.is_combat()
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
            if let Some(RaidCity {
                target_city, phase, ..
            }) = order
                && phase.pillages()
                && def.bombard == 0
                && u.escort.is_none()
                && v.visible_owning_city(u.plot) == Some(*target_city)
                && v.can_pillage(id)
            {
                self.activation.done.push(id);
                return Some(Command::Combat(CombatOrder::Pillage { unit: id }));
            }
            if v.player().kind != PlayerKind::Barbarian
                && tier > Priority::Promotion
                && let Some(promotion) = v.iter_legal_promotions(id).next()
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
            if !targets.in_range(v, u) {
                continue;
            }
            let eligible = |plan: &c6_sim::combat::AttackPlan| match order {
                Some(DefendHome { home_plot, .. }) => {
                    matches!(plan.target, CombatTarget::Unit(_))
                        && v.distance(*home_plot, plan.target_plot) <= 4
                }
                Some(RaidCity {
                    phase, target_plot, ..
                }) if !matches!(plan.target, CombatTarget::Unit(_)) => {
                    *target_plot == plan.target_plot
                        && phase.attacks_city(u.tribe.and_then(|i| v.own_tribe(i)))
                }
                _ => matches!(plan.target, CombatTarget::Unit(_)),
            };
            for attack in v.iter_attacks_matching(id, eligible) {
                if let Some(shot) = evaluate(v, targets, u, order, attack)
                    && shot.priority <= tier
                {
                    tier = shot.priority;
                    shots.push(shot);
                }
            }
        }
        shots.sort_by_key(|s| (s.unit.index(), s.attack.target_plot.index()));
        if let Some(cmd) = first_order(v, &shots, tier) {
            return Some(cmd);
        }
        let (unit, cmd) = alternative?;
        self.activation.done.push(unit);
        Some(cmd)
    }
}
