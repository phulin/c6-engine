//! Player::TurnManager checks each unit's front operation while restoring
//! readiness. Operation updates run separately once formations are ready.
use super::{GameEvent, Simulator, StandingOrder, Unit};
use crate::movement;
use c6_core::{PlayerId, UnitId};
use c6_state::UnitInstance;

impl Simulator {
    // Targets refreshes the roster on both boundaries, aging it only
    // on activation. The closing survey includes units seen by scouts.
    pub(super) fn survey_armies(&mut self, actor: PlayerId, activation: bool) {
        if self.state.players().get(actor).is_some_and(|p| {
            p.kind == c6_state::PlayerKind::Barbarian
                || activation && p.kind == c6_state::PlayerKind::Major
        }) {
            crate::espionage::survey(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                &mut self.runtime,
                actor,
                activation,
            );
        }
    }

    pub(super) fn next_instance(
        &self,
        actor: PlayerId,
        cursor: usize,
    ) -> Option<(usize, UnitInstance)> {
        self.state.players().get(actor)?.next_unit_instance(cursor)
    }

    pub(super) fn publish_unit_arrivals(&mut self) {
        self.resolve_arrivals();
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
        self.publish_sight();
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
    }

    pub(super) fn activate_units(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        self.publish_unit_arrivals();
        let mut cursor = 0;
        // A callback can remove later units, return levies, or add units
        // into a previously vacant slot. Never restart at a lower slot.
        while let Some((slot, instance)) = self.next_instance(actor, cursor) {
            cursor = slot + 1;
            match instance {
                UnitInstance::Unit(id) => self.restore_unit(id),
                UnitInstance::Spy(index) => {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    crate::espionage::check_operation(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                        index,
                        events,
                    );
                    self.publish_unit_arrivals();
                }
            }
        }
    }

    fn restore_unit(&mut self, id: UnitId) {
        let Some(u) = self.state.units().get(id) else {
            return;
        };
        let max_mp = movement::individual_movement(&self.rules, &self.state, u);
        let attacks = crate::combat::attacks_per_turn(&self.rules, &self.state, u);
        let eligible = self
            .state
            .players()
            .get(u.owner)
            .is_some_and(|p| p.kind != c6_state::PlayerKind::Barbarian)
            && (self.state.flight(id).is_none_or(|f| f.patrol.is_none())
                || super::super::healing::after_action(&self.rules, &self.state, u));
        let wake = match u.standing_order {
            StandingOrder::HeldHeal
            | StandingOrder::FortifyUntilHealed
            | StandingOrder::HeldRestRepair
            | StandingOrder::RestRepair => {
                u.hp >= Unit::MAX_HP
                    || movement::orders::healing_blocked(&self.rules, &self.state, u)
            }
            _ if u.is_on_alert() => {
                movement::orders::enemy_in_sight(&self.rules, &self.state, &self.runtime, u)
            }
            _ => false,
        };
        // Held moves wait for the controller to replace or continue them,
        // including barbarian orders (Standard 19815) and moves held on a
        // fortification (Standard 44, 230748).
        let defer_start = self.automation_after_orders(u.owner);
        let continuing = matches!(u.standing_order, StandingOrder::MoveTo { .. });
        let mut world = self.state.world_mut(&mut self.deltas);
        // Manager::Continue starts with a fresh path. A held MoveVia
        // has yet to run its supplied first leg, so keep that request.
        if continuing {
            world.take_waypoints(id);
        }
        world.edit_unit(id, |u| {
            u.movement = max_mp;
            u.movement_start = max_mp;
            u.has_moved = false;
            u.moved_into_zoc = false;
            u.attacks_remaining = attacks;
            u.acted_this_turn = false;
            u.eligible_to_heal = eligible;
            if !wake {
                match u.standing_order {
                    StandingOrder::HeldExplore => {
                        u.standing_order = StandingOrder::AutomateExploration
                    }
                    StandingOrder::QueuedMoveTo {
                        destination,
                        allow_attack,
                    }
                    | StandingOrder::HeldMoveTo {
                        destination,
                        allow_attack,
                    } if !defer_start => {
                        u.standing_order = StandingOrder::MoveTo {
                            destination,
                            allow_attack,
                        };
                    }
                    _ => {}
                }
            }
        });
        if wake {
            world.complete_operation(id);
        }
        world.check_promotion_notification(id);
    }

    fn finish_front_operation(&mut self, id: UnitId) {
        self.state
            .world_mut(&mut self.deltas)
            .complete_operation(id);
        self.advance_teleports(id);
        self.publish_unit_arrivals();
    }

    // DoTurnDeactivate runs automation before handing control to the next
    // seat. Fortify leaves an operation pending after its first segment.
    // Continue updates it again only while movement remains. A held request
    // still waits for restored movement, and completed sentries have no queue.
    pub(in crate::engine) fn finish_unit_orders(
        &mut self,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
    ) {
        self.run_automation(actor, events, false);
    }

    /// Windows records FinishMoves after the trader arrives and reveals
    /// tiles, before later units act. Return its balance before the debit.
    #[cfg(feature = "native-replay")]
    pub fn next_recorded_trader(&mut self) -> Option<(UnitId, c6_core::MovementPoints)> {
        assert!(self.external_ai && self.finished_orders.is_none());
        self.run_automation(self.state.active_player(), &mut Vec::new(), true)
    }

    fn run_automation(
        &mut self,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
        pause_at_trader: bool,
    ) -> Option<(UnitId, c6_core::MovementPoints)> {
        #[cfg(feature = "native-replay")]
        let mut surveyed = false;
        let human = self
            .state
            .players()
            .get(actor)
            .unwrap()
            .human_difficulty
            .is_some();
        #[cfg(feature = "native-replay")]
        let (mut cursor, returned) = std::mem::take(&mut self.automation_cursor);
        // XP2 checks completion after FinishMoves (Standard seed 44,
        // 179719). Resume this trader before visiting another roster slot.
        #[cfg(feature = "native-replay")]
        if let Some(route) = returned {
            crate::economy::trade::complete_route(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                route,
            );
        }
        #[cfg(not(feature = "native-replay"))]
        let mut cursor = 0;
        while let Some((slot, instance)) = self.next_instance(actor, cursor) {
            cursor = slot + 1;
            // DoAutomation walks one live roster. A Trader's new road
            // and sight can affect later MoveTo orders in this same pass.
            let id = match instance {
                UnitInstance::Spy(index) => {
                    crate::espionage::finish_operation(
                        &mut self.state.world_mut(&mut self.deltas),
                        actor,
                        index,
                    );
                    continue;
                }
                UnitInstance::Unit(id) => id,
            };
            let Some(u) = self.state.units().get(id) else {
                continue;
            };
            if u.hp > 0 && self.rules.unit(u.kind).flags.is_trader {
                // Dispatch already consumed the first step. Recheck the
                // live edge in case an earlier operation recalled the unit.
                let route = self.state.trade_routes().iter().find_map(|(key, route)| {
                    (route.trader_unit == id
                        && route.owner == actor
                        && route.started_turn < self.state.turn())
                    .then_some(key)
                });
                if let Some(key) = route {
                    let movement = u.movement;
                    let can_move = !movement.is_zero();
                    let returned = crate::economy::trade::advance_route(
                        &self.rules,
                        &mut self.state.world_mut(&mut self.deltas),
                        key,
                        can_move,
                    );
                    self.publish_unit_arrivals();
                    if pause_at_trader && can_move {
                        #[cfg(feature = "native-replay")]
                        {
                            self.automation_cursor = (cursor, returned.then_some(key));
                        }
                        return Some((id, movement));
                    }
                    if returned {
                        crate::economy::trade::complete_route(
                            &self.rules,
                            &mut self.state.world_mut(&mut self.deltas),
                            key,
                        );
                    }
                    continue;
                }
            }
            if u.hp > 0 && u.has_pending_operation() && !u.movement.is_zero() {
                if let StandingOrder::HeldRangeAttack { plot } = u.standing_order
                    && self.state.players().get(actor).unwrap().kind
                        == c6_state::PlayerKind::Barbarian
                {
                    self.continue_attack_order(actor, id, plot, u.standing_order, events);
                    continue;
                }
                // AI players can replace unfinished routes before closing automation.
                // Windows Standard events 9670 (minor) and 11799 (major).
                // An unreplaced barbarian hold starts here after movement
                // refresh (117750, then Start at 122757).
                if self.automation_after_orders(actor)
                    && matches!(
                        u.standing_order,
                        StandingOrder::MoveTo { .. }
                            | StandingOrder::QueuedMoveTo { .. }
                            | StandingOrder::HeldMoveTo { .. }
                    )
                {
                    // Returning scouts reassess the approach to the occupied
                    // camp after the other teams have moved. One point can be
                    // enough for another step (Online 22186). Ordinary MoveTo
                    // would discard the order because the guard is still there.
                    let returning = u.tribe.is_some_and(|tribe| {
                        let t = &self.state.tribes()[tribe.index()];
                        t.alive
                            && t.scout == id
                            && matches!(
                                u.standing_order,
                                StandingOrder::MoveTo { destination, .. } if destination == t.camp
                            )
                    });
                    // Another unit can vacate the next tile after the first
                    // attempt (Standard 51953, 52419, 52873). Recheck known
                    // terrain so the unit cannot detour into the fog.
                    let retry = u.has_moved
                        && !human
                        && matches!(
                            u.standing_order,
                            StandingOrder::MoveTo {
                                allow_attack: false,
                                ..
                            }
                        );
                    // Do not discard the settler's restriction when
                    // checking again after military moves (Standard 59405).
                    let avoid_capture = u.avoid_capture;
                    // Standard 44, 284097. Closing automation sees the
                    // route through the archer's vacated post. Keep the
                    // activation threats as well (Standard 43, 143946).
                    #[cfg(feature = "native-replay")]
                    if avoid_capture
                        && !surveyed
                        && let Some((owner, initial)) = &mut self.initial_danger
                        && *owner == actor
                    {
                        let mut q = movement::SpatialQueries::new(
                            &self.rules,
                            &self.state,
                            &self.runtime,
                            actor,
                        );
                        initial.extend_capture(&mut q);
                        surveyed = true;
                    }
                    let projection = if returning || retry || avoid_capture {
                        // Plain MoveTo (Standard 40618) and a civilian's
                        // projected move (seed 46, 98345) retain voluntary
                        // stops. Known-only orders without capture avoidance
                        // discard waypoints so they can retry after other units move.
                        if returning {
                            self.state.world_mut(&mut self.deltas).take_waypoints(id);
                        }
                        Some(if returning {
                            crate::engine::orders::RouteOrder::Projected(false)
                        } else {
                            crate::engine::orders::RouteOrder::KnownProjected(avoid_capture)
                        })
                    } else {
                        None
                    };
                    self.continue_move_order(actor, id, projection, events);
                    continue;
                }
                if human && u.is_on_alert() {
                    self.continue_alert(id);
                    continue;
                }
                // A human Heal issued on zero movement is still unstarted.
                // Only this pass checks the live stack before its first Update.
                if human && u.standing_order == StandingOrder::HeldHeal {
                    if movement::orders::can_heal(
                        &self.rules,
                        &self.state,
                        &self.runtime,
                        actor,
                        id,
                    ) {
                        movement::orders::fortify(
                            &self.rules,
                            &mut self.state.world_mut(&mut self.deltas),
                            id,
                            true,
                        );
                    } else {
                        self.finish_front_operation(id);
                    }
                    continue;
                }
                if !matches!(
                    u.standing_order,
                    StandingOrder::Fortify
                        | StandingOrder::QueuedFortify
                        | StandingOrder::FortifyUntilHealed
                ) {
                    continue;
                }
                // Heal remains an operation even at full fortification. Its
                // turn-start check can wake the unit but never adds defense.
                // Continue runs before CheckComplete in closing automation.
                let healing = u.standing_order == StandingOrder::FortifyUntilHealed;
                let blocked =
                    healing && movement::orders::healing_blocked(&self.rules, &self.state, u);
                movement::orders::fortify(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    id,
                    healing,
                );
                if blocked {
                    self.finish_front_operation(id);
                }
            }
        }
        None
    }

    // Activate continues an operation directly. A sentry or a prior HOLD
    // instead goes through CanStart, so even a new stack can prevent a start.
    fn continue_alert(&mut self, id: UnitId) {
        let u = self.state.units().get(id).unwrap();
        let wake = if u.standing_order == StandingOrder::Alert {
            movement::orders::enemy_in_sight(&self.rules, &self.state, &self.runtime, u)
        } else {
            !movement::orders::can_alert(&self.rules, &self.state, &self.runtime, u.owner, id)
        };
        self.state.world_mut(&mut self.deltas).edit_unit(id, |u| {
            // Update adds defense before CheckComplete sees a new enemy.
            if !wake || u.standing_order == StandingOrder::Alert {
                movement::orders::alert(&self.rules, u);
            }
            if wake {
                u.standing_order = StandingOrder::None;
            }
        });
    }

    fn automation_after_orders(&self, actor: PlayerId) -> bool {
        // With an external AI, its recorded orders arrive after activation.
        // Stock matches own their automation and can continue immediately.
        #[cfg(feature = "native-replay")]
        if self.external_ai {
            return true;
        }
        let p = self.state.players().get(actor).unwrap();
        p.human_difficulty.is_some()
            || matches!(
                p.kind,
                c6_state::PlayerKind::Barbarian | c6_state::PlayerKind::CityState
            )
    }

    fn continue_attack_order(
        &mut self,
        actor: PlayerId,
        id: UnitId,
        plot: c6_core::PlotId,
        order: StandingOrder,
        events: &mut Vec<GameEvent>,
    ) {
        let command = if matches!(order, StandingOrder::HeldAirAttack { .. }) {
            crate::CombatOrder::AirAttack { attacker: id, plot }
        } else {
            crate::CombatOrder::RangeAttack { attacker: id, plot }
        };
        if let Ok(plan) = self.prepare_combat(actor, &command) {
            let updated = matches!(plan, crate::engine::domains::combat::Plan::Attack(_));
            self.apply_combat(actor, plan, events);
            // Only Update restores INTERCEPT. A canceled or invalid
            // order never reaches it. MoveChildren may have placed
            // the fighter on its carrier while the order was held.
            if updated
                && matches!(
                    order,
                    StandingOrder::HeldAirAttack {
                        resume_patrol: true,
                        ..
                    }
                )
                && let Some(u) = self.state.units().get(id).filter(|u| u.hp > 0)
            {
                let plot = u.plot;
                self.state
                    .world_mut(&mut self.deltas)
                    .patrol(id, Some(plot));
            }
            self.publish_unit_arrivals();
        } else {
            self.finish_front_operation(id);
        }
    }

    fn continue_move_order(
        &mut self,
        actor: PlayerId,
        id: UnitId,
        projection: Option<crate::engine::orders::RouteOrder>,
        events: &mut Vec<GameEvent>,
    ) {
        if let StandingOrder::HeldMoveTo {
            destination,
            allow_attack,
        }
        | StandingOrder::QueuedMoveTo {
            destination,
            allow_attack,
        } = self.state.units().get(id).unwrap().standing_order
        {
            self.state.world_mut(&mut self.deltas).edit_unit(id, |u| {
                u.standing_order = StandingOrder::MoveTo {
                    destination,
                    allow_attack,
                };
            });
        }
        self.advance_unit_move_to(actor, id, true, projection, events);
        // An attack can finish the route without taking a normal step.
        self.publish_unit_arrivals();
    }

    pub(super) fn resume_orders(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        let mut cursor = 0;
        while let Some((slot, instance)) = self.next_instance(actor, cursor) {
            cursor = slot + 1;
            let UnitInstance::Unit(id) = instance else {
                continue;
            };
            let Some(u) = self
                .state
                .units()
                .get(id)
                .filter(|u| u.has_pending_operation())
            else {
                continue;
            };
            // An AI can replace an unfinished fortification after movement
            // is restored. Only the next order or closing automation should
            // grant the second turn of defense (Windows, Online 5359).
            if u.standing_order == StandingOrder::Fortify
                && self
                    .state
                    .players()
                    .get(actor)
                    .unwrap()
                    .computer_difficulty()
                    .is_some()
            {
                continue;
            }
            // For human Alert and Heal, TurnStartCheck can wake a unit.
            // Starting a held request waits for closing automation.
            if (u.is_on_alert() || u.standing_order == StandingOrder::HeldHeal)
                && self
                    .state
                    .players()
                    .get(actor)
                    .unwrap()
                    .human_difficulty
                    .is_some()
            {
                continue;
            }
            // A prior-turn HOLD wakes before the queued operation starts.
            // Manager::Activate rechecks CanStart here. A new recruit on
            // the same plot may now prevent a human from fortifying.
            let order = u.standing_order;
            if matches!(
                order,
                StandingOrder::QueuedFortify | StandingOrder::HeldFortify
            ) && self.automation_after_orders(actor)
                && self
                    .state
                    .players()
                    .get(actor)
                    .unwrap()
                    .computer_difficulty()
                    .is_some()
            {
                continue;
            }
            if matches!(
                order,
                StandingOrder::HeldFortify
                    | StandingOrder::QueuedFortify
                    | StandingOrder::HeldHeal
                    | StandingOrder::HeldRestRepair
            ) {
                self.state
                    .world_mut(&mut self.deltas)
                    .edit_unit(id, |u| u.standing_order = StandingOrder::None);
                let can_start = match order {
                    StandingOrder::HeldFortify | StandingOrder::QueuedFortify => {
                        movement::orders::can_fortify
                    }
                    StandingOrder::HeldHeal => movement::orders::can_heal,
                    StandingOrder::HeldRestRepair => movement::orders::can_rest_repair,
                    _ => unreachable!(),
                };
                if !can_start(&self.rules, &self.state, &self.runtime, actor, id) {
                    continue;
                }
            }
            match order {
                StandingOrder::Teleport | StandingOrder::HeldTeleport => {
                    self.advance_teleports(id);
                    self.publish_unit_arrivals();
                }
                StandingOrder::HeldMoveToUnit { target }
                | StandingOrder::HeldWaitFor { target } => {
                    let u = self.state.units().get(id).unwrap();
                    if u.movement.is_zero()
                        && (matches!(order, StandingOrder::HeldWaitFor { .. })
                            || self
                                .state
                                .units()
                                .get(target)
                                .is_some_and(|other| other.plot != u.plot))
                    {
                        continue;
                    }
                    // These registered handlers have no path update. A live
                    // target completes MoveToUnit. No unit stays busy between
                    // synchronous commands for WaitFor. Lost targets expire.
                    self.finish_front_operation(id);
                }
                StandingOrder::HeldStrike { device, plot } => {
                    use crate::combat::weapons;
                    let strike = weapons::Strike {
                        device,
                        launcher: weapons::Launcher::Unit(id),
                        target: plot,
                    };
                    if weapons::validate(
                        &self.rules,
                        self.stock_ids,
                        &self.state,
                        &self.runtime,
                        actor,
                        strike,
                    )
                    .is_ok()
                    {
                        self.launch_or_hold(actor, strike, events);
                        self.publish_unit_arrivals();
                    } else {
                        self.finish_front_operation(id);
                    }
                }
                // The barbarian controller can replace a held shot after
                // movement refresh (Windows Standard 43, 61277 and 64254).
                StandingOrder::HeldRangeAttack { .. }
                    if self.state.players().get(actor).unwrap().kind
                        == c6_state::PlayerKind::Barbarian => {}
                StandingOrder::HeldRangeAttack { plot }
                | StandingOrder::HeldAirAttack { plot, .. } => {
                    self.continue_attack_order(actor, id, plot, order, events);
                }
                StandingOrder::MoveTo { .. } => {
                    if !self.automation_after_orders(actor) {
                        self.continue_move_order(actor, id, None, events);
                    }
                }
                StandingOrder::AutomateExploration => self.advance_exploration(actor, id, events),
                StandingOrder::Alert | StandingOrder::HeldAlert | StandingOrder::AlertSentry => {
                    self.continue_alert(id);
                }
                StandingOrder::HeldRestRepair | StandingOrder::RestRepair => {
                    self.state
                        .world_mut(&mut self.deltas)
                        .edit_unit(id, movement::orders::rest_repair);
                }
                StandingOrder::HeldHeal => {
                    // The prior hold has expired. Keep the operation
                    // interruptible through this seat's decisions.
                    self.state.world_mut(&mut self.deltas).edit_unit(id, |u| {
                        u.standing_order = StandingOrder::FortifyUntilHealed;
                    });
                }
                StandingOrder::HeldFortify
                | StandingOrder::QueuedFortify
                | StandingOrder::Fortify => {
                    movement::orders::fortify(
                        &self.rules,
                        &mut self.state.world_mut(&mut self.deltas),
                        id,
                        false,
                    );
                }
                _ => {}
            }
        }
    }
}

#[test]
fn computer_fortification_waits_for_the_order_after_restoring_moves() {
    use crate::{Command, MovementOrder};

    let mut sim = Simulator::new_stock(crate::world::MatchConfig::default());
    let actor = sim.state.active_player();
    let unit = sim
        .state
        .players()
        .get(actor)
        .unwrap()
        .units
        .iter()
        .copied()
        .find(|&id| sim.state.units().get(id).unwrap().kind == sim.stock_ids().warrior)
        .unwrap();
    let fortify = Command::Movement(MovementOrder::FortifyUnit { unit });
    sim.execute(
        actor,
        Command::Movement(MovementOrder::FinishMoves { unit }),
    )
    .unwrap();
    sim.execute(actor, fortify.clone()).unwrap();
    assert!(sim.state.units().get(unit).unwrap().is_waiting());
    sim.finish_unit_turn(actor);
    let u = sim.state.units().get(unit).unwrap();
    assert!(!u.is_waiting() && u.has_pending_operation());
    assert_eq!(u.standing_order, StandingOrder::QueuedFortify);
    #[cfg(feature = "native-replay")]
    {
        sim.external_ai = true;
    }
    sim.activate_units(actor, &mut vec![]);
    sim.resume_orders(actor, &mut vec![]);
    if sim.automation_after_orders(actor) {
        let u = sim.state.units().get(unit).unwrap();
        assert_eq!(u.standing_order, StandingOrder::QueuedFortify);
        assert_eq!(u.fortified_turns, 0);
        sim.execute(actor, fortify.clone()).unwrap();
    }
    sim.execute(
        actor,
        Command::Movement(MovementOrder::FinishMoves { unit }),
    )
    .unwrap();
    assert!(sim.state.units().get(unit).unwrap().movement.is_zero());
    sim.finish_unit_orders(actor, &mut vec![]);
    sim.activate_units(actor, &mut vec![]);
    sim.resume_orders(actor, &mut vec![]);
    let u = sim.state.units().get(unit).unwrap();
    assert_eq!(u.fortified_turns, 1);
    assert!(u.has_pending_operation());
    sim.execute(actor, fortify).unwrap();
    let u = sim.state.units().get(unit).unwrap();
    assert_eq!(u.fortified_turns, 2);
    assert!(!u.has_pending_operation());
}

#[test]
fn civilian_attack_counter_restores_without_granting_an_attack_mode() {
    use crate::combat::{self, Approach, CombatError};
    use c6_rules::{AttackMode::*, Leader};

    let mut sim = Simulator::new_stock_with_leaders(
        crate::world::MatchConfig::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let owner = PlayerId::new(0);
    let id = sim.state.players().get(owner).unwrap().units[0];
    sim.state
        .world_mut(&mut sim.deltas)
        .edit_unit(id, |u| u.attacks_remaining = 0);
    sim.activate_units(owner, &mut Vec::new());
    let u = sim.state.units().get(id).unwrap();
    assert_eq!(u.kind, sim.stock_ids().settler);
    assert_eq!(u.attacks_remaining, 1);
    assert_eq!(combat::attacks_per_turn(sim.rules(), sim.state(), u), 1);
    for mode in [Melee, Ranged, Bombard, Theological] {
        for approach in [Approach::Formation, Approach::Projected] {
            assert!(matches!(
                combat::prepare_attack_from(
                    sim.rules(),
                    sim.state(),
                    sim.runtime(),
                    owner,
                    u,
                    mode,
                    u.plot,
                    approach,
                ),
                Err(CombatError::UnsupportedMode)
            ));
        }
    }
}

#[cfg(test)]
mod windows_replay;

#[test]
fn a_move_issued_without_movement_survives_the_end_of_the_round() {
    use crate::{Command, MovementOrder};
    let mut sim = Simulator::new_stock(crate::world::MatchConfig::default());
    let actor = sim.state.active_player();
    let unit = sim.state.players().get(actor).unwrap().units[0];
    let origin = sim.state.units().get(unit).unwrap().plot;
    let destination = sim
        .state
        .board()
        .geometry()
        .neighbors_raw(origin)
        .into_iter()
        .find(|p| p.index() < sim.state.board().plot_count())
        .unwrap();
    sim.execute(
        actor,
        Command::Movement(MovementOrder::FinishMoves { unit }),
    )
    .unwrap();
    sim.execute(
        actor,
        Command::Movement(MovementOrder::MoveTo { unit, destination }),
    )
    .unwrap();
    assert!(sim.state.units().get(unit).unwrap().is_waiting());
    sim.finish_unit_turn(actor);
    let u = sim.state.units().get(unit).unwrap();
    assert!(!u.is_waiting() && u.has_pending_operation());
    assert_eq!(u.plot, origin);
    assert_eq!(
        u.standing_order,
        StandingOrder::QueuedMoveTo {
            destination,
            allow_attack: false
        }
    );
}

#[test]
fn fortified_builder_holds_its_move_until_the_controller_replaces_it() {
    use crate::{Command, MovementOrder};

    let mut sim = Simulator::new_stock(crate::world::MatchConfig::default());
    let actor = sim.state.active_player();
    let [origin, destination] = [0, 1].map(c6_core::PlotId::new);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    for plot in [origin, destination] {
        w.set_terrain(plot, c6_rules::Terrain::Grassland, false);
        w.set_feature(plot, c6_rules::Feature::None);
    }
    let unit = crate::world::spawn_unit(
        &sim.rules,
        &mut w,
        actor,
        sim.stock_ids.builder,
        origin,
        None,
    );
    w.edit_unit(unit, |u| {
        u.fortified_turns = 2;
        u.movement = c6_core::MovementPoints::ZERO;
    });
    let mut sim = Simulator::from_snapshot(sim.snapshot());
    sim.execute(
        actor,
        Command::Movement(MovementOrder::MoveTo { unit, destination }),
    )
    .unwrap();
    sim.finish_unit_turn(actor);
    let held = StandingOrder::HeldMoveTo {
        destination,
        allow_attack: false,
    };
    assert_eq!(sim.state.units().get(unit).unwrap().standing_order, held);
    #[cfg(feature = "native-replay")]
    {
        sim.external_ai = true;
        sim.activate_units(actor, &mut vec![]);
        sim.resume_orders(actor, &mut vec![]);
        let u = sim.state.units().get(unit).unwrap();
        assert_eq!(u.standing_order, held);
        assert!(!u.movement.is_zero());
        sim.execute(actor, Command::Movement(MovementOrder::Cancel { unit }))
            .unwrap();
        assert_eq!(
            sim.state.units().get(unit).unwrap().standing_order,
            StandingOrder::Skip
        );
    }
}

#[test]
fn barbarian_held_move_waits_for_closing_automation() {
    use crate::{Command, MovementOrder};
    use c6_core::{MovementPoints, PlotId};
    use c6_rules::Terrain;
    let mut sim = Simulator::new_stock(crate::world::MatchConfig::default());
    let actor = sim
        .state
        .players()
        .iter()
        .find(|(_, p)| p.kind == c6_state::PlayerKind::Barbarian)
        .unwrap()
        .0;
    let [start, destination] = [0, 1].map(PlotId::new);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_active_player(actor);
    for plot in [start, destination] {
        w.set_terrain(plot, Terrain::Grassland, false);
        w.set_feature(plot, c6_rules::Feature::None);
    }
    let unit =
        crate::world::spawn_unit(&sim.rules, &mut w, actor, sim.stock_ids.scout, start, None);
    w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
    let mut sim = Simulator::from_snapshot(sim.snapshot());
    sim.execute(
        actor,
        Command::Movement(MovementOrder::MoveTo { unit, destination }),
    )
    .unwrap();
    sim.finish_unit_orders(actor, &mut vec![]);
    sim.finish_unit_turn(actor);
    sim.activate_units(actor, &mut vec![]);
    sim.resume_orders(actor, &mut vec![]);
    let u = sim.state.units().get(unit).unwrap();
    assert!(matches!(u.standing_order, StandingOrder::HeldMoveTo { .. }));
    assert_eq!(u.plot, start);
    assert!(!u.movement.is_zero());
    sim.finish_unit_orders(actor, &mut vec![]);
    let u = sim.state.units().get(unit).unwrap();
    assert_eq!(u.plot, destination);
    assert_eq!(u.standing_order, StandingOrder::None);
}

// Standard 169890. The scout reached its planned stop with movement
// left. The capture is scheduled for tomorrow, beyond closing automation.
#[test]
fn closing_automation_preserves_a_future_capture_but_cannot_initiate_it() {
    use c6_core::PlotId;

    let mut sim = Simulator::new_stock(Default::default());
    let enemy = sim.state.active_player();
    let actor = sim
        .state
        .players()
        .iter()
        .find(|(_, p)| p.kind == c6_state::PlayerKind::Barbarian)
        .unwrap()
        .0;
    let [start, destination] = [0, 1].map(PlotId::new);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_active_player(actor);
    for p in [start, destination] {
        w.set_terrain(p, c6_rules::Terrain::Grassland, false);
        w.set_feature(p, c6_rules::Feature::None);
    }
    let scout =
        crate::world::spawn_unit(&sim.rules, &mut w, actor, sim.stock_ids.scout, start, None);
    let target = crate::world::spawn_unit(
        &sim.rules,
        &mut w,
        enemy,
        sim.stock_ids.builder,
        destination,
        None,
    );
    let order = StandingOrder::MoveTo {
        destination,
        allow_attack: true,
    };
    w.edit_unit(scout, |u| {
        u.standing_order = order;
        u.movement = c6_core::MovementPoints::from_whole(2);
        u.has_moved = true;
    });
    sim.publish_unit_arrivals();
    for hill in [false, true] {
        let mut state = sim.snapshot();
        let mut log = c6_state::DeltaLog::new();
        let mut w = state.world_mut(&mut log);
        w.set_terrain(destination, c6_rules::Terrain::Plains, hill);
        w.set_feature(destination, c6_rules::Feature::Rainforest);
        let mut sim = Simulator::from_snapshot(state);
        sim.finish_unit_orders(actor, &mut vec![]);
        let u = sim.state.units().get(scout).unwrap();
        assert_eq!(u.plot, start);
        assert_eq!(
            u.standing_order,
            if hill { order } else { StandingOrder::None }
        );
        assert_eq!(sim.state.units().get(target).unwrap().owner, enemy);
    }
}

#[test]
fn barbarian_held_shot_can_be_replaced_before_closing_automation() {
    use crate::{CombatOrder, Command, MovementOrder};
    use c6_core::{MovementPoints, PlotId};
    let mut sim = Simulator::new_stock(crate::world::MatchConfig::default());
    let enemy = sim.state.active_player();
    let actor = sim
        .state
        .players()
        .iter()
        .find(|(_, p)| p.kind == c6_state::PlayerKind::Barbarian)
        .unwrap()
        .0;
    let [start, plot] = [0, 1].map(PlotId::new);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_active_player(actor);
    for p in [start, plot] {
        w.set_terrain(p, c6_rules::Terrain::Grassland, false);
        w.set_feature(p, c6_rules::Feature::None);
    }
    let unit = crate::world::spawn_unit(
        &sim.rules,
        &mut w,
        actor,
        sim.stock_ids.slinger,
        start,
        None,
    );
    let target =
        crate::world::spawn_unit(&sim.rules, &mut w, enemy, sim.stock_ids.warrior, plot, None);
    w.edit_unit(unit, |u| u.movement = MovementPoints::ZERO);
    sim.publish_unit_arrivals();
    let mut sim = Simulator::from_snapshot(sim.snapshot());
    let fire = Command::Combat(CombatOrder::RangeAttack {
        attacker: unit,
        plot,
    });
    sim.execute(actor, fire.clone()).unwrap();
    sim.finish_unit_orders(actor, &mut vec![]);
    sim.finish_unit_turn(actor);
    let rng = sim.state.rng().gameplay;
    sim.activate_units(actor, &mut vec![]);
    sim.resume_orders(actor, &mut vec![]);
    assert_eq!(sim.state.rng().gameplay, rng);
    let shooter = sim.state.units().get(unit).unwrap();
    assert_eq!(
        shooter.standing_order,
        StandingOrder::HeldRangeAttack { plot }
    );
    assert!(!shooter.movement.is_zero());
    let mut cancelled = Simulator::from_snapshot(sim.snapshot());
    cancelled
        .execute(actor, Command::Movement(MovementOrder::Cancel { unit }))
        .unwrap();
    cancelled.finish_unit_orders(actor, &mut vec![]);
    assert_eq!(cancelled.state.units().get(target).unwrap().hp, 100);
    let mut reissued = Simulator::from_snapshot(sim.snapshot());
    reissued.execute(actor, fire).unwrap();
    reissued.finish_unit_orders(actor, &mut vec![]);
    sim.finish_unit_orders(actor, &mut vec![]);
    let hp = sim.state.units().get(target).unwrap().hp;
    assert!(hp < 100);
    assert_eq!(reissued.state.units().get(target).unwrap().hp, hp);
    assert_eq!(reissued.state.rng().gameplay, sim.state.rng().gameplay);
}
