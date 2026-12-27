//! A preparatory command may request one continuation. Consume it exactly
//! once, even when the observed state changed between orders or on restore.
use super::*;
use crate::npc::NpcOperation;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Formation {
    kind: c6_core::UnitKind,
    strength: c6_rules::MilitaryFormation,
    group: c6_state::world_mut::escorts::EscortGroup,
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
    Occupy {
        unit: PendingActor,
        plot: PlotId,
        target: UnitId,
    },
    CoastalRaid {
        unit: PendingActor,
        from: PlotId,
        plot: PlotId,
    },
    Pillage {
        unit: PendingActor,
        plot: PlotId,
        site: attacks::PillageSite,
    },
    ScoutShelter {
        unit: PendingActor,
        to: PlotId,
    },
    FinishAt {
        unit: PendingActor,
        to: PlotId,
    },
    CampAttack {
        unit: PendingActor,
        from: PlotId,
        camp: PlotId,
        plot: PlotId,
        target: UnitId,
    },
    Meet {
        unit: PendingActor,
        to: PlotId,
        partner: PendingActor,
        from: PlotId,
    },
    Escort {
        unit: PendingActor,
        to: PlotId,
        target: UnitId,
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
    fn actor_and_origin(self) -> (PendingActor, Option<PlotId>) {
        match self {
            Self::SwapGarrison { unit, from, .. }
            | Self::Promote { unit, from, .. }
            | Self::RampageAttack { unit, from, .. }
            | Self::CampAttack { unit, from, .. }
            | Self::CoastalRaid { unit, from, .. } => (unit, Some(from)),
            Self::RampageOccupy { unit, plot, .. }
            | Self::Occupy { unit, plot, .. }
            | Self::Pillage { unit, plot, .. } => (unit, Some(plot)),
            Self::Meet { unit, to, .. }
            | Self::Escort { unit, to, .. }
            | Self::FinishAt { unit, to }
            | Self::ScoutShelter { unit, to } => (unit, Some(to)),
            Self::FinishMoves { unit } => (unit, None),
        }
    }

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
        let step = self.pending.take()?;
        let (actor, origin) = step.actor_and_origin();
        let unit = actor.id;
        let u = v.own_unit(unit)?;
        if actor != PendingActor::for_unit(v, operations, unit) {
            self.done.retain(|id| *id != unit);
            return None;
        }
        if origin.is_some_and(|p| p != u.plot) {
            return None;
        }
        if matches!(
            step,
            CampAttack { .. }
                | RampageAttack { .. }
                | RampageOccupy { .. }
                | Occupy { .. }
                | Pillage { .. }
        ) {
            targets.refresh(v);
        }
        match step {
            Meet {
                partner, to, from, ..
            } => {
                if partner.mission != actor.mission
                    || partner != PendingActor::for_unit(v, operations, partner.id)
                    || !self.available(partner.id)
                    || v.own_unit(partner.id)?.plot != from
                    || !v.can_queue_move_to(partner.id, to)
                {
                    return None;
                }
                self.done.push(partner.id);
                self.queue(Escort {
                    unit: partner,
                    to,
                    target: unit,
                });
                Some(Command::Movement(MovementOrder::MoveTo {
                    unit: partner.id,
                    destination: to,
                }))
            }
            Escort { target, .. } => {
                if matches!(
                    actor.mission,
                    Some(Mission::Assault(..) | Mission::Tribe(..))
                ) && PendingActor::for_unit(v, operations, target).mission != actor.mission
                {
                    return None;
                }
                self.formations.link(v, unit, target)
            }
            Promote { promotion, .. } => (u.standing_order == StandingOrder::None
                && v.iter_legal_promotions(unit).any(|p| p == promotion))
            .then_some(Command::Unit(UnitOrder::PromoteUnit { unit, promotion })),
            SwapGarrison { home, guard, .. } => {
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
            CoastalRaid { plot, .. } => v
                .iter_coastal_raid_targets(unit)
                .any(|p| p == plot)
                .then_some(Command::Combat(CombatOrder::CoastalRaid { unit, plot })),
            FinishMoves { .. } | FinishAt { .. } => v
                .can_finish_moves(unit)
                .then_some(Command::Movement(MovementOrder::FinishMoves { unit })),
            ScoutShelter { .. } => {
                if u.movement.is_zero() {
                    return None;
                }
                rest(v, u).map(Command::Movement)
            }
            CampAttack {
                camp, plot, target, ..
            } => attacks::camp_strike(v, targets, u, camp, plot, target),
            RampageAttack {
                plot, mode, target, ..
            } => {
                if v.visible_target(mode, plot) != Some(target) {
                    return None;
                }
                rampage::attack(v, targets, u, mode, plot)
            }
            RampageOccupy { target, .. } => rampage::act_on_tile(v, targets, unit, target),
            Occupy { target, .. } => attacks::act(v, targets, unit, target),
            Pillage { plot, site, .. } => (attacks::site(v, targets, plot) == Some(site)
                && v.can_pillage(unit))
            .then_some(Command::Combat(CombatOrder::Pillage { unit })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use c6_sim::Simulator;

    #[test]
    fn resumed_finish_consumes_once_even_if_commands_replan() {
        let sim = Simulator::new_stock(Default::default());
        let v = PlayerView::from_simulator(&sim, PlayerId::new(0)).unwrap();
        let (unit, u) = v
            .owned_units()
            .find(|(_, u)| !u.movement.is_zero() && v.rules().unit(u.kind).is_combat())
            .unwrap();
        let mut a = Activation::default();
        a.queue(PendingStep::ScoutShelter {
            unit: PendingActor::for_unit(&v, &[], unit),
            to: u.plot,
        });
        a.replan();
        let mut restored: Activation =
            bincode::deserialize(&bincode::serialize(&a).unwrap()).unwrap();
        let mut targets = Targets::default();
        assert_eq!(
            restored.next_pending(&v, &mut targets, &[]),
            Some(Command::Movement(MovementOrder::FortifyUnit { unit }))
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
            a.queue(PendingStep::ScoutShelter {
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
        let mut log = c6_state::DeltaLog::new();
        let mut w = state.world_mut(&mut log);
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
        let mut w = changed.world_mut(&mut log);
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
