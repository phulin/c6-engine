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
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        self.publish_sight();
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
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
        let max_mp = movement::allowance(&self.rules, &self.state, u, u.plot, u.embarked);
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
                    StandingOrder::HeldMoveTo {
                        destination,
                        allow_attack,
                    } => {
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
        let human = self
            .state
            .players()
            .get(actor)
            .unwrap()
            .human_difficulty
            .is_some();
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
                    let can_move = !u.movement.is_zero();
                    crate::economy::trade::settle_route(
                        &self.rules,
                        &mut self.state.world_mut(&mut self.deltas),
                        key,
                        can_move,
                    );
                    self.publish_unit_arrivals();
                    continue;
                }
            }
            if u.hp > 0 && u.has_pending_operation() && !u.movement.is_zero() {
                // Human MoveTo continues in slot order during DoAutomation.
                // A restored balance leaves the player free to cancel first.
                if human && matches!(u.standing_order, StandingOrder::MoveTo { .. }) {
                    self.continue_move_order(actor, id, events);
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
                    StandingOrder::Fortify | StandingOrder::FortifyUntilHealed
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

    fn continue_move_order(&mut self, actor: PlayerId, id: UnitId, events: &mut Vec<GameEvent>) {
        self.advance_unit_move_to(actor, id, true, events);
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
                StandingOrder::HeldFortify
                    | StandingOrder::HeldHeal
                    | StandingOrder::HeldRestRepair
            ) {
                self.state
                    .world_mut(&mut self.deltas)
                    .edit_unit(id, |u| u.standing_order = StandingOrder::None);
                let can_start = match order {
                    StandingOrder::HeldFortify => movement::orders::can_fortify,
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
                StandingOrder::HeldRangeAttack { plot }
                | StandingOrder::HeldAirAttack { plot, .. } => {
                    let command = if matches!(order, StandingOrder::HeldAirAttack { .. }) {
                        crate::CombatOrder::AirAttack { attacker: id, plot }
                    } else {
                        crate::CombatOrder::RangeAttack { attacker: id, plot }
                    };
                    if let Ok(plan) = self.prepare_combat(actor, &command) {
                        let updated =
                            matches!(plan, crate::engine::domains::combat::Plan::Attack(_));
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
                StandingOrder::MoveTo { .. } => {
                    if self
                        .state
                        .players()
                        .get(actor)
                        .unwrap()
                        .human_difficulty
                        .is_none()
                    {
                        self.continue_move_order(actor, id, events);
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
                StandingOrder::HeldFortify | StandingOrder::Fortify => {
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
