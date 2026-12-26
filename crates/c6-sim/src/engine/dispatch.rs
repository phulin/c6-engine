//! Command validation and execution. Only preparation can reject an action.

use super::commands::Plan;
use super::{Command, CommandError, CommandReport, GameEvent, Simulator};
use crate::combat::CombatOutcome;
use crate::combat::strikes;
use crate::{combat, diplomacy, economy, lifecycle, modifiers, movement, progression};
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_state::{ProductionItem, StandingOrder, Unit};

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
            Plan::Transfer(_)
                | Plan::Jump(_)
                | Plan::Move(_)
                | Plan::MoveTo { .. }
                | Plan::Skip(_)
                | Plan::Fortify(_)
                | Plan::Swap(_)
        );
        match plan {
            Plan::DeliverScoutReport(id) => crate::world::barbarians::raids::deliver(
                &mut self.state.world_mut(&mut self.deltas),
                id,
            ),
            Plan::AdvanceExpedition(id, progress) => {
                self.state.world_mut(&mut self.deltas).edit_tribe(id, |t| {
                    if let Some(e) = &mut t.expedition {
                        e.progress = progress;
                    }
                });
            }
            Plan::ReturnRaid(id) => crate::world::barbarians::raids::return_raid(
                &mut self.state.world_mut(&mut self.deltas),
                id,
            ),
            Plan::MusterRaid(id, needed, members) => crate::world::barbarians::raids::recruit(
                &mut self.state.world_mut(&mut self.deltas),
                id,
                needed,
                members,
            ),
            Plan::Merge(merge) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                combat::formations::apply(&mut world, merge);
                events.push(GameEvent::UnitsMerged {
                    primary: merge.primary,
                    reinforcement: merge.reinforcement,
                    formation: merge.formation,
                });
            }
            Plan::ActivateGreatPerson(plan) => plan.apply(
                &self.rules,
                self.stock_ids,
                &mut self.state.world_mut(&mut self.deltas),
                &self.runtime,
                actor,
                &mut events,
            ),
            Plan::GreatPerson(order) => progression::great_people::apply(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                order,
            ),
            Plan::ChooseDedication(d) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_age(actor, |p| {
                    p.dedications.insert(d as usize);
                    p.dedication_choices -= 1;
                });
                crate::traits::dedicated(&self.rules, &mut world, actor, d);
            }
            Plan::Escort(id, other) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(other) = other {
                    world.link_escort(id, other);
                } else {
                    world.break_escort(id);
                }
            }
            Plan::Swap(steps) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                for step in steps {
                    movement::move_and_spend(&self.rules, &mut world, step);
                    let cleared_camp = crate::world::barbarians::enter_camp(
                        &self.rules,
                        &mut world,
                        step.to,
                        step.unit,
                    );
                    world.edit_unit(step.unit, |u| u.standing_order = StandingOrder::None);
                    events.push(GameEvent::UnitMoved {
                        unit: step.unit,
                        from: step.from,
                        to: step.to,
                    });
                    if movement::villages::enter(&self.rules, &mut world, step.to, step.unit) {
                        events.push(GameEvent::VillageClaimed {
                            player: actor,
                            plot: step.to,
                        });
                    }
                    if cleared_camp {
                        events.push(GameEvent::CampCleared {
                            player: actor,
                            plot: step.to,
                        });
                    }
                }
            }
            Plan::RepairRoute(unit, plot) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.set_route_pillaged(plot, false);
                world.edit_unit(unit, |u| {
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
            }
            Plan::BuilderAction(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let city = plan.city;
                let pop = world.state().cities().get(city).map_or(0, |c| c.population);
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
                let new_pop = world.state().cities().get(city).map_or(0, |c| c.population);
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
                lifecycle::ownership::resolve(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    city,
                    disposition,
                );
                events.push(GameEvent::CaptureResolved {
                    city,
                    disposition,
                    owner: self.state.cities().get(city).map(|c| c.owner),
                });
            }
            Plan::Transfer(plan) => {
                plan.apply(&mut self.state.world_mut(&mut self.deltas));
                events.push(GameEvent::UnitMoved {
                    unit: plan.unit,
                    from: plan.from,
                    to: plan.to,
                });
            }
            Plan::Move(step) | Plan::Jump(step) => {
                let outcome = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if matches!(plan, Plan::Jump(_)) {
                        world.break_escort(step.unit);
                        world.edit_unit(step.unit, |u| u.standing_order = StandingOrder::None);
                    }
                    movement::apply_step(&self.rules, &mut world, &self.runtime, step)
                };
                events.push(GameEvent::UnitMoved {
                    unit: step.unit,
                    from: step.from,
                    to: step.to,
                });
                if outcome.cleared_camp {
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
            Plan::MoveTo {
                unit,
                destination,
                steps,
            } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    world.edit_unit(unit, |u| {
                        u.standing_order = StandingOrder::MoveTo {
                            destination,
                            allow_attack: false,
                        };
                    });
                    world.set_waypoints(unit, steps);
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
                if outcome.claimed_village {
                    events.push(GameEvent::VillageClaimed {
                        player: actor,
                        plot: atk_plan.target_plot,
                    });
                }
                if let combat::CombatTarget::City(city) = atk_plan.target
                    && self.state.cities().get(city).is_none()
                {
                    events.push(GameEvent::CaptureResolved {
                        city,
                        disposition: crate::CaptureDisposition::Raze,
                        owner: None,
                    });
                }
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
            Plan::NameBand(unit, name) => {
                let mut w = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = w.player_mut(actor) {
                    p.tourism.bands.push(c6_state::works::Band {
                        unit,
                        name,
                        level: 1,
                        sales: 0,
                        played: Vec::new(),
                    });
                }
            }
            Plan::PerformConcert(plan) => {
                let mut w = self.state.world_mut(&mut self.deltas);
                events.push(progression::concerts::apply(&self.rules, &mut w, plan));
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
                    u.promotion_choices = None;
                    u.promotions.insert(promotion.index());
                    u.level = u.level.saturating_add(1);
                    u.hp = (u.hp + 50).min(Unit::MAX_HP);
                    u.movement = MovementPoints::ZERO;
                    u.acted_this_turn = true;
                });
                if matches!(
                    self.rules.promotion(promotion).unit_class,
                    c6_rules::UnitClass::RockBand | c6_rules::UnitClass::Apostle
                ) {
                    progression::choices::selected(&mut world, actor, promotion);
                }
                let extra = charges(world.state()) - old;
                if extra > 0 {
                    world.edit_unit(unit, |u| u.charges = u.charges.saturating_add(extra as u8));
                }
            }
            Plan::Upgrade(up) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let replacement =
                    economy::actions::apply_upgrade(&self.rules, &mut world, actor, up);
                events.push(GameEvent::UnitUpgraded {
                    previous: up.unit,
                    replacement,
                });
            }
            Plan::Occupation(id, action) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                action.apply(
                    &self.rules,
                    &mut world,
                    &self.runtime,
                    actor,
                    id,
                    &mut events,
                );
            }
            Plan::ExtractArtifact(unit, site) => {
                let artifact = crate::progression::archaeology::extract(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    actor,
                    unit,
                    site,
                );
                events.push(GameEvent::ArtifactExtracted { unit, artifact });
            }
            Plan::ChooseArtifactPlayer(player) => {
                if let Some(work) = crate::progression::archaeology::choose(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    actor,
                    player,
                ) {
                    events.push(GameEvent::ArtifactPlaced { work });
                }
            }
            Plan::CoastalRaid(plan) => plan.apply(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                &mut events,
            ),
            Plan::Pillage(pp) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                events.extend(economy::actions::apply_pillage(
                    &self.rules,
                    &mut world,
                    actor,
                    pp,
                ));
            }
            Plan::EstablishTradeRoute(route) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let actor = route.owner;
                economy::trade::apply_establish_route(&self.rules, &mut world, route);
                progression::boosts::on_route_started(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                );
            }
            Plan::LaunchInquisition(apostle, cost) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.launched_inquisition = true;
                }
                if cost == 0 {
                    world.remove_unit(apostle);
                } else {
                    world.edit_unit(apostle, |u| {
                        u.charges -= cost;
                        u.movement = MovementPoints::ZERO;
                        u.acted_this_turn = true;
                    });
                }
            }
            Plan::Evangelize(apostle, belief, rel) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::evangelize(&self.rules, &mut world, rel, apostle, belief);
            }
            Plan::FoundPantheon(belief) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::found_pantheon(&self.rules, &mut world, actor, belief);
                if let Some(kind) = self.rules.belief(belief).free_unit {
                    let city = world.state().players().get(actor).unwrap().capital;
                    economy::grant_unit(&self.rules, &mut world, Some(&self.runtime), city, kind);
                }
            }
            Plan::FoundReligion {
                prophet,
                holy_city,
                founder_belief,
                follower_belief,
            } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::religion::found(
                    &self.rules,
                    &mut world,
                    actor,
                    prophet,
                    holy_city,
                    founder_belief,
                    follower_belief,
                );
            }
            Plan::PurchaseBuildingFaith {
                city,
                building,
                cost,
            } => {
                let item = ProductionItem::Building(building);
                let mut world = self.state.world_mut(&mut self.deltas);
                world.player_mut(actor).unwrap().faith -= cost;
                economy::complete_item(&self.rules, &mut world, &self.runtime, city, item);
                events.push(GameEvent::ProductionCompleted { city, item });
            }
            Plan::PurchaseFaith { city, unit, cost } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if let Some(mut p) = world.player_mut(actor) {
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
            Plan::PromoteGovernor { promotion } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.governor_titles -= 1;
                    p.governors.earned[promotion.governor() as usize] |= promotion.bit() | 1;
                }
                progression::ages::record_with_rules(
                    &self.rules,
                    &mut world,
                    actor,
                    progression::ages::Moment::GovernorPromoted(promotion.governor()),
                );
            }
            Plan::AssignGovernor { governor, city } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let appointed = !world
                    .state()
                    .players()
                    .get(actor)
                    .unwrap()
                    .has_governor(governor);
                diplomacy::loyalty::apply_assign_governor(&mut world, actor, governor, city);
                if appointed {
                    progression::ages::record_with_rules(
                        &self.rules,
                        &mut world,
                        actor,
                        progression::ages::Moment::GovernorAppointed,
                    );
                }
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
                if to.is_none()
                    && let Some(order) = world
                        .state()
                        .cities()
                        .get(city)
                        .and_then(|c| c.queue.get(from))
                        .copied()
                {
                    economy::queue::suspend(&mut world, city, order);
                }
                world.edit_city(city, |c| {
                    let order = c.queue.remove(from);
                    if let Some(index) = to {
                        c.queue.insert(index, order);
                    }
                });
                if (from == 0 || to == Some(0)) && to != Some(from) {
                    economy::queue::activate_front(&self.rules, &mut world, city);
                }
            }
            Plan::PurchasePlot { city, plot, cost } => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.gold -= cost;
                }
                crate::climate::coast::claim(&self.rules, &mut world, city, plot);
                crate::world::activate_annexed_plot(&self.rules, &mut world, plot);
            }
            Plan::PurchaseGold { city, item, cost } => {
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    if let Some(mut p) = world.player_mut(actor) {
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
                if let Some(mut p) = world.player_mut(actor) {
                    p.current_tech = Some(tech);
                }
            }
            Plan::ChooseCivic(civic) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.current_civic = Some(civic);
                }
            }
            Plan::SetGovernment(gov) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.government = gov;
                    p.policy_unlocked_this_turn = true;
                    p.active_policies.clear();
                }
                movement::borders::policies(&self.rules, &mut world, actor);
                progression::ages::record_with_rules(
                    &self.rules,
                    &mut world,
                    actor,
                    progression::ages::Moment::GovernmentTier(self.rules.government(gov).tier),
                );
            }
            Plan::SetPolicies(policies) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(mut p) = world.player_mut(actor) {
                    p.active_policies = policies;
                    p.policy_unlocked_this_turn = false;
                }
                movement::borders::policies(&self.rules, &mut world, actor);
            }
            Plan::Launch(strike) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                let intercepted = combat::weapons::apply(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    &self.runtime,
                    actor,
                    strike,
                    &mut events,
                );
                events.push(GameEvent::DeviceLaunched {
                    player: actor,
                    strike,
                    intercepted,
                });
            }
            Plan::Air(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                combat::air::apply(&mut world, plan);
            }
            Plan::Espionage(order) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                crate::espionage::apply(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                    order,
                    &mut events,
                );
            }
            Plan::CreatePark(unit, site) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::parks::apply(&self.rules, &mut world, actor, unit, site);
            }
            Plan::GreatWork(order) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::works::apply(&self.rules, &mut world, order);
            }
            Plan::Vote(vote) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::congress::cast(&mut world, actor, vote);
                self.continue_session(&mut events);
                return Ok(CommandReport { events });
            }
            Plan::Deal(plan) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::deals::apply(&self.rules, self.stock_ids, &mut world, plan, &mut events);
            }
            Plan::Denounce(target) => diplomacy::statements::denounce(
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                target,
                &mut events,
            ),
            Plan::RequestPromise(target, kind) => diplomacy::statements::request(
                kind,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                target,
                &mut events,
            ),
            Plan::AnswerPromise(requester, kind, accept) => diplomacy::statements::answer(
                kind,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                requester,
                accept,
                &mut events,
            ),
            Plan::DeclareWar(target, cause) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::war::declare_with_cause(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                    target,
                    cause,
                    &mut events,
                );
            }
            Plan::MakePeace(target) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::war::peace(&self.rules, &mut world, actor, target, &mut events);
            }
            Plan::Levy(cs, cost) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::levy::apply(&self.rules, &mut world, actor, cs, cost);
            }
            Plan::SendEnvoy(cs) => {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::send_envoy(&self.rules, &mut world, actor, cs);
                progression::religion::benefits::on_envoy(&self.rules, &mut world, actor, cs);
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
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            self.deltas.clear();
        } else {
            self.settle_after_action(&mut events);
        }
        Ok(CommandReport { events })
    }
}
