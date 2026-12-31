//! A preparatory command may request one continuation. Consume it exactly
//! once, even when the observed state changed between orders or on restore.
use super::*;
use crate::npc::NpcOperation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Formation {
    kind: c6_core::UnitKind,
    strength: c6_rules::MilitaryFormation,
    group: c6_sim::state::world_mut::escorts::EscortGroup,
}

impl Formation {
    pub(super) fn current(v: &PlayerView<'_>, id: UnitId) -> Option<Self> {
        let u = v.own_unit(id)?;
        Some(Self {
            kind: u.kind,
            strength: u.formation,
            group: v.own_group(id)?,
        })
    }
}

/// The same unit may reach the expected plot under a different mission.
/// Only the original assignment can finish the action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct PendingActor {
    pub(super) id: UnitId,
    mission: Option<Mission>,
    formation: Option<Formation>,
}

impl PendingActor {
    pub(super) fn for_unit(v: &PlayerView<'_>, operations: &[NpcOperation], id: UnitId) -> Self {
        Self {
            id,
            formation: Formation::current(v, id),
            mission: TacticalOrder::for_unit(v, operations, id).and_then(|o| o.key()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum PendingStep {
    SwapGarrison {
        unit: PendingActor,
        from: PlotId,
        home: PlotId,
        guard: UnitId,
    },
    RampageAttack {
        target: CombatTarget,
        unit: PendingActor,
        from: PlotId,
        plot: PlotId,
        mode: AttackMode,
    },
    RampageOccupy {
        unit: PendingActor,
        plot: PlotId,
        target: UnitId,
    },
    Occupy(UnitId, c6_sim::combat::occupation::Action),
    CoastalRaid {
        unit: UnitId,
        plot: PlotId,
    },
    Pillage(UnitId),
    Skip(UnitId),
    ScoutShelter(UnitId),
    FinishAt {
        unit: PendingActor,
        to: PlotId,
    },
    CampAttack {
        unit: UnitId,
        target: UnitId,
    },
    Meet {
        unit: PendingActor,
        partner: PendingActor,
        from: PlotId,
    },
    Escort {
        unit: PendingActor,
        to: PlotId,
        target: PendingActor,
    },
    Promote {
        unit: PendingActor,
        from: PlotId,
        promotion: c6_core::PromotionKind,
    },
    // Even a blocked return order finishes the tactical unit.
    FinishMoves {
        unit: PendingActor,
    },
}

impl PendingStep {
    pub(super) fn destination(cmd: &Command) -> Option<PlotId> {
        match cmd {
            Command::Movement(
                MovementOrder::MoveUnit { to, .. }
                | MovementOrder::AttackMove {
                    destination: to, ..
                }
                | MovementOrder::MoveVia {
                    destination: to, ..
                },
            ) => Some(*to),
            _ => None,
        }
    }
}
impl Activation {
    pub(in crate::npc) fn approach_garrison(
        &mut self,
        v: &PlayerView<'_>,
        ops: &[NpcOperation],
        unit: UnitId,
        from: PlotId,
        guard: &Unit,
    ) {
        self.queue(PendingStep::SwapGarrison {
            unit: PendingActor::for_unit(v, ops, unit),
            from,
            home: guard.plot,
            guard: guard.id,
        });
    }

    pub(super) fn queue(&mut self, step: PendingStep) {
        assert!(
            self.pending.is_none(),
            "a movement can have only one continuation"
        );
        self.pending = Some(step);
    }
    pub(in crate::npc) fn next_pending(
        &mut self,
        v: &PlayerView<'_>,
        targets: &mut Targets,
        operations: &[NpcOperation],
    ) -> Option<Command> {
        use PendingStep::*;
        let assigned = |actor: PendingActor, origin: Option<PlotId>| {
            let u = v.own_unit(actor.id)?;
            (actor == PendingActor::for_unit(v, operations, actor.id)
                && origin.is_none_or(|p| p == u.plot))
            .then_some(u)
        };
        match self.pending.take()? {
            Meet {
                unit: actor,
                partner,
                from,
            } => {
                let unit = actor.id;
                let u = assigned(actor, None)?;
                if partner.mission != actor.mission
                    || partner != PendingActor::for_unit(v, operations, partner.id)
                    || v.own_unit(partner.id)?.plot != from
                {
                    return None;
                }
                if u.plot == from {
                    self.formations.link(v, unit, partner.id)
                } else {
                    self.approach_partner(v, partner, actor, u.plot)
                }
            }
            Escort {
                unit: actor,
                target,
                to,
            } => {
                let unit = actor.id;
                let u = assigned(actor, Some(to))?;
                if target != PendingActor::for_unit(v, operations, target.id)
                    || v.own_unit(target.id)?.plot != u.plot
                    || matches!(
                        actor.mission,
                        Some(Mission::Assault(..) | Mission::Tribe(..))
                    ) && target.mission != actor.mission
                {
                    return None;
                }
                self.formations.link(v, unit, target.id)
            }
            Promote {
                unit: actor,
                from,
                promotion,
            } => {
                let u = assigned(actor, Some(from))?;
                let unit = u.id;
                (u.standing_order == StandingOrder::None
                    && v.iter_legal_promotions(unit).any(|p| p == promotion))
                .then_some(Command::Unit(UnitOrder::PromoteUnit { unit, promotion }))
            }
            SwapGarrison {
                unit: actor,
                from,
                home,
                guard,
            } => {
                let unit = assigned(actor, Some(from))?.id;
                if !matches!(TacticalOrder::for_unit(v, operations, unit),
                    Some(Garrison { home_plot }) if home_plot == home)
                    || !v.owned_cities().any(|(_, c)| c.plot == home)
                    || v.own_unit(guard)?.plot != home
                    || !v.can_swap_units(unit, guard)
                {
                    return None;
                }
                self.done.extend([unit, guard]);
                Some(Command::Movement(MovementOrder::SwapUnits {
                    first: unit,
                    second: guard,
                }))
            }
            CoastalRaid { unit, plot } => v
                .iter_coastal_raid_targets(unit)
                .any(|p| p == plot)
                .then_some(Command::Combat(CombatOrder::CoastalRaid { unit, plot })),
            FinishAt { unit, to } => {
                let unit = assigned(unit, Some(to))?.id;
                finish(v, unit)
            }
            FinishMoves { unit } => {
                if assigned(unit, None).is_none() {
                    self.done.retain(|id| *id != unit.id);
                    return None;
                }
                finish(v, unit.id)
            }
            ScoutShelter(unit) => {
                let u = v.own_unit(unit)?;
                if u.standing_order != StandingOrder::Fortify && v.can_fortify(unit) {
                    if v.can_finish_moves(unit) {
                        self.queue(FinishMoves {
                            unit: PendingActor::for_unit(v, operations, unit),
                        });
                    }
                    Some(Command::Movement(MovementOrder::FortifyUnit { unit }))
                } else {
                    finish(v, unit)
                }
            }
            CampAttack { unit, target } => {
                targets.refresh(v);
                attacks::camp_strike(v, targets, v.own_unit(unit)?, target)
            }
            RampageAttack {
                unit,
                from,
                plot,
                mode,
                target,
            } => {
                let u = assigned(unit, Some(from))?;
                if v.visible_target(mode, plot) != Some(target) {
                    return None;
                }
                targets.refresh(v);
                rampage::attack(v, targets, u, mode, plot)
            }
            RampageOccupy { unit, plot, target } => {
                let unit = assigned(unit, Some(plot))?.id;
                targets.refresh(v);
                rampage::act_on_tile(v, targets, unit, target)
            }
            // Tactical queues these requests by unit ID. If the move stopped
            // early, CanStart examines the tile the unit actually reached.
            Occupy(unit, action) => v
                .can_occupy(unit, action)
                .then_some(Command::Combat(CombatOrder::Occupy(unit, action))),
            Pillage(unit) if v.can_pillage(unit) => {
                self.queue(Skip(unit));
                Some(Command::Combat(CombatOrder::Pillage { unit }))
            }
            Pillage(unit) | Skip(unit) => v
                .can_skip(unit)
                .then_some(Command::Movement(MovementOrder::SkipUnit { unit })),
        }
    }
}

fn finish(v: &PlayerView<'_>, unit: UnitId) -> Option<Command> {
    v.can_finish_moves(unit)
        .then_some(Command::Movement(MovementOrder::FinishMoves { unit }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_sim::Simulator;

    #[test]
    fn resumed_finish_consumes_once_even_if_commands_replan() {
        let sim = Simulator::new_stock(Default::default());
        let v = PlayerView::from_simulator(&sim, PlayerId::new(0)).unwrap();
        let (unit, _) = v
            .owned_units()
            .find(|(_, u)| !u.movement.is_zero() && v.rules().unit(u.kind).is_combat())
            .unwrap();
        let mut a = Activation::default();
        a.queue(PendingStep::ScoutShelter(unit));
        a.replan();
        let mut restored: Activation =
            bincode::deserialize(&bincode::serialize(&a).unwrap()).unwrap();
        let mut targets = Targets::default();
        assert_eq!(
            restored.next_pending(&v, &mut targets, &[]),
            Some(Command::Movement(MovementOrder::FortifyUnit { unit }))
        );
        assert!(matches!(
            restored.pending,
            Some(PendingStep::FinishMoves { .. })
        ));
        assert_eq!(
            restored.next_pending(&v, &mut targets, &[]),
            Some(Command::Movement(MovementOrder::FinishMoves { unit }))
        );
        assert_eq!(restored.next_pending(&v, &mut targets, &[]), None);
        assert!(restored.pending.is_none());
    }

    #[test]
    fn wrong_origin_or_wrong_owner_cancels_a_finish_without_leaving_pending_state() {
        let sim = Simulator::new_stock(Default::default());
        let v = PlayerView::from_simulator(&sim, PlayerId::new(0)).unwrap();
        let other = PlayerView::from_simulator(&sim, PlayerId::new(1)).unwrap();
        let (unit, u) = v
            .owned_units()
            .find(|(_, u)| !u.movement.is_zero())
            .unwrap();
        let wrong = v
            .neighbors(u.plot)
            .into_iter()
            .find(|p| p.is_some())
            .unwrap();
        let mut a = Activation::default();
        for (actor, to) in [(&v, wrong), (&other, u.plot)] {
            a.queue(PendingStep::FinishAt {
                unit: PendingActor::for_unit(&v, &[], unit),
                to,
            });
            assert!(
                a.next_pending(actor, &mut Targets::default(), &[])
                    .is_none()
            );
            assert!(a.pending.is_none());
        }
    }

    #[test]
    fn restored_actor_requires_the_same_members_even_when_the_group_slot_is_reused() {
        let sim = Simulator::new_stock(Default::default());
        let actor = PlayerId::new(0);
        let v = PlayerView::from_simulator(&sim, actor).unwrap();
        let (guard, u) = v
            .owned_units()
            .find(|(_, u)| v.rules().unit(u.kind).is_combat())
            .unwrap();
        let (charge, settler) = v
            .owned_units()
            .find(|(_, u)| !v.rules().unit(u.kind).is_combat())
            .unwrap();
        let mut state = sim.snapshot();
        let mut context = c6_sim::SimRuntime::setup();
        let mut w = state.world_mut(&mut context);
        w.move_unit(charge, u.plot);
        w.link_escort(guard, charge);
        let saved = Simulator::from_snapshot(state);
        let v = PlayerView::from_simulator(&saved, actor).unwrap();
        let mut a = Activation::default();
        a.done.push(guard);
        a.queue(PendingStep::FinishMoves {
            unit: PendingActor::for_unit(&v, &[], guard),
        });
        let mut restored: Activation =
            bincode::deserialize(&bincode::serialize(&a).unwrap()).unwrap();
        let mut changed = saved.snapshot();
        let mut w = changed.world_mut(&mut context);
        w.break_escort(guard);
        let replacement = w.spawn_unit(Unit {
            id: UnitId::NONE,
            plot: u.plot,
            ..*settler
        });
        w.link_escort(guard, replacement);
        let other = Simulator::from_snapshot(changed);
        let view = PlayerView::from_simulator(&other, actor).unwrap();
        assert_eq!(
            v.own_unit(guard).unwrap().escort,
            view.own_unit(guard).unwrap().escort
        );
        assert!(
            restored
                .next_pending(&view, &mut Targets::default(), &[])
                .is_none()
        );
        assert!(restored.available(guard));
        assert!(restored.pending.is_none());
    }
}
