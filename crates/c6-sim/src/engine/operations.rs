//! A request replaces the front before the domain tests whether it can start.
use super::{
    CombatOrder as C, Command, CommandError, CultureOrder as K, MovementOrder as M,
    ReligionOrder as R, UnitOrder as U, dispatch::Dispatch,
};
use crate::{
    WorldMut,
    combat::{
        air::Order as Air,
        weapons::{Launcher, Strike},
    },
    state::{GameState, UnitOperation as Op, UnitOrders},
};
use c6_core::{PlayerId, UnitId};

impl Command {
    pub(super) fn operation(&self, s: &GameState) -> Option<(UnitId, Op)> {
        Some(match *self {
            Self::Movement(
                ref movement @ (M::MoveTo { unit, destination }
                | M::SafeMove { unit, destination }
                | M::MoveVia {
                    unit, destination, ..
                }
                | M::ProjectedMove {
                    unit, destination, ..
                }
                | M::ExploreTo {
                    unit, destination, ..
                }
                | M::AttackMove { unit, destination }),
            ) => (
                unit,
                Op::MoveTo {
                    destination,
                    mode: movement.move_mode(),
                },
            ),
            Self::Movement(M::FortifyUnit { unit }) => (unit, Op::Fortify),
            Self::Movement(M::FortifyUntilHealed { unit }) => (unit, Op::Heal),
            Self::Movement(M::AutomateExplore { unit }) => (unit, Op::Explore),
            Self::Movement(M::Alert { unit }) => (unit, Op::Alert),
            Self::Movement(M::RestRepair { unit }) => (unit, Op::RestRepair),
            Self::Movement(M::SkipUnit { unit }) => (unit, Op::Skip),
            Self::Movement(M::Sleep { unit }) => (unit, Op::Sleep),
            Self::Movement(M::MoveToUnit { unit, target }) => (unit, Op::MoveToUnit { target }),
            Self::Movement(M::WaitFor { unit, target }) => (unit, Op::WaitFor { target }),
            Self::Movement(M::SwapUnits {
                unit,
                to,
                avoid_danger,
            }) => (unit, Op::Swap { to, avoid_danger }),
            Self::Combat(C::RangeAttack { attacker, plot }) => (attacker, Op::RangeAttack { plot }),
            Self::Combat(C::AirAttack { attacker, plot }) => (
                attacker,
                Op::AirAttack {
                    plot,
                    resume_patrol: false,
                },
            ),
            Self::Launch(Strike {
                launcher: Launcher::Unit(unit),
                device,
                target,
            }) => (
                unit,
                Op::Strike {
                    plot: target,
                    device,
                },
            ),
            Self::Unit(U::EstablishTradeRoute {
                trader,
                destination,
            }) => (trader, Op::EstablishTradeRoute { destination }),
            Self::Unit(U::FoundCity { settler, .. }) => (settler, Op::FoundCity),
            Self::Unit(U::ImproveTile {
                builder,
                improvement,
            }) => (
                builder,
                Op::Improve {
                    improvement,
                    plot: None,
                },
            ),
            Self::Unit(U::ImproveAdjacent {
                builder,
                plot,
                improvement,
            }) => (
                builder,
                Op::Improve {
                    improvement,
                    plot: Some(plot),
                },
            ),
            Self::Unit(U::BuilderAction { builder, action }) => (builder, Op::Build(action)),
            Self::Unit(U::BuildRoute { engineer }) => (engineer, Op::BuildRoute),
            Self::Unit(U::RepairRoute { unit }) => (unit, Op::RepairRoute),
            Self::Unit(U::BuildTunnel { engineer, mountain }) => {
                (engineer, Op::BuildTunnel { mountain })
            }
            Self::Culture(K::PerformConcert { unit, target }) => (
                unit,
                Op::PerformConcert {
                    target: target.unwrap_or(s.units().get(unit)?.plot),
                },
            ),
            Self::Culture(K::ExtractArtifact { unit }) => (unit, Op::ExtractArtifact),
            Self::Culture(K::CreatePark { naturalist, north }) => {
                (naturalist, Op::CreatePark { north })
            }
            Self::Combat(C::Pillage { unit }) => (unit, Op::Pillage),
            Self::Combat(C::PillageRoute { unit }) => (unit, Op::PillageRoute),
            Self::Combat(C::CoastalRaid { unit, plot }) => (unit, Op::CoastalRaid { plot }),
            Self::Combat(C::RaidClan { unit }) => (unit, Op::RaidClan),
            Self::Combat(C::DisperseClan { unit }) => (unit, Op::DisperseClan),
            Self::Religion(R::SpreadReligion { unit }) => (unit, Op::SpreadReligion),
            Self::Religion(R::ReligiousHeal { unit }) => (unit, Op::ReligiousHeal),
            Self::Religion(R::ConvertBarbarians { unit }) => (unit, Op::ConvertBarbarians),
            Self::Religion(R::Evangelize { apostle }) => (apostle, Op::Evangelize),
            Self::Religion(R::LaunchInquisition { apostle }) => (apostle, Op::LaunchInquisition),
            Self::Religion(R::RemoveHeresy { inquisitor }) => (inquisitor, Op::RemoveHeresy),
            Self::Religion(R::ActivateProphet { prophet }) => (prophet, Op::ActivateProphet),
            Self::Air(Air::Rebase { unit, base }) => (unit, Op::Rebase(base)),
            Self::Air(Air::Patrol { unit, plot }) => (unit, Op::Patrol(plot)),
            _ => return None,
        })
    }
}

impl WorldMut<'_> {
    pub(super) fn resume_pending(&mut self, actor: PlayerId, id: UnitId, kind: Op) {
        use Command::{Combat, Culture, Launch, Movement, Religion, Unit};
        let unit = id;
        let command = match kind {
            Op::EstablishTradeRoute { destination } => Unit(U::EstablishTradeRoute {
                trader: id,
                destination,
            }),
            Op::FoundCity => Unit(U::FoundCity {
                settler: id,
                name: String::new(),
            }),
            Op::Swap { to, avoid_danger } => Movement(M::SwapUnits {
                unit,
                to,
                avoid_danger,
            }),
            Op::Improve {
                improvement,
                plot: None,
            } => Unit(U::ImproveTile {
                builder: id,
                improvement,
            }),
            Op::Improve {
                improvement,
                plot: Some(plot),
            } => Unit(U::ImproveAdjacent {
                builder: id,
                improvement,
                plot,
            }),
            Op::Build(action) => Unit(U::BuilderAction {
                builder: id,
                action,
            }),
            Op::BuildRoute => Unit(U::BuildRoute { engineer: id }),
            Op::RepairRoute => Unit(U::RepairRoute { unit }),
            Op::BuildTunnel { mountain } => Unit(U::BuildTunnel {
                engineer: id,
                mountain,
            }),
            Op::PerformConcert { target } => Culture(K::PerformConcert {
                unit,
                target: Some(target),
            }),
            Op::CreatePark { north } => Culture(K::CreatePark {
                naturalist: id,
                north,
            }),
            Op::ExtractArtifact => Culture(K::ExtractArtifact { unit }),
            Op::RangeAttack { plot } => Combat(C::RangeAttack { attacker: id, plot }),
            Op::AirAttack { plot, .. } => Combat(C::AirAttack { attacker: id, plot }),
            Op::Strike { device, plot } => Launch(Strike {
                device,
                launcher: Launcher::Unit(id),
                target: plot,
            }),
            Op::Pillage => Combat(C::Pillage { unit }),
            Op::PillageRoute => Combat(C::PillageRoute { unit }),
            Op::CoastalRaid { plot } => Combat(C::CoastalRaid { unit, plot }),
            Op::RaidClan => Combat(C::RaidClan { unit }),
            Op::DisperseClan => Combat(C::DisperseClan { unit }),
            Op::SpreadReligion => Religion(R::SpreadReligion { unit }),
            Op::ConvertBarbarians => Religion(R::ConvertBarbarians { unit }),
            Op::ReligiousHeal => Religion(R::ReligiousHeal { unit }),
            Op::LaunchInquisition => Religion(R::LaunchInquisition { apostle: id }),
            Op::Evangelize => Religion(R::Evangelize { apostle: id }),
            Op::RemoveHeresy => Religion(R::RemoveHeresy { inquisitor: id }),
            Op::ActivateProphet => Religion(R::ActivateProphet { prophet: id }),
            Op::Rebase(base) => Command::Air(Air::Rebase { unit, base }),
            Op::Patrol(plot) => Command::Air(Air::Patrol { unit, plot }),
            Op::Alert => Movement(M::Alert { unit }),
            Op::Heal => Movement(M::FortifyUntilHealed { unit }),
            Op::Sleep => Movement(M::Sleep { unit }),
            Op::Skip => Movement(M::SkipUnit { unit }),
            Op::Explore => Movement(M::AutomateExplore { unit }),
            Op::MoveToUnit { target } => Movement(M::MoveToUnit { unit, target }),
            Op::WaitFor { target } => Movement(M::WaitFor { unit, target }),
            Op::RestRepair => Movement(M::RestRepair { unit }),
            Op::Fortify | Op::MoveTo { .. } | Op::Teleport => return,
        };
        // Manager::Activate drops a failed request from an earlier turn,
        // even if this unit still has less than its full movement.
        if !matches!(self.advance_operation(actor, id, kind, &command), Ok(true)) {
            // PopFront deactivates even an unstarted MakeTradeRoute.
            // Its handler finishes movement when the retry fails.
            if matches!(kind, Op::EstablishTradeRoute { .. }) {
                crate::movement::orders::clear(self, id, true);
            } else {
                self.complete_operation(id);
            }
        }
    }

    pub(super) fn submit_operation(
        &mut self,
        actor: PlayerId,
        id: UnitId,
        kind: Op,
        command: &Command,
    ) -> Result<bool, CommandError> {
        // Replacing an operation does not itself wake a sentry or a held unit.
        if kind == Op::Fortify && self.unit(id).is_waiting() {
            if self.unit(id).has_pending_operation() {
                crate::movement::orders::clear(self, id, false);
            }
            // CanStart rejects a waiting unit. Like any failed request
            // after spending movement, it can retry on the next activation.
            let u = self.unit(id);
            if u.movement < crate::movement::individual_movement(self.state(), u) {
                self.set_unit_orders(
                    id,
                    UnitOrders {
                        activity: u.orders.activity,
                        ..UnitOrders::pending(kind)
                    },
                );
            }
            return Ok(false);
        }
        // Upgrade copies ACTIVITY_OPERATION without its queue. Activate
        // then enters Continue directly. Start-only handlers do nothing.
        let previous = self.unit(id).orders;
        let continuing = previous == UnitOrders::OPERATING;
        if previous != UnitOrders::IDLE {
            crate::movement::orders::clear(self, id, true);
        }
        // Activate goes directly to MoveTo::Update. Only Start strips
        // the attack flag for a destination outside current sight.
        if continuing
            && let Command::Movement(M::AttackMove { destination, .. }) = command
            && destination.index() < self.state().board().plot_count()
        {
            self.set_unit_orders(id, UnitOrders::active(kind));
            self.advance_unit_move_to(actor, id, false);
            return Ok(false);
        }
        if continuing
            && !matches!(
                kind,
                Op::MoveTo { .. }
                    | Op::MoveToUnit { .. }
                    | Op::Explore
                    | Op::Fortify
                    | Op::Heal
                    | Op::Alert
                    | Op::RestRepair
                    | Op::RangeAttack { .. }
                    | Op::AirAttack { .. }
                    | Op::Strike { .. }
                    | Op::EstablishTradeRoute { .. }
            )
        {
            return Ok(false);
        }
        self.set_unit_orders(id, UnitOrders::pending(kind));
        let started = self.advance_operation(actor, id, kind, command)?;
        if !started {
            let u = self.unit(id);
            if u.movement >= crate::movement::individual_movement(self.state(), u) {
                self.complete_operation(id);
            }
            // Replacing the front operation does not wake a waiting unit
            // until Start succeeds. A failed swap can replace a held move.
            let activity = previous.without_operation().activity;
            if matches!(
                activity,
                crate::state::Activity::Sleep
                    | crate::state::Activity::Skip
                    | crate::state::Activity::Sentry
            ) {
                self.set_unit_orders(
                    id,
                    UnitOrders {
                        activity,
                        ..self.unit(id).orders
                    },
                );
            }
        }
        Ok(started && !continuing)
    }

    fn advance_operation(
        &mut self,
        actor: PlayerId,
        id: UnitId,
        kind: Op,
        command: &Command,
    ) -> Result<bool, CommandError> {
        // Manager::CanStart requires a plot. Unplaced reinforcements
        // are still on the roster and follow the normal failed-start rule.
        if self.unit(id).plot.is_none() {
            return Ok(false);
        }
        // Homeland can issue MoveTo with an invalid location. Start
        // succeeds, then Update finds no target and finishes immediately.
        if let Op::MoveTo { destination, .. } = kind
            && destination.is_none()
        {
            self.complete_operation(id);
            return Ok(true);
        }
        match Dispatch::execute_domain(self.reborrow(), actor, command) {
            Ok(()) => {
                let Some(u) = self.units().get(id) else {
                    return Ok(true);
                };
                if u.orders == UnitOrders::pending(kind) {
                    self.complete_operation(id);
                }
                Ok(true)
            }
            Err(CommandError::Rule(_) | CommandError::Move(_) | CommandError::Combat(_)) => {
                Ok(false)
            }
            Err(e) => Err(e),
        }
    }
}

// Windows 53, 1978638. Tactical visits a reinforcement without a plot.
#[test]
fn unplaced_reinforcement_cannot_start_skip_turn() {
    let mut sim = crate::Simulator::new_stock(crate::MatchConfig::default()).unwrap();
    let actor = sim.state().active_player();
    let unit = sim.state().players().get(actor).unwrap().units[0];
    let copy = *sim.state().units().get(unit).unwrap();
    let id = sim.world_mut().spawn_unplaced(copy);
    let skip = Command::Movement(M::SkipUnit { unit: id });
    assert!(!sim.submit_operation(actor, skip).unwrap());
    let after = sim.state().units().get(id).unwrap();
    assert_eq!(after.movement, copy.movement);
    assert_eq!(after.orders, UnitOrders::IDLE);
}

#[test]
fn a_failed_move_to_the_current_plot_leaves_a_sleeping_unit_asleep() {
    let mut sim = crate::Simulator::new_stock(crate::MatchConfig::default()).unwrap();
    let actor = sim.state().active_player();
    let id = sim.state().players().get(actor).unwrap().units[0];
    let destination = sim.state().units().get(id).unwrap().plot;
    sim.world_mut().set_unit_orders(id, UnitOrders::SLEEP);
    let order = Command::Movement(M::ProjectedMove {
        unit: id,
        destination,
        known_only: true,
        avoid_land_danger: false,
        avoid_hostile: false,
    });
    assert!(!sim.submit_operation(actor, order).unwrap());
    assert_eq!(
        sim.state().units().get(id).unwrap().orders,
        UnitOrders::SLEEP
    );
}

#[test]
fn a_failed_start_after_spending_movement_gets_only_one_retry() {
    let mut sim = crate::Simulator::new_stock(crate::MatchConfig::default()).unwrap();
    let actor = sim.state().active_player();
    let id = sim.state().players().get(actor).unwrap().units[0];
    let target = id; // MoveToUnit requires a different plot.
    let kind = Op::MoveToUnit { target };
    let request = Command::Movement(M::MoveToUnit { unit: id, target });
    sim.world_mut()
        .set_unit_movement(id, c6_core::MovementPoints::ZERO);
    assert!(!sim.submit_operation(actor, request).unwrap());
    let mut w = sim.world_mut();
    assert_eq!(w.unit(id).orders, UnitOrders::pending(kind));
    // Still short of full movement when the previous request is retried.
    w.set_turn(w.state().turn() + 1);
    w.resume_pending(actor, id, kind);
    assert_eq!(w.unit(id).orders, UnitOrders::IDLE);
}

#[test]
fn a_held_unit_that_spent_its_moves_keeps_a_failed_fortification() {
    let mut sim = crate::Simulator::new_stock(crate::MatchConfig::default()).unwrap();
    let actor = sim.state().active_player();
    let id = sim.state().players().get(actor).unwrap().units[0];
    sim.world_mut().set_unit_orders(id, UnitOrders::SKIP);
    sim.world_mut()
        .set_unit_movement(id, c6_core::MovementPoints::ZERO);
    let order = Command::Movement(M::FortifyUnit { unit: id });
    assert!(!sim.submit_operation(actor, order).unwrap());
    let orders = sim.state().units().get(id).unwrap().orders;
    assert_eq!(orders.kind(), Some(Op::Fortify));
    assert_eq!(orders.activity, UnitOrders::SKIP.activity);
}

#[test]
fn a_failed_swap_replacing_a_held_move_keeps_the_hold() {
    let mut sim = crate::Simulator::new_stock(crate::MatchConfig::default()).unwrap();
    let actor = sim.state().active_player();
    let unit = sim.state().players().get(actor).unwrap().units[0];
    let mut w = sim.world_mut();
    let to = w.unit(unit).plot;
    w.set_unit_movement(unit, c6_core::MovementPoints::ZERO);
    w.set_unit_orders(
        unit,
        UnitOrders::held(Op::MoveTo {
            destination: to,
            mode: crate::state::MoveMode::Ordinary,
        }),
    );
    let request = Command::Movement(M::SwapUnits {
        unit,
        to,
        avoid_danger: false,
    });
    assert!(!sim.submit_operation(actor, request).unwrap());
    let u = sim.state().units().get(unit).unwrap();
    assert!(u.is_waiting());
    assert!(matches!(u.orders.kind(), Some(Op::Swap { .. })));
}
