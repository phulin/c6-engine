//! The dedicated barbarian camp pass follows coordinated high-priority
//! attacks. A lone defender can fight here without a field partner.
use super::*;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) enum CampPass {
    #[default]
    Waiting,
    After(PlotId),
    Complete,
}
impl CampPass {
    pub(in crate::npc) fn started(self) -> bool {
        matches!(self, Self::After(_))
    }
}

fn designated(v: &PlayerView<'_>, u: &Unit) -> bool {
    u.tribe
        .and_then(|tribe| v.own_tribe(tribe))
        .is_some_and(|t| t.alive && t.defender == u.id)
}

fn weapon(v: &PlayerView<'_>, u: &Unit) -> AttackMode {
    let def = v.rules().unit(u.kind);
    if def.range == 0 {
        AttackMode::Melee
    } else if def.bombard > 0 {
        AttackMode::Bombard
    } else {
        AttackMode::Ranged
    }
}

#[derive(Clone, Copy)]
struct Exchange {
    victim: UnitId,
    plot: PlotId,
    origin: PlotId,
    later: bool,
    damage: i32,
    received: i32,
    incoming: i32,
    retaliation: i32,
    kills: bool,
}
impl Exchange {
    fn safe(self, hp: i16) -> bool {
        self.received + self.incoming < i32::from(hp)
    }
}

fn exchange(
    v: &PlayerView<'_>,
    u: &Unit,
    a: AttackOption,
    origin: PlotId,
    later: bool,
) -> Option<Exchange> {
    let CombatTarget::Unit(victim) = a.target else {
        return None;
    };
    let counter = v.forecast_return_at(u.id, victim, origin)?;
    let damage = a.forecast.defender_damage.max(a.forecast.wall_damage);
    Some(Exchange {
        victim,
        plot: a.target_plot,
        origin,
        later,
        damage,
        received: a.forecast.attacker_damage,
        incoming: counter.defender_damage,
        retaliation: counter.attacker_damage,
        kills: damage >= i32::from(a.target_hp),
    })
}

// Recheck both identity and projected survival after moving. A replacement
// occupying the same tile cannot inherit a queued strike.
pub(in crate::npc::tactics) fn camp_strike(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    camp: PlotId,
    plot: PlotId,
    target: UnitId,
) -> Option<Command> {
    if !designated(v, u)
        || !v.own_camps().any(|p| p == camp)
        || !high_priority(v, v.visible_threat(target)?)
    {
        return None;
    }
    if targets
        .support
        .iter()
        .any(|e| e.id == target && e.plot == plot)
    {
        return (weapon(v, u) == AttackMode::Melee && v.can_step(u.id, plot)).then_some(
            Command::Movement(MovementOrder::MoveUnit {
                unit: u.id,
                to: plot,
            }),
        );
    }
    let mode = weapon(v, u);
    let a = v.projected_attack(u.id, mode, plot)?;
    (a.target == CombatTarget::Unit(target)
        && v.visible_field_target(plot) == Some(a.target)
        && v.can_attack(u.id, mode, plot)
        && exchange(v, u, a, u.plot, false)?.safe(u.hp))
    .then_some(Command::Combat(CombatOrder::Attack {
        attacker: u.id,
        mode,
        plot,
    }))
}

fn select(
    v: &PlayerView<'_>,
    targets: &Targets,
    q: &mut SpatialQueries<'_>,
    u: &Unit,
    camp: PlotId,
) -> Option<Exchange> {
    if targets.enemies.is_empty() || u.attacks_remaining == 0 {
        return None;
    }
    let mode = weapon(v, u);
    let ranged = mode != AttackMode::Melee;
    let radius = 2 * (v.movement_allowance(u.id)?.q8() / 256) + occupation::weapon_range(v, u);
    let mut exchanges = Vec::new();
    let mut threats = 0;
    let mut moving = false;
    for e in &targets.enemies {
        if v.distance(u.plot, e.plot) > radius {
            continue;
        }
        let def = v.rules().unit(e.kind);
        let entry = targets.support.iter().any(|s| s.id == e.id);
        if !def.is_combat() && !entry {
            // Noncombat objectives with a valid position have no reverse
            // exchange. They can release a melee guard from its tile.
            if !moving
                && (v
                    .visible_occupation_target(e.id)
                    .is_some_and(|action| occupation::exposed(v, targets, e.plot, action))
                    || def.on_primary_layer()
                        && def.formation == c6_rules::FormationClass::Civilian
                        && targets.single_primary_target(v, e))
                && !q.occupation_positions(u.id, e.plot).is_empty()
            {
                moving = true;
            }
            continue;
        }
        let high = v.visible_threat(e.id).is_some_and(|t| high_priority(v, t));
        if !high && (moving || ranged) {
            continue;
        }
        let before = exchanges.len();
        if entry {
            for p in q
                .occupation_positions(u.id, e.plot)
                .iter()
                .filter(|p| p.occupant.is_none())
            {
                exchanges.push(Exchange {
                    victim: e.id,
                    plot: e.plot,
                    origin: p.plot,
                    later: p.next_turn,
                    damage: i32::from(e.hp),
                    received: 0,
                    incoming: 0,
                    retaliation: 0,
                    kills: true,
                });
            }
        } else if let Some(a) = v.projected_attack(u.id, mode, e.plot)
            && a.target == CombatTarget::Unit(e.id)
            && v.visible_field_target(e.plot) == Some(a.target)
        {
            for p in q
                .planned_positions(u.id, mode, e.plot, false)
                .iter()
                .filter(|p| p.occupant.is_none() && p.turn <= 2)
            {
                if let Some(candidate) = exchange(v, u, a, p.plot, p.turn > 1) {
                    exchanges.push(candidate)
                }
            }
        }
        if let Some(first) = exchanges.get(before) {
            moving |= first.retaliation == 0;
            if high {
                threats += 1;
            } else {
                exchanges.truncate(before);
            }
        }
    }
    // Target-list order breaks equal damage. An on-site attack can
    // displace a moving choice even when it deals less damage.
    exchanges.sort_by_key(|a| a.plot.index());
    let mut best: Option<Exchange> = None;
    for a in exchanges {
        if !a.safe(u.hp)
            || best.is_some_and(|b| a.damage <= b.damage && !(moving && a.origin == camp))
        {
            continue;
        }
        let last = threats == 1 && a.kills && !a.later;
        if !last {
            if a.origin != camp && (ranged || !moving) {
                continue;
            }
            if !ranged && a.retaliation != 0 && a.received > a.incoming {
                continue;
            }
        }
        moving = a.origin != camp;
        best = Some(a);
    }
    best
}

impl MinorSeat {
    // XP2's FindClosestUnit takes the first eligible planner in player
    // unit order. Its three-turn request is limited to the two turns
    // actually populated at activation (Planning::Manager).
    fn camp_defender<'a>(
        &self,
        v: &PlayerView<'a>,
        q: &mut SpatialQueries<'_>,
        camp: PlotId,
    ) -> Option<&'a Unit> {
        let occupied = v.units_in_slot_order().find(|(_, u)| {
            u.plot == camp
                && v.rules().unit(u.kind).formation == c6_rules::FormationClass::LandCombat
        });
        for (id, u) in v.units_in_slot_order() {
            if u.movement.is_zero()
                || u.charges > 0
                || !self.activation.available(id)
                || !designated(v, u)
                || !matches!(
                    TacticalOrder::for_unit(v, &self.operations, id),
                    Some(DefendHome { .. })
                )
            {
                continue;
            }
            if u.plot == camp {
                return Some(u);
            }
            if occupied.is_some()
                && v.rules().unit(u.kind).formation == c6_rules::FormationClass::LandCombat
            {
                continue;
            }
            let Some(mut plan) = q.prepare_reach(id, 2) else {
                continue;
            };
            if v.distance(u.plot, camp) > plan.bound() {
                continue;
            }
            if plan.reach().arrival(camp).is_some() {
                return Some(u);
            }
        }
        None
    }

    pub(in crate::npc) fn resume_camps(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
        let cmd = self.defend_camps(v, targets, &mut q);
        *scratch = q.into_scratch(None);
        cmd
    }
    pub(super) fn defend_camps(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        q: &mut SpatialQueries<'_>,
    ) -> Option<Command> {
        let Progress::Combat(mut pass) = self.activation.progress else {
            return None;
        };
        if pass == CampPass::Complete {
            return None;
        }
        while let Some(camp) = v
            .own_camps()
            .filter(|&p| {
                !matches!(pass,CampPass::After(last) if p.index()<=last.index())
                    && v.is_discovered(p)
            })
            .min_by_key(|p| p.index())
        {
            pass = CampPass::After(camp);
            self.activation.progress = Progress::Combat(pass);
            let Some(u) = self.camp_defender(v, q, camp) else {
                continue;
            };
            let unit = u.id;
            if let Some(a) = select(v, targets, q, u, camp) {
                if a.origin == u.plot {
                    if let Some(cmd) = camp_strike(v, targets, u, camp, a.plot, a.victim) {
                        self.activation.done.push(unit);
                        return Some(cmd);
                    }
                } else if let Some(cmd) = q
                    .ordered_route(unit, a.origin)
                    .and_then(|p| super::super::movement(v, u, p))
                {
                    self.activation.done.push(unit);
                    if !a.later
                        && a.origin != a.plot
                        && PendingStep::destination(&cmd) == Some(a.origin)
                    {
                        self.activation.queue(PendingStep::CampAttack {
                            unit: PendingActor::for_unit(v, &self.operations, unit),
                            from: a.origin,
                            camp,
                            plot: a.plot,
                            target: a.victim,
                        });
                    }
                    return Some(cmd);
                }
            } else if let Some(cmd) = targets
                .enemies
                .iter()
                .filter(|e| e.plot == u.plot)
                .find_map(|e| occupation::act(v, targets, unit, e.id))
            {
                self.activation.done.push(unit);
                return Some(cmd);
            }
            self.activation.done.push(unit);
            if u.plot == camp {
                if let Some(order) = rest(v, u) {
                    return Some(Command::Movement(order));
                }
                continue;
            }
            if let Some(cmd) = q
                .take_path_to(unit, camp)
                .and_then(|p| super::super::movement(v, u, p))
            {
                return Some(cmd);
            }
        }
        self.activation.progress = Progress::Combat(CampPass::Complete);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn immediate_damage_and_return_fire_must_leave_positive_hp() {
        let hit = Exchange {
            victim: UnitId::new(0),
            plot: PlotId::new(1),
            origin: PlotId::new(2),
            later: false,
            damage: 42,
            received: 17,
            incoming: 24,
            retaliation: 9,
            kills: true,
        };
        assert!(!hit.safe(41));
        assert!(hit.safe(42));
    }
}
