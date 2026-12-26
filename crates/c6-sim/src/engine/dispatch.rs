//! Command validation and execution. Only preparation can reject an action.

use super::commands::Plan;
use super::{Command, CommandError, CommandReport, GameEvent, Obligation, Simulator};
use crate::combat::CombatOutcome;
use crate::combat::strikes::{self, Site};
use crate::{combat, diplomacy, economy, lifecycle, modifiers, movement, progression};
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_state::{Phase, ProductionItem, ProductionOrder, StandingOrder, Unit};

impl Simulator {
    /// Validate `command` against `&GameState` without mutating anything.
    pub fn validate(&self, actor: PlayerId, command: &Command) -> Result<(), CommandError> {
        self.prepare(actor, command).map(|_| ())
    }

    /// Atomically validate, apply, settle events, reconcile invariants, sync `SimRuntime`,
    /// and check victory. Guaranteed zero state mutation on `Err`.
    pub fn execute(
        &mut self,
        actor: PlayerId,
        command: Command,
    ) -> Result<CommandReport, CommandError> {
        let plan = self.prepare(actor, &command)?;
        self.deltas.clear();
        let mut events = Vec::new();

        let unit_order = matches!(
            plan,
            Plan::Move(_) | Plan::MoveTo { .. } | Plan::Skip(_) | Plan::Fortify(_) | Plan::Swap(_)
        );
        match plan {
            Plan::Merge(merge) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                combat::formations::apply(&mut world, merge);
                events.push(GameEvent::UnitsMerged {
                    primary: merge.primary,
                    reinforcement: merge.reinforcement,
                    formation: merge.formation,
                });
            }
            Plan::ChooseDedication(d) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_age(actor, |p| {
                    p.dedications.insert(d as usize);
                    p.dedication_choices -= 1;
                });
            }
            Plan::Swap(steps) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                for step in steps {
                    movement::move_and_spend(&mut world, step);
                    world.edit_unit(step.unit, |u| u.standing_order = StandingOrder::None);
                    events.push(GameEvent::UnitMoved {
                        unit: step.unit,
                        from: step.from,
                        to: step.to,
                    });
                }
            }
            Plan::BuilderAction(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let city = plan.city;
                let pop = world.state().cities().get(city).unwrap().population;
                if let Some(item) = economy::actions::apply_builder_action(
                    &self.rules,
                    &mut world,
                    &self.runtime,
                    actor,
                    plan,
                ) {
                    progression::boosts::on_production_completed(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                        item,
                    );
                    events.push(GameEvent::ProductionCompleted { city, item });
                }
                let new_pop = world.state().cities().get(city).unwrap().population;
                if new_pop > pop {
                    progression::boosts::on_city_grew(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                        new_pop,
                    );
                }
            }
            Plan::ResolveCapture(city, disposition) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                lifecycle::ownership::resolve(&self.rules, &mut world, city, disposition);
                events.push(GameEvent::CaptureResolved {
                    city,
                    disposition,
                    owner: self.state.cities().get(city).map(|c| c.owner),
                });
            }
            Plan::Move(step) => {
                let outcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    movement::apply_step(&self.rules, &mut world, &self.runtime, step)
                };
                events.push(GameEvent::UnitMoved {
                    unit: step.unit,
                    from: step.from,
                    to: step.to,
                });
                if outcome.cleared_camp {
                    {
                        let mut world = self.state.world_mut(&mut self.deltas);
                        progression::boosts::on_camp_cleared(
                            &self.rules,
                            self.stock_ids,
                            &mut world,
                            actor,
                        );
                    }
                    events.push(GameEvent::CampCleared {
                        player: actor,
                        plot: step.to,
                    });
                }
                if outcome.claimed_village {
                    events.push(GameEvent::VillageClaimed {
                        player: actor,
                        plot: step.to,
                    });
                }
            }
            Plan::MoveTo { unit, destination } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    world.edit_unit(unit, |u| {
                        u.standing_order = StandingOrder::MoveTo {
                            destination,
                            allow_attack: false,
                        };
                    });
                }
                self.advance_unit_move_to(actor, unit, &mut events);
            }
            Plan::Attack(atk_plan) => {
                let target_was_barb = match atk_plan.target {
                    combat::CombatTarget::Unit(def_id) => self
                        .state
                        .units()
                        .get(def_id)
                        .is_some_and(|u| modifiers::is_barbarian_player(&self.state, u.owner)),
                    _ => false,
                };
                let outcome: CombatOutcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    combat::apply_unit_attack(&self.rules, &mut world, &self.runtime, atk_plan)
                };
                if outcome.defender_killed && target_was_barb {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    progression::boosts::on_barbarian_killed(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                    );
                }
                events.push(GameEvent::CombatResolved {
                    attacker: atk_plan.attacker,
                    target_plot: atk_plan.target_plot,
                    defender_damage: outcome.defender_damage,
                    attacker_damage: outcome.attacker_damage,
                    defender_killed: outcome.defender_killed,
                    attacker_killed: outcome.attacker_killed,
                    city_captured: outcome.city_captured,
                });
            }
            Plan::Strike(plan) => {
                let target_plot = self.state.units().get(plan.target).unwrap().plot;
                let mut world = self.state.world_mut(&mut self.deltas);
                let outcome = strikes::apply(&self.rules, &mut world, &self.runtime, plan);
                events.push(GameEvent::CombatResolved {
                    attacker: UnitId::NONE,
                    target_plot,
                    defender_damage: outcome.defender_damage,
                    attacker_damage: 0,
                    defender_killed: outcome.defender_killed,
                    attacker_killed: false,
                    city_captured: None,
                });
            }
            Plan::FoundCity {
                settler,
                plot,
                name,
            } => {
                let city_id = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    let cid = lifecycle::apply_found_city(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                        settler,
                        plot,
                        name,
                    );
                    progression::boosts::on_city_founded(
                        &self.rules,
                        self.stock_ids,
                        &mut world,
                        actor,
                        plot,
                    );
                    cid
                };
                events.push(GameEvent::CityFounded {
                    city: city_id,
                    owner: actor,
                    plot,
                });
            }
            Plan::ImproveTile {
                builder,
                plot,
                improvement,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::apply_build_improvement(&mut world, builder, plot, improvement);
                progression::boosts::on_improvement_built(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                    improvement,
                );
            }
            Plan::Fortify(unit) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.standing_order = StandingOrder::Fortify;
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
            }
            Plan::Skip(unit) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.standing_order = StandingOrder::Skip;
                    u.acted_this_turn = true;
                });
            }
            Plan::Promote { unit, promotion } => {
                let charges = |state: &c6_state::GameState| {
                    modifiers::unit_bonus(
                        &self.rules,
                        state,
                        state.units().get(unit).unwrap(),
                        c6_rules::Channel::SpreadCharges,
                    )
                };
                let old = charges(&self.state);
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| {
                    u.promotions.insert(promotion.index());
                    u.level = u.level.saturating_add(1);
                    u.hp = (u.hp + 50).min(Unit::MAX_HP);
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
                let extra = charges(world.state()) - old;
                if extra > 0 {
                    world.edit_unit(unit, |u| u.charges = u.charges.saturating_add(extra as u8));
                }
            }
            Plan::Upgrade(up) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::actions::apply_upgrade(&self.rules, &mut world, actor, up);
            }
            Plan::Pillage(pp) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::actions::apply_pillage(&self.rules, &mut world, actor, pp);
            }
            Plan::EstablishTradeRoute {
                trader,
                origin,
                destination,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::trade::apply_establish_route(
                    &self.rules,
                    &mut world,
                    &mut self.runtime,
                    actor,
                    trader,
                    origin,
                    destination,
                );
            }
            Plan::Evangelize(apostle, belief, rel) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::evangelize(&self.rules, &mut world, rel, apostle, belief);
            }
            Plan::FoundPantheon(belief) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::apply_found_pantheon(&mut world, actor, belief);
                if let Some(kind) = self.rules.belief(belief).free_unit {
                    let city = world.state().players().get(actor).unwrap().capital;
                    economy::grant_unit(&self.rules, &mut world, &self.runtime, city, kind);
                }
            }
            Plan::FoundReligion {
                prophet,
                holy_city,
                founder_belief,
                follower_belief,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::apply_found_religion(
                    &mut world,
                    actor,
                    prophet,
                    holy_city,
                    founder_belief,
                    follower_belief,
                );
            }
            Plan::PurchaseFaith { city, unit, cost } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if let Some(p) = world.player_mut(actor) {
                        p.faith -= cost;
                    }
                    economy::complete_item(
                        &self.rules,
                        &mut world,
                        &self.runtime,
                        city,
                        ProductionItem::Unit(unit),
                    );
                }
                events.push(GameEvent::ProductionCompleted {
                    city,
                    item: ProductionItem::Unit(unit),
                });
            }
            Plan::SpreadReligion {
                unit,
                city,
                religion,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::apply_spread(&self.rules, &mut world, unit, city, religion);
            }
            Plan::AssignGovernor { governor, city } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::loyalty::apply_assign_governor(&mut world, actor, governor, city);
            }
            Plan::SetProduction {
                city,
                order,
                append,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::queue::place_order(&self.rules, &mut world, city, order, append);
            }
            Plan::EditQueue { city, from, to } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_city(city, |c| {
                    let order = c.queue.remove(from);
                    if let Some(index) = to {
                        c.queue.insert(index, order);
                    }
                });
            }
            Plan::PurchaseGold { city, item, cost } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if let Some(p) = world.player_mut(actor) {
                        p.gold -= cost;
                    }
                    economy::complete_item(&self.rules, &mut world, &self.runtime, city, item);
                }
                events.push(GameEvent::ProductionCompleted { city, item });
            }
            Plan::SetCitizenFocus { city, focus } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_city(city, |c| c.citizen_focus = focus);
                economy::reassign_citizens(&self.rules, &mut world, city);
            }
            Plan::ChooseTech(tech) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(p) = world.player_mut(actor) {
                    p.current_tech = Some(tech);
                }
            }
            Plan::ChooseCivic(civic) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(p) = world.player_mut(actor) {
                    p.current_civic = Some(civic);
                }
            }
            Plan::SetGovernment(gov) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(p) = world.player_mut(actor) {
                    p.government = gov;
                    p.policy_unlocked_this_turn = true;
                    p.active_policies.clear();
                }
                world.mark_policies_changed(actor);
            }
            Plan::SetPolicies(policies) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(p) = world.player_mut(actor) {
                    p.active_policies = policies;
                    p.policy_unlocked_this_turn = false;
                }
                world.mark_policies_changed(actor);
            }
            Plan::Vote(vote) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::congress::cast(&mut world, actor, vote);
            }
            Plan::Deal(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                events.push(diplomacy::deals::apply(&mut world, plan));
            }
            Plan::DeclareWar(target) => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    diplomacy::apply_declare_war(&mut world, actor, target);
                }
                events.push(GameEvent::WarDeclared {
                    aggressor: actor,
                    target,
                });
            }
            Plan::MakePeace(target) => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    diplomacy::apply_make_peace(&mut world, actor, target);
                }
                events.push(GameEvent::PeaceMade {
                    a: actor,
                    b: target,
                });
            }
            Plan::SendEnvoy(cs) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::apply_send_envoy(&mut world, actor, cs);
            }
            Plan::EndTurn => {
                self.finish_activation(actor, &mut events);
                return Ok(CommandReport { events });
            }
        }

        // A pure displacement or change of orders cannot alter victory or
        // elimination. Captures, village rewards and cold loads still reconcile.
        if unit_order
            && self.reconciled
            && !self.verify_runtime
            && self.deltas.entries().iter().all(|d| {
                matches!(
                    d,
                    c6_state::Delta::UnitChanged { .. } | c6_state::Delta::UnitMoved { .. }
                )
            })
        {
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            self.publish_sight();
            self.deltas.clear();
        } else {
            self.settle_after_action(&mut events);
        }
        Ok(CommandReport { events })
    }

    fn prepare(&self, actor: PlayerId, command: &Command) -> Result<Plan, CommandError> {
        if self.state.phase() == Phase::Finished || self.state.victory().is_some() {
            return Err(CommandError::GameFinished);
        }
        if self.state.active_player() != actor {
            return Err(CommandError::NotActivePlayer);
        }
        let player = self
            .state
            .players()
            .get(actor)
            .ok_or(CommandError::PlayerEliminated)?;
        if !player.alive {
            return Err(CommandError::PlayerEliminated);
        }

        if let Some(capture) = self.state.pending_capture()
            && !matches!(command, Command::ResolveCapture { .. })
        {
            return Err(CommandError::PendingObligation(Obligation::ResolveCapture(
                capture.city,
            )));
        }
        match command {
            Command::MergeUnits {
                primary,
                reinforcement,
            } => combat::formations::prepare(
                &self.rules,
                &self.state,
                actor,
                *primary,
                *reinforcement,
            )
            .map(Plan::Merge)
            .map_err(|e| CommandError::Rule(e.into())),
            Command::ChooseDedication { dedication } => {
                if !progression::ages::available(player).any(|d| d == *dedication) {
                    return Err(CommandError::Rule("dedication unavailable".into()));
                }
                Ok(Plan::ChooseDedication(*dedication))
            }
            Command::SwapUnits { first, second } => Ok(Plan::Swap(movement::prepare_swap(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *first,
                *second,
            )?)),
            Command::BuilderAction { builder, action } => economy::actions::prepare_builder_action(
                &self.rules,
                &self.state,
                actor,
                *builder,
                *action,
            )
            .map(Plan::BuilderAction)
            .map_err(|m| CommandError::Rule(m.into())),
            Command::ResolveCapture { city, disposition } => {
                lifecycle::ownership::validate_disposition(&self.state, actor, *city, *disposition)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::ResolveCapture(*city, *disposition))
            }
            Command::MoveUnit { unit, to } => Ok(Plan::Move(movement::prepare_step(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *unit,
                *to,
            )?)),
            Command::MoveTo { unit, destination } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor {
                    return Err(CommandError::Rule("unit not owned".into()));
                }
                if destination.index() >= self.state.board().plot_count() {
                    return Err(CommandError::Rule("invalid plot".into()));
                }
                Ok(Plan::MoveTo {
                    unit: *unit,
                    destination: *destination,
                })
            }
            Command::Attack {
                attacker,
                mode,
                plot,
            } => Ok(Plan::Attack(combat::prepare_unit_attack(
                &self.rules,
                &self.state,
                &self.runtime,
                actor,
                *attacker,
                *mode,
                *plot,
            )?)),
            Command::CityStrike { city, target } => Ok(Plan::Strike(strikes::prepare(
                &self.rules,
                &self.state,
                actor,
                Site::City(*city),
                *target,
            )?)),
            Command::DistrictStrike { district, target } => Ok(Plan::Strike(strikes::prepare(
                &self.rules,
                &self.state,
                actor,
                Site::District(*district),
                *target,
            )?)),
            Command::FoundCity { settler, name } => {
                let plot = lifecycle::can_found_city(&self.rules, &self.state, actor, *settler)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundCity {
                    settler: *settler,
                    plot,
                    name: name.clone(),
                })
            }
            Command::ImproveTile {
                builder,
                improvement,
            } => {
                let plot = economy::can_build_improvement(
                    &self.rules,
                    &self.state,
                    actor,
                    *builder,
                    *improvement,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::ImproveTile {
                    builder: *builder,
                    plot,
                    improvement: *improvement,
                })
            }
            Command::FortifyUnit { unit } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor || u.movement.is_zero() || !self.rules.unit(u.kind).is_combat()
                {
                    return Err(CommandError::Rule("unit cannot fortify".into()));
                }
                Ok(Plan::Fortify(*unit))
            }
            Command::SkipUnit { unit } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor {
                    return Err(CommandError::Rule("unit not owned".into()));
                }
                Ok(Plan::Skip(*unit))
            }
            Command::PromoteUnit { unit, promotion } => {
                let u = self
                    .state
                    .units()
                    .get(*unit)
                    .ok_or_else(|| CommandError::Rule("unknown unit".into()))?;
                if u.owner != actor || !progression::can_promote(&self.rules, u, *promotion) {
                    return Err(CommandError::Rule("promotion unavailable".into()));
                }
                Ok(Plan::Promote {
                    unit: *unit,
                    promotion: *promotion,
                })
            }
            Command::UpgradeUnit { unit } => {
                let up = economy::actions::prepare_upgrade(&self.rules, &self.state, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Upgrade(up))
            }
            Command::Pillage { unit } => {
                let pp = economy::actions::prepare_pillage(&self.rules, &self.state, actor, *unit)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Pillage(pp))
            }
            Command::EstablishTradeRoute {
                trader,
                destination,
            } => {
                let origin = economy::trade::can_establish_route(
                    &self.rules,
                    &self.state,
                    actor,
                    *trader,
                    *destination,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::EstablishTradeRoute {
                    trader: *trader,
                    origin,
                    destination: *destination,
                })
            }
            Command::EvangelizeBelief { apostle, belief } => progression::religion::can_evangelize(
                &self.rules,
                &self.state,
                actor,
                *apostle,
                *belief,
            )
            .map(|r| Plan::Evangelize(*apostle, *belief, r))
            .map_err(|m| CommandError::Rule(m.into())),
            Command::FoundPantheon { belief } => {
                progression::religion::can_found_pantheon(&self.rules, &self.state, actor, *belief)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundPantheon(*belief))
            }
            Command::FoundReligion {
                prophet,
                founder_belief,
                follower_belief,
            } => {
                let holy_city = progression::religion::can_found_religion(
                    &self.rules,
                    &self.state,
                    actor,
                    *prophet,
                    *founder_belief,
                    *follower_belief,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::FoundReligion {
                    prophet: *prophet,
                    holy_city,
                    founder_belief: *founder_belief,
                    follower_belief: *follower_belief,
                })
            }
            Command::PurchaseFaith { city, unit } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                let cost =
                    economy::faith_purchase_cost_hundredths(&self.rules, &self.state, *city, *unit)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                if player.faith < cost {
                    return Err(CommandError::Rule("insufficient faith".into()));
                }
                Ok(Plan::PurchaseFaith {
                    city: *city,
                    unit: *unit,
                    cost,
                })
            }
            Command::SpreadReligion { unit } => {
                let (city, religion) = progression::religion::can_spread_religion(
                    &self.rules,
                    &self.state,
                    actor,
                    *unit,
                )
                .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SpreadReligion {
                    unit: *unit,
                    city,
                    religion,
                })
            }
            Command::AssignGovernor { governor, city } => {
                diplomacy::loyalty::can_assign_governor(&self.state, actor, *governor, *city)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::AssignGovernor {
                    governor: *governor,
                    city: *city,
                })
            }
            Command::MoveProduction { city, from, .. }
            | Command::CancelProduction { city, index: from } => {
                let to = if let Command::MoveProduction { to, .. } = command {
                    Some(*to)
                } else {
                    None
                };
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor
                    || *from >= c.queue.len()
                    || to.is_some_and(|i| i >= c.queue.len())
                {
                    return Err(CommandError::Rule("invalid production queue edit".into()));
                }
                if let Some(0) = to {
                    economy::can_produce(&self.rules, &self.state, *city, c.queue[*from].item)
                        .map_err(|m| CommandError::Rule(m.into()))?;
                }
                Ok(Plan::EditQueue {
                    city: *city,
                    from: *from,
                    to,
                })
            }
            Command::QueueProduction { city, item } | Command::SetProduction { city, item } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                economy::can_produce(&self.rules, &self.state, *city, *item)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                let cost =
                    economy::production_cost_hundredths(&self.rules, &self.state, actor, *item);
                let append = matches!(command, Command::QueueProduction { .. });
                if !matches!(item, ProductionItem::Unit(_) | ProductionItem::Project(_))
                    && c.queue
                        .iter()
                        .skip(usize::from(!append))
                        .any(|o| o.item == *item)
                {
                    return Err(CommandError::Rule("already queued".into()));
                }
                Ok(Plan::SetProduction {
                    city: *city,
                    append,
                    order: ProductionOrder {
                        item: *item,
                        progress: 0,
                        cost,
                    },
                })
            }
            Command::PurchaseGold { city, item } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                economy::can_produce(&self.rules, &self.state, *city, *item)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                let cost =
                    economy::gold_purchase_cost_hundredths(&self.rules, &self.state, *city, *item)
                        .ok_or_else(|| {
                            CommandError::Rule("item cannot be purchased with gold".into())
                        })?;
                if player.gold < cost {
                    return Err(CommandError::Rule("insufficient gold".into()));
                }
                Ok(Plan::PurchaseGold {
                    city: *city,
                    item: *item,
                    cost,
                })
            }
            Command::SetCitizenFocus { city, focus } => {
                let c = self
                    .state
                    .cities()
                    .get(*city)
                    .ok_or_else(|| CommandError::Rule("unknown city".into()))?;
                if c.owner != actor {
                    return Err(CommandError::Rule("city not owned".into()));
                }
                Ok(Plan::SetCitizenFocus {
                    city: *city,
                    focus: *focus,
                })
            }
            Command::ChooseTech { tech } => {
                if !progression::can_research_tech(&self.rules, &self.state, actor, *tech) {
                    return Err(CommandError::Rule("tech unavailable".into()));
                }
                Ok(Plan::ChooseTech(*tech))
            }
            Command::ChooseCivic { civic } => {
                if !progression::can_research_civic(&self.rules, &self.state, actor, *civic) {
                    return Err(CommandError::Rule("civic unavailable".into()));
                }
                Ok(Plan::ChooseCivic(*civic))
            }
            Command::SetGovernment { government } => {
                progression::can_adopt_government(&self.rules, &self.state, actor, *government)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SetGovernment(*government))
            }
            Command::SetPolicies { policies } => {
                progression::validate_policies(&self.rules, &self.state, actor, policies)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SetPolicies(policies.clone()))
            }
            Command::Vote(vote) => {
                diplomacy::congress::validate(&self.state, actor, *vote)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::Vote(*vote))
            }
            Command::Deal(order) => {
                diplomacy::deals::prepare(&self.rules, self.stock_ids, &self.state, actor, *order)
                    .map(Plan::Deal)
                    .map_err(|m| CommandError::Rule(m.into()))
            }
            Command::DeclareWar { target } => {
                diplomacy::can_declare_war(&self.state, actor, *target)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::DeclareWar(*target))
            }
            Command::MakePeace { target } => {
                diplomacy::can_make_peace(&self.state, actor, *target)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::MakePeace(*target))
            }
            Command::SendEnvoy { city_state } => {
                diplomacy::can_send_envoy(&self.state, actor, *city_state)
                    .map_err(|m| CommandError::Rule(m.into()))?;
                Ok(Plan::SendEnvoy(*city_state))
            }
            Command::EndTurn => {
                if let Some(ob) = self.iter_obligations(actor).next() {
                    return Err(CommandError::PendingObligation(ob));
                }
                Ok(Plan::EndTurn)
            }
        }
    }
}
