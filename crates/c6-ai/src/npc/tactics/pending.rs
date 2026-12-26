//! A movement command may request one continuation. Consume it exactly
//! once, even when the observed state changed between orders or on restore.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum PendingStep {
    RampageAttack {
        unit: UnitId,
        from: PlotId,
        plot: PlotId,
        mode: AttackMode,
    },
    RampageOccupy {
        unit: UnitId,
        plot: PlotId,
        target: UnitId,
    },
    Occupy {
        unit: UnitId,
        plot: PlotId,
        target: UnitId,
    },
    CoastalRaid {
        unit: UnitId,
        from: PlotId,
        plot: PlotId,
    },
    Pillage {
        unit: UnitId,
        plot: PlotId,
        site: attacks::PillageSite,
    },
    ScoutShelter {
        unit: UnitId,
        to: PlotId,
    },
    Retreat {
        unit: UnitId,
        to: PlotId,
    },
}

impl PendingStep {
    fn actor_and_origin(self) -> (UnitId, PlotId) {
        match self {
            Self::RampageAttack { unit, from, .. } | Self::CoastalRaid { unit, from, .. } => {
                (unit, from)
            }
            Self::RampageOccupy { unit, plot, .. }
            | Self::Occupy { unit, plot, .. }
            | Self::Pillage { unit, plot, .. } => (unit, plot),
            Self::Retreat { unit, to } | Self::ScoutShelter { unit, to } => (unit, to),
        }
    }

    pub(super) fn destination(cmd: &Command) -> Option<PlotId> {
        match cmd {
            Command::Movement(
                MovementOrder::MoveUnit { to, .. }
                | MovementOrder::MoveVia {
                    destination: to, ..
                },
            ) => Some(*to),
            _ => None,
        }
    }
}
impl Activation {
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
    ) -> Option<Command> {
        use PendingStep::*;
        let step = self.pending.take()?;
        let (unit, origin) = step.actor_and_origin();
        let u = v.own_unit(unit).filter(|u| u.plot == origin)?;
        if matches!(
            step,
            RampageAttack { .. } | RampageOccupy { .. } | Occupy { .. } | Pillage { .. }
        ) {
            targets.refresh(v);
        }
        match step {
            CoastalRaid { plot, .. } => v
                .iter_coastal_raid_targets(unit)
                .any(|p| p == plot)
                .then_some(Command::Combat(CombatOrder::CoastalRaid { unit, plot })),
            Retreat { .. } => (!u.movement.is_zero())
                .then_some(Command::Movement(MovementOrder::SkipUnit { unit })),
            ScoutShelter { .. } => {
                if u.movement.is_zero() {
                    return None;
                }
                let def = v.rules().unit(u.kind);
                Some(Command::Movement(
                    if def.is_combat() && def.domain == Domain::Land {
                        MovementOrder::FortifyUnit { unit }
                    } else {
                        MovementOrder::SkipUnit { unit }
                    },
                ))
            }
            RampageAttack { plot, mode, .. } => rampage::attack(v, targets, u, mode, plot),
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
        a.queue(PendingStep::ScoutShelter { unit, to: u.plot });
        a.replan();
        let mut restored: Activation =
            bincode::deserialize(&bincode::serialize(&a).unwrap()).unwrap();
        let mut targets = Targets::default();
        assert_eq!(
            restored.next_pending(&v, &mut targets),
            Some(Command::Movement(MovementOrder::FortifyUnit { unit }))
        );
        assert_eq!(restored.next_pending(&v, &mut targets), None);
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
            a.queue(PendingStep::ScoutShelter { unit, to });
            assert!(a.next_pending(actor, &mut Targets::default()).is_none());
            assert!(a.pending.is_none());
        }
    }
}
