//! The dedicated barbarian camp pass follows coordinated high-priority
//! attacks. A lone defender can fight here without a field partner.
use super::*;
use c6_sim::movement::search::MovementPolicy as MovePolicy;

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

pub(super) fn designated(v: &PlayerView<'_>, u: &Unit) -> bool {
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

// ExecuteCampDefense reads the live victim after moving into position.
pub(in crate::npc::tactics) fn camp_strike(
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    target: UnitId,
) -> Option<Command> {
    let plot = v.npc_threat(target)?.unit.plot;
    if !v.is_visible(plot) {
        // The XP2 planner can retain a recently lost High target. Submit
        // to its current plot and let the operation resolve visibility.
        return Some(if weapon(v, u) == AttackMode::Melee {
            Command::Movement(MovementOrder::AttackMove {
                unit: u.id,
                destination: plot,
            })
        } else {
            Command::Combat(CombatOrder::RangeAttack {
                attacker: u.id,
                plot,
            })
        });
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
    (v.visible_target(mode, plot) == Some(CombatTarget::Unit(target))
        && v.visible_field_target(plot) == Some(CombatTarget::Unit(target))
        && v.can_attack(u.id, mode, plot))
    .then_some(Command::Combat(CombatOrder::Attack {
        attacker: u.id,
        mode,
        plot,
    }))
}

fn select(
    plans: &Plans,
    v: &PlayerView<'_>,
    targets: &Targets,
    u: &Unit,
    camp: PlotId,
) -> Option<Exchange> {
    if targets.enemies.is_empty() || u.attacks_remaining == 0 {
        return None;
    }
    let mode = weapon(v, u);
    let ranged = mode != AttackMode::Melee;

    let mut exchanges = Vec::new();
    let mut threats = 0;
    // This gate sees slot zero of every planner target, before filtering
    // positions for priority, occupancy, turn and survival.
    let attacks = plans.attacks(u.id);
    let mut moving = !plans.entries(u.id).is_empty()
        || attacks.iter().enumerate().any(|(i, a)| {
            a.reply_cost == 0 && !attacks[..i].iter().any(|prior| prior.target == a.target)
        });
    for e in &targets.enemies {
        if !plans.targeted(u.id, e) {
            continue;
        }
        let def = v.rules().unit(e.kind);
        let entry = targets.support.iter().any(|s| s.id == e.id);
        if !def.is_combat() && !entry {
            continue;
        }
        let mut projected = plans
            .attacks(u.id)
            .iter()
            .filter(|a| {
                a.mode == mode && a.target == CombatTarget::Unit(e.id) && a.target_plot == e.plot
            })
            .peekable();
        let high = if entry {
            plans.tier(e) == Some(Priority::High)
        } else {
            projected
                .peek()
                .is_some_and(|a| a.priority == Some(Priority::High))
        };
        if !high {
            continue;
        }
        // Threats count even when the only attack position is late or occupied.
        if !entry || plans.entries(u.id).iter().any(|a| a.target == e.id) {
            threats += 1;
        }
        if entry {
            for p in plans
                .entries(u.id)
                .iter()
                .filter(|p| p.target == e.id && p.turn <= 2)
            {
                exchanges.push(Exchange {
                    victim: e.id,
                    plot: e.plot,
                    origin: p.origin,
                    later: p.turn > 1,
                    damage: p.damage,
                    received: 0,
                    incoming: 0,
                    retaliation: 0,
                    kills: true,
                });
            }
        } else {
            for a in projected.filter(|a| {
                a.turn <= 2
                    && (a.tracked_hp.is_some()
                        || v.visible_field_target(e.plot) == Some(CombatTarget::Unit(e.id)))
            }) {
                exchanges.push(Exchange {
                    victim: e.id,
                    plot: e.plot,
                    origin: a.origin,
                    later: a.turn > 1,
                    damage: a.damage,
                    received: a.self_damage,
                    incoming: a.reply,
                    retaliation: a.reply_cost,
                    kills: a.kills,
                });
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
    fn camp_defender<'a>(
        &mut self,
        v: &PlayerView<'a>,
        q: &mut SpatialQueries<'_>,
        camp: PlotId,
    ) -> Option<&'a Unit> {
        let plans = &self.activation.battle.plans;
        let mut fallback = Vec::new();
        for (id, u) in v.units_in_slot_order() {
            // No stock UnitAiInfos grant UNITAI_DEFENDER. CreateDefender
            // assigns it to the guard, independently of patrol orders.
            if u.movement.is_zero() || !self.activation.available(id) || !designated(v, u) {
                continue;
            }
            if plans.has_planner(id) {
                if u.plot == camp || plans.reaches(id, camp, 3) {
                    return Some(u);
                }
            } else {
                // Units added after planning use TestMoveTo. Any reachable
                // planner wins over these candidates, even a later one.
                let distance = v.distance(u.plot, camp);
                if distance > 0
                    && q.ordered(id, camp, MovePolicy::MOVE)
                        .and_then(|p| p.last())
                        .is_some_and(|a| a.plot == camp && a.turn < 3)
                {
                    fallback.push((distance, id));
                }
            }
        }
        fallback.sort_by_key(|r| r.0);
        self.activation
            .field_orders
            .camp_moves
            .extend(fallback.into_iter().rev().map(|(_, id)| (camp, id)));
        None
    }

    pub(in crate::npc) fn resume_camps(
        &mut self,
        v: &PlayerView<'_>,
        targets: &Targets,
        scratch: &mut SpatialScratch,
    ) -> Option<Command> {
        let mut q = v.spatial_queries(std::mem::take(scratch));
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
        loop {
            let (camp, u) = if let Some((p, id)) = self.activation.field_orders.camp_moves.pop() {
                let Some(u) = v.own_unit(id) else { continue };
                (p, u)
            } else {
                let Some(camp) = v
                    .own_camps()
                    .filter(|&p| {
                        !matches!(pass,CampPass::After(last) if p<=last) && v.is_discovered(p)
                    })
                    .min()
                else {
                    break;
                };
                pass = CampPass::After(camp);
                self.activation.progress = Progress::Combat(pass);
                let Some(u) = self.camp_defender(v, q, camp) else {
                    continue;
                };
                (camp, u)
            };
            let unit = u.id;
            if let Some(a) = select(&self.activation.battle.plans, v, targets, u, camp) {
                if a.origin == u.plot {
                    if let Some(cmd) = camp_strike(v, targets, u, a.victim) {
                        return Some(cmd);
                    }
                } else if let Some(cmd) = q
                    .ordered(unit, a.origin, MovePolicy::MOVE)
                    .and_then(|p| super::super::movement(v, u, p))
                {
                    self.activation.done.push(unit);
                    if a.origin != a.plot {
                        self.activation.queue(PendingStep::CampAttack {
                            unit,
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
                return Some(cmd);
            }
            self.activation.done.push(unit);
            // ExecuteCampDefense with no victim calls ExecuteMoveToPlot
            // with saveMoves=false, including when already on the camp.
            let order = if u.plot == camp {
                (u.orders
                    != c6_sim::state::UnitOrders::active(c6_sim::state::UnitOperation::Fortify)
                    && v.can_fortify(unit))
                .then_some(Command::Movement(MovementOrder::FortifyUnit { unit }))
            } else {
                q.ordered(unit, camp, MovePolicy::MOVE)
                    .and_then(|p| super::super::movement(v, u, p))
            };
            if let Some(cmd) = order {
                self.activation.queue(PendingStep::FinishMoves(unit));
                return Some(cmd);
            }
            if v.can_finish_moves(unit) {
                return Some(Command::Movement(MovementOrder::FinishMoves { unit }));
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
