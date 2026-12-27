//! Raid City and Barbarian City Attack each submit a single team to
//! PlanCombatMoves. Attack Units and Attack City have separate target lists.
use super::*;
use c6_view::VisibleUnit;

pub(super) fn entry(
    v: &PlayerView<'_>,
    battle: &team::BattleLines,
    targets: &Targets,
    u: &Unit,
    order: Option<&TacticalOrder<'_>>,
    e: &VisibleUnit,
) -> bool {
    let tribe = match order {
        Some(RaidCity { tribe, .. }) => Some(*tribe),
        Some(FreeCityAssault { .. }) => None,
        Some(Relief { .. }) if v.player().kind == PlayerKind::CityState => None,
        _ => return false,
    };
    if u.moved_into_zoc {
        return false;
    }
    let d = v.rules().unit(e.kind);
    let civilian = d.formation == c6_rules::FormationClass::Civilian;
    let attacker = v.rules().unit(u.kind);
    d.on_primary_layer()
        && !d.is_combat()
        && (civilian
            || support::is_support(v, e.kind)
                && !tribe
                    .and_then(|id| v.own_tribe(id))
                    .and_then(|t| t.expedition.as_ref())
                    .is_some_and(|op| op.assault && op.target.owner != e.owner))
        && attacker.can_capture_on_entry()
        && targets.single_primary_target(v, e)
        && eligible(v, battle, u, order, CombatTarget::Unit(e.id), e.plot)
}

// Planning::Instance records the parent of the last edge for civilians,
// including when the captor has a ranged weapon. Entering the target is
// a movement order and does not require an attack against a defender.
pub(super) fn entries(
    v: &PlayerView<'_>,
    battle: &team::BattleLines,
    targets: &Targets,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    order: &TacticalOrder<'_>,
    reposition: bool,
    shots: &mut Vec<Shot>,
    defense: Option<&[UnitId]>,
) {
    let guard = u
        .tribe
        .and_then(|t| v.own_tribe(t))
        .is_some_and(|t| t.defender == u.id);
    for e in &targets.enemies {
        if defense.is_some_and(|team| !defense_nearby(v, team, e.plot))
            || !entry(v, battle, targets, u, Some(order), e)
        {
            continue;
        }
        for pos in q.planned_positions(u.id, AttackMode::Melee, e.plot, true) {
            let origin = pos.plot;
            let next_turn = pos.turn > 1;
            if pos.occupant.is_some_and(|id| match order {
                RaidCity { units, .. } | FreeCityAssault { units, .. } => !units.contains(&id),
                Relief { .. } => defense.is_none_or(|team| !team.contains(&id)),
                _ => true,
            }) || origin == u.plot && next_turn
                || origin != u.plot && (guard || !reposition || !next_turn && u.has_moved)
            {
                continue;
            }
            let civilian = v.rules().unit(e.kind).formation == c6_rules::FormationClass::Civilian;
            shots.push(Shot {
                can_anchor: true,
                mission: order.key(),
                attack_turn: pos.turn,
                occupant: pos.occupant,
                guard,
                max_hp: Unit::MAX_HP,
                start: u.plot,
                origin,
                unit: u.id,
                hp: u.hp,
                target: CombatTarget::Unit(e.id),
                target_plot: e.plot,
                target_hp: e.hp,
                mode: AttackMode::Melee,
                damage: if civilian { 150 } else { i32::from(e.hp) },
                barbarian: false,
                priority: if civilian {
                    Priority::BarbarianCapture
                } else {
                    Priority::Low
                },
            });
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AttackPass {
    AssaultMarch,
    Siege,
    RaidUnits,
    RaidCity,
}

impl MinorSeat {
    pub(super) fn raid_attacks(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
        pass: AttackPass,
    ) -> Option<Command> {
        let reposition = self.activation.can_reposition();
        for op in TacticalOrder::groups(v, &self.operations) {
            let RaidCity {
                phase,
                units,
                tribe,
                ..
            } = op
            else {
                continue;
            };
            if self.activation.active.and_then(|job| job.army()) != Some(tribe) {
                continue;
            }
            match phase {
                RaidPhase::Assemble => continue,
                RaidPhase::Assault if pass != AttackPass::AssaultMarch => continue,
                RaidPhase::Siege if pass != AttackPass::Siege => continue,
                RaidPhase::Assault | RaidPhase::Siege => (),
                _ if !matches!(pass, AttackPass::RaidUnits | AttackPass::RaidCity) => continue,
                _ => (),
            }
            // Raid City 16 precedes pillage and 19 follows it. Barbarian
            // City Attack 20 and 21 both follow siege deployment.
            for districts in [true, false] {
                if districts {
                    if !matches!(pass, AttackPass::Siege | AttackPass::RaidCity)
                        || !phase.attacks_city(v.own_tribe(tribe))
                    {
                        continue;
                    }
                } else if pass == AttackPass::RaidCity
                    || targets.enemies.is_empty()
                    || !self.activation.battle.engaged(&op)
                {
                    continue;
                }
                let mut shots = Vec::new();
                for &id in units {
                    let Some(u) = v.own_unit(id) else { continue };
                    if u.movement.is_zero()
                        || u.attacks_remaining == 0
                        || !self.activation.available(id)
                        || !v.rules().unit(u.kind).is_combat()
                        || !districts && !assault_fighter(v, u)
                        || TacticalOrder::for_unit(v, &self.operations, id).as_ref() != Some(&op)
                    {
                        continue;
                    }
                    if !districts {
                        entries(
                            v,
                            &self.activation.battle,
                            targets,
                            q,
                            u,
                            &op,
                            reposition,
                            &mut shots,
                            None,
                        );
                    }
                    if reposition {
                        let scope = if districts {
                            volley::Scope::Districts
                        } else {
                            volley::Scope::Nearby
                        };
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
                            scope,
                        );
                    } else {
                        for attack in v.iter_attacks_matching(id, |p| {
                            let site = match p.target {
                                CombatTarget::Unit(other)
                                    if v.visible_threat(other).is_some_and(|t| {
                                        v.rules().unit(t.unit.kind).is_combat()
                                    }) =>
                                {
                                    false
                                }
                                CombatTarget::City(_) | CombatTarget::District(_) => true,
                                _ => return false,
                            };
                            districts == site
                                && eligible(
                                    v,
                                    &self.activation.battle,
                                    u,
                                    Some(&op),
                                    p.target,
                                    p.target_plot,
                                )
                        }) {
                            if let Some(shot) =
                                evaluate(v, targets, u, Some(&op), attack, u.plot, false)
                            {
                                shots.push(shot)
                            }
                        }
                    }
                }
                if shots.is_empty() {
                    continue;
                }
                self.activation.volley.plan_raid(v, shots);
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
            }
        }
        None
    }
}
