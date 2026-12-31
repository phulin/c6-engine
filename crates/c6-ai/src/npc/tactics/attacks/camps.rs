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

// The survival gate runs during selection. After an approach only the
// original controller, target and current legality authorize a strike.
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
        || v.visible_threat(target)?.unit.plot != plot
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
    let mut moving = false;
    for e in &targets.enemies {
        if !plans.targeted(u.id, e) {
            continue;
        }
        let def = v.rules().unit(e.kind);
        let entry = targets.support.iter().any(|s| s.id == e.id);
        if !def.is_combat() && !entry {
            // Noncombat objectives with a valid position have no reverse
            // exchange. They can release a melee guard from its tile.
            if !moving
                && (plans.entries(u.id).iter().any(|a| a.target == e.id)
                    || plans
                        .attacks(u.id)
                        .iter()
                        .any(|a| a.target == CombatTarget::Unit(e.id)))
            {
                moving = true;
            }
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
        if !high && (moving || ranged) {
            continue;
        }
        // Threats count even when the only attack position is late or occupied.
        if high && (!entry || plans.entries(u.id).iter().any(|a| a.target == e.id)) {
            threats += 1;
        }
        let before = exchanges.len();
        if entry {
            for p in plans.entries(u.id).iter().filter(|p| {
                p.target == e.id
                    && p.turn <= 2
                    && volley::occupant(v, targets, u, p.origin) == Some(None)
            }) {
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
        } else if v.visible_field_target(e.plot) == Some(CombatTarget::Unit(e.id)) {
            for a in projected
                .filter(|a| a.turn <= 2 && volley::occupant(v, targets, u, a.origin) == Some(None))
            {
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
        if let Some(first) = exchanges.get(before) {
            moving |= first.retaliation == 0;
            if !high {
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
    fn camp_defender<'a>(&self, v: &PlayerView<'a>, camp: PlotId) -> Option<&'a Unit> {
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
            if self.activation.battle.plans.reaches(id, camp, 2) {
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
            let Some(u) = self.camp_defender(v, camp) else {
                continue;
            };
            let unit = u.id;
            if let Some(a) = select(&self.activation.battle.plans, v, targets, u, camp) {
                if a.origin == u.plot {
                    if let Some(cmd) = camp_strike(v, targets, u, camp, a.plot, a.victim) {
                        self.activation.done.push(unit);
                        return Some(cmd);
                    }
                } else if let Some(cmd) = q
                    .ordered(unit, a.origin, MovePolicy::MOVE)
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
            // ExecuteCampDefense with no victim calls ExecuteMoveToPlot
            // with saveMoves=false, including when already on the camp.
            let order = if u.plot == camp {
                (u.standing_order != c6_sim::state::StandingOrder::Fortify && v.can_fortify(unit))
                    .then_some(Command::Movement(MovementOrder::FortifyUnit { unit }))
            } else {
                q.ordered(unit, camp, MovePolicy::MOVE)
                    .and_then(|p| super::super::movement(v, u, p))
            };
            if let Some(cmd) = order {
                self.activation.queue(PendingStep::FinishMoves {
                    unit: PendingActor::for_unit(v, &self.operations, unit),
                });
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
