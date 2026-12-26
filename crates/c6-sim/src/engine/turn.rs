//! Activation, queued movement, reconciliation and round boundaries.

use super::{GameEvent, Simulator};
use crate::modifiers::EvalContext;
use crate::{diplomacy, economy, lifecycle, modifiers, movement, progression, visibility};
use c6_core::EntityId;
use c6_core::{CityId, MovementPoints, PlayerId, UnitId};
use c6_rules::{Channel, Domain, TargetKind};
use c6_state::{DirtyMask, Phase, PlayerKind, StandingOrder, Unit};

impl Simulator {
    /// Initial visibility publication and first player's activation.
    pub(super) fn initialize_match(&mut self) {
        self.deltas.clear();
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            visibility::refresh_all(&self.rules, &mut world, &mut self.runtime);
        }
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        self.deltas.clear();

        let first = self.state.active_player();
        let mut events = Vec::new();
        self.begin_activation(first, &mut events);
    }

    /// Execute one unit's queued `MoveTo` along A* path for as far as its remaining MP allows.
    pub(super) fn advance_unit_move_to(
        &mut self,
        actor: PlayerId,
        unit: UnitId,
        events: &mut Vec<GameEvent>,
    ) {
        for _ in 0..16 {
            let Some(u) = self.state.units().get(unit) else {
                break;
            };
            let StandingOrder::MoveTo { destination, .. } = u.standing_order else {
                break;
            };
            if u.plot == destination {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
                break;
            }
            if u.movement.is_zero() {
                break;
            }
            let path = movement::find_path(
                &self.rules,
                &self.state,
                &mut self.runtime,
                unit,
                destination,
                false,
                512,
            );
            let Some(next) = path.and_then(|p| p.first().copied()) else {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
                break;
            };
            let Ok(step) =
                movement::prepare_step(&self.rules, &self.state, &self.runtime, actor, unit, next)
            else {
                break;
            };
            let outcome = {
                let mut world = self.state.world_mut(&mut self.deltas);
                movement::apply_step(&self.rules, &mut world, &self.runtime, step)
            };
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            events.push(GameEvent::UnitMoved {
                unit,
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
            if step.to == destination {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(unit, |u| u.standing_order = StandingOrder::None);
                break;
            }
        }
    }

    /// Delta-driven post-action settlement: sync spatial index, reconcile defeats & luxury
    /// amenities only when dirtied, refresh visibility for affected players, check victory.
    pub(super) fn settle_after_action(&mut self, events: &mut Vec<GameEvent>) {
        // 1. Sync spatial index from command deltas.
        self.runtime.sync_spatial(&self.state, &mut self.deltas);

        // 2. Defeat check (e.g. last city captured or last settler taken).
        let defeated = if self.state.pending_capture().is_some() {
            Vec::new()
        } else {
            let mut world = self.state.world_mut(&mut self.deltas);
            lifecycle::reconcile_defeats(&self.rules, &mut world)
        };
        for pid in defeated {
            events.push(GameEvent::PlayerEliminated { player: pid });
        }

        if !self.state.diplomacy().levies().is_empty() {
            let mut world = self.state.world_mut(&mut self.deltas);
            crate::diplomacy::levy::settle(&mut world);
        }

        // 3. Reconcile luxury amenities ONLY if amenities dirty bit fired.
        if self.deltas.dirty().has(DirtyMask::AMENITIES) {
            let mut world = self.state.world_mut(&mut self.deltas);
            economy::reconcile_luxury_amenities(&self.rules, &mut world);
        }

        // 4. Sync spatial index again if defeats removed units.
        self.runtime.sync_spatial(&self.state, &mut self.deltas);

        self.publish_sight();
        self.reconciled = self.state.pending_capture().is_none();

        // 6. Victory check.
        if let Some(v) = lifecycle::evaluate_victory(&self.state) {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_victory(v);
            events.push(GameEvent::VictoryAchieved {
                winner: v.winner,
                kind: v.kind,
                turn: v.turn,
            });
        }

        if self.verify_runtime {
            self.runtime
                .verify_matches_rebuild(&self.state)
                .expect("SimRuntime spatial index drifted from authoritative GameState");
        }
        self.deltas.clear();
    }

    pub(super) fn publish_sight(&mut self) {
        // 5. Refresh visibility only for players touched by deltas.
        let dirty_vis = self
            .runtime
            .dirty_visibility_mask(&self.state, &self.deltas);
        if !dirty_vis.is_empty() {
            let movement = visibility::single_move(self.deltas.entries());
            let mut world = self.state.world_mut(&mut self.deltas);
            if !movement.is_some_and(|m| {
                visibility::refresh_move(&self.rules, &mut world, &mut self.runtime, m)
            }) {
                visibility::refresh_player_mask(
                    &self.rules,
                    &mut world,
                    &mut self.runtime,
                    dirty_vis,
                );
            }
            if self.verify_runtime {
                visibility::verify_sight(&self.rules, &self.state, &self.runtime, dirty_vis);
            }
        }
    }

    /// End current player's activation (healing, round wrap, advance to next living player).
    pub(super) fn finish_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        // End-of-turn Tourism + unit & city healing (verified Civ VI order: runs at deactivation).
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            progression::culture::settle_tourism(&self.rules, &mut world, actor);
        }
        self.settle_deactivation_healing(actor);
        crate::combat::weapons::expose(&mut self.state.world_mut(&mut self.deltas), actor);
        self.settle_after_action(events);
        if self.state.phase() == Phase::Finished {
            return;
        }

        self.advance_roster(actor, events);
    }

    fn advance_roster(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        // Advance roster to next living player; wrap turn counter when looping back.
        let total = self.state.players().slot_count();
        let mut next = None;
        let mut wrapped = false;
        for step in 1..=total {
            let raw = (actor.index() + step) % total;
            if actor.index() + step >= total {
                wrapped = true;
            }
            let pid = PlayerId::from_index(raw);
            if self.state.players().get(pid).is_some_and(|p| p.alive) {
                next = Some(pid);
                break;
            }
        }

        let Some(next_player) = next else {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_phase(Phase::Finished);
            return;
        };

        if wrapped {
            let new_turn = self.state.turn() + 1;
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.set_turn(new_turn);
                diplomacy::deals::settle(&mut world, events);
            }
            self.settle_round_boundary(events);
            if self.state.phase() == Phase::Finished {
                return;
            }
        }

        {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_active_player(next_player);
        }
        self.begin_activation(next_player, events);
        // A rebellion may have eliminated the newly activated player.
        if self.state.phase() != Phase::Finished
            && self
                .state
                .players()
                .get(next_player)
                .is_some_and(|p| !p.alive)
        {
            self.advance_roster(next_player, events);
        }
    }

    fn settle_deactivation_healing(&mut self, actor: PlayerId) {
        let units: Vec<UnitId> = self
            .state
            .players()
            .get(actor)
            .map(|p| p.units.clone())
            .unwrap_or_default();

        for uid in units {
            let Some(u) = self.state.units().get(uid) else {
                continue;
            };
            if u.acted_this_turn || u.hp >= Unit::MAX_HP {
                continue;
            }
            let def = self.rules.unit(u.kind);
            let owner_of_plot = self.state.board().owner(u.plot);
            let in_own_city = self
                .state
                .city_at_plot(u.plot)
                .is_some_and(|(_, c)| c.owner == actor);
            let heal: i16 = match def.domain {
                Domain::Sea => {
                    if owner_of_plot == Some(actor) {
                        20
                    } else {
                        0
                    }
                }
                _ => {
                    if in_own_city {
                        20
                    } else if owner_of_plot == Some(actor) {
                        15
                    } else if owner_of_plot.is_none() {
                        10
                    } else {
                        5
                    }
                }
            };
            let heal=heal.saturating_add(modifiers::unit_bonus(&self.rules,&self.state,u,Channel::Healing) as i16);
            if heal > 0 {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(uid, |u| {
                    u.hp = (u.hp + heal).min(Unit::MAX_HP);
                });
            }
        }

        // Heal cities (+20 HP if below max_hp).
        let cities: Vec<CityId> = self
            .state
            .players()
            .get(actor)
            .map(|p| p.cities.clone())
            .unwrap_or_default();
        for cid in cities {
            if self
                .state
                .cities()
                .get(cid)
                .is_some_and(|c| c.hp < c.max_hp)
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_city(cid, |c| {
                    c.hp = (c.hp + 20).min(c.max_hp);
                });
            }
        }
    }

    /// Round boundary: update world era, periodic barbarian camp spawns (world object only).
    fn settle_round_boundary(&mut self, events: &mut Vec<GameEvent>) {
        // Update world era to max major player era.
        let max_era = self
            .state
            .players()
            .iter()
            .filter(|(_, p)| p.alive && p.kind == PlayerKind::Major)
            .map(|(_, p)| p.era)
            .max()
            .unwrap_or(self.state.world_era());
        if max_era > self.state.world_era() {
            let mut world = self.state.world_mut(&mut self.deltas);
            for (player, age) in progression::ages::advance(&mut world, max_era) {
                progression::expire_policies(&self.rules, &mut world, player);
                events.push(GameEvent::AgeStarted {
                    player,
                    age,
                    era: max_era,
                });
            }
        }

        if self.state.world_era() >= c6_rules::Era::Medieval {
            let mut world = self.state.world_mut(&mut self.deltas);
            diplomacy::congress::advance(&mut world, events);
        }

        // Barbarian camps spawn a unit every 12 turns if camp plot is unoccupied (cap total barb units).
        let barb_id = self
            .state
            .players()
            .iter()
            .find(|(_, p)| p.alive && p.kind == PlayerKind::Barbarian)
            .map(|(id, _)| id);
        if let Some(barb_id) = barb_id {
            let barb_units = self
                .state
                .players()
                .get(barb_id)
                .map_or(0, |p| p.units.len());
            if barb_units < 12 {
                let mut spawns = Vec::new();
                {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    for camp in world.camps_mut() {
                        camp.turns_since_spawn += 1;
                        if camp.turns_since_spawn >= 12 {
                            camp.turns_since_spawn = 0;
                            spawns.push(camp.plot);
                        }
                    }
                }
                for plot in spawns {
                    if !self.runtime.has_any_unit(plot) {
                        let def = self.rules.unit(self.stock_ids.warrior);
                        let mp = MovementPoints::from_whole(def.base_movement as u32);
                        let mut world = self.state.world_mut(&mut self.deltas);
                        world.spawn_unit(Unit {
                            id: UnitId::NONE,
                            owner: barb_id,
                            kind: self.stock_ids.warrior,
                            plot,
                            hp: Unit::MAX_HP,
                            movement: mp,
                            movement_start: mp,
                            has_moved: false,
                            attacks_remaining: 1,
                            charges: 0,
                            xp: 0,
                            level: 0,
                            promotions: Default::default(),
                            formation: Default::default(),
                            exit_cost: Default::default(),
                            escort: None,
                            fortified_turns: 0,
                            embarked: false,
                            standing_order: StandingOrder::None,
                            acted_this_turn: false,
                            religion: None,
                        });
                    }
                }
            }
        }

        self.settle_after_action(events);
    }

    /// Start-of-turn settlement in exact verified Civ VI order:
    /// Science -> Gold -> Culture -> Faith -> Influence -> Resources -> Per-City (Prod/Growth/Borders/Citizens) -> Units readiness.
    fn begin_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        events.push(GameEvent::TurnStarted {
            turn: self.state.turn(),
            player: actor,
        });
        let Some(player_kind) = self.state.players().get(actor).map(|p| p.kind) else {
            return;
        };

        if player_kind != PlayerKind::Barbarian {
            if !self.state.players().get(actor).unwrap().spies.is_empty() {
                let mut world = self.state.world_mut(&mut self.deltas);
                crate::espionage::settle(&self.rules, self.stock_ids, &mut world, actor, events);
            }
            // Aggregate empire opening yields across all owned cities.
            let cities: Vec<CityId> = self
                .state
                .players()
                .get(actor)
                .map(|p| p.cities.clone())
                .unwrap_or_default();
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                economy::collect_strategic_resources(&self.rules, &mut world, actor);
                economy::power::settle(&self.rules, &mut world, actor);
            }
            let mut total = modifiers::sum_yields(
                &self.rules,
                &self.state,
                TargetKind::Player,
                Channel::YieldFlat,
                &EvalContext::for_player(actor),
            );
            let mut bldg_maint = 0i32;
            for &cid in &cities {
                total += economy::city_yields(&self.rules, &self.state, cid);
                if let Some(c) = self.state.cities().get(cid) {
                    for bi in c.buildings.iter_ones() {
                        if !c.pillaged_buildings.contains(bi) {
                            bldg_maint += self.rules.buildings[bi].maintenance;
                        }
                    }
                    for &did in &c.districts {
                        if let Some(d) = self.state.districts().get(did)
                            && d.completed
                            && !d.pillaged
                        {
                            bldg_maint += self.rules.district(d.kind).maintenance;
                        }
                    }
                }
            }
            let unit_disc = modifiers::sum_i32(
                &self.rules,
                &self.state,
                TargetKind::Player,
                Channel::MaintenanceDiscount,
                &EvalContext::for_player(actor),
            );
            let unit_maint: i32 = self
                .state
                .players()
                .get(actor)
                .into_iter()
                .flat_map(|p| p.units.iter())
                .filter_map(|&uid| self.state.units().get(uid))
                .map(|u| economy::treasury::upkeep(&self.rules, u, unit_disc))
                .sum();

            let agents = self
                .state
                .players()
                .get(actor)
                .unwrap()
                .spies
                .iter()
                .flatten()
                .count() as i32;
            let unit_maint = unit_maint
                + agents * (self.rules.unit(self.stock_ids.spy).maintenance - unit_disc).max(0);

            let unit_maint = unit_maint
                + crate::combat::weapons::maintenance(self.state.players().get(actor).unwrap());

            // 1. Science.
            let completed_tech = {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::credit_science(&self.rules, &mut world, actor, total.science)
            };
            if let Some(tech) = completed_tech {
                events.push(GameEvent::TechCompleted {
                    player: actor,
                    tech,
                });
            }

            // 2. Gold treasury & maintenance.
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                let net_gold = (total.gold as i64) - ((bldg_maint + unit_maint) as i64) * 100;
                economy::treasury::settle(
                    &self.rules,
                    &mut world,
                    actor,
                    net_gold,
                    unit_disc,
                    events,
                );
                if let Some(p) = world.player_mut(actor) {
                    p.faith = p.faith.saturating_add(total.faith.max(0) as i64);
                }
            }

            // 3. Culture (Civics).
            let completed_civic = {
                let mut world = self.state.world_mut(&mut self.deltas);
                progression::credit_culture(&self.rules, &mut world, actor, total.culture)
            };
            if let Some(civic) = completed_civic {
                events.push(GameEvent::CivicCompleted {
                    player: actor,
                    civic,
                });
            }

            // 4. Influence, Strategic Resources, Passive Religion, Great People, and Trade Routes.
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::settle_influence_with_rules(&self.rules, &mut world, actor);
                progression::religion::settle_pressure(&self.rules, &mut world, actor);
                progression::great_people::settle_great_people(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                );
                economy::trade::settle_routes(&mut world, actor);
            }
            self.runtime.sync_spatial(&self.state, &mut self.deltas);

            // 5. Per-city settlement (Production -> Growth -> Borders -> Loyalty -> Citizens -> Combat Restore).
            for cid in cities {
                let completed = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    let item = economy::settle_city_activation(
                        &self.rules,
                        &mut world,
                        &self.runtime,
                        cid,
                    );
                    if let Some(it) = item {
                        progression::boosts::on_production_completed(
                            &self.rules,
                            self.stock_ids,
                            &mut world,
                            actor,
                            it,
                        );
                    }
                    if let Some(pop) = world.state().cities().get(cid).map(|c| c.population) {
                        progression::boosts::on_city_grew(
                            &self.rules,
                            self.stock_ids,
                            &mut world,
                            actor,
                            pop,
                        );
                    }
                    item
                };
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
                if let Some(item) = completed {
                    events.push(GameEvent::ProductionCompleted { city: cid, item });
                }
                let mut world = self.state.world_mut(&mut self.deltas);
                if player_kind != PlayerKind::FreeCities
                    && diplomacy::loyalty::settle_city_loyalty(
                        &self.rules,
                        &mut world,
                        &self.runtime,
                        cid,
                    )
                    && let Some(new_owner) =
                        lifecycle::ownership::rebel(&self.rules, self.stock_ids, &mut world, cid)
                {
                    events.push(GameEvent::CityRebelled {
                        city: cid,
                        previous_owner: actor,
                        new_owner,
                    });
                    self.runtime.sync_spatial(&self.state, &mut self.deltas);
                }
            }
        }

        // 6. Units readiness restore.
        let units: Vec<UnitId> = self
            .state
            .players()
            .get(actor)
            .map(|p| p.units.clone())
            .unwrap_or_default();
        for uid in &units {
            let max_mp = movement::max_movement(&self.rules, &self.state, *uid);
            let attacks = self.state.units().get(*uid).map_or(0, |u| {
                crate::combat::attacks_per_turn(&self.rules, &self.state, u)
            });
            let mut world = self.state.world_mut(&mut self.deltas);
            world.edit_unit(*uid, |u| {
                if u.standing_order == StandingOrder::Fortify && !u.acted_this_turn {
                    u.fortified_turns = (u.fortified_turns + 1).min(2);
                }
                if u.standing_order == StandingOrder::Skip {
                    u.standing_order = StandingOrder::None;
                }
                u.movement = max_mp;
                u.movement_start = max_mp;
                u.exit_cost = MovementPoints::ZERO;
                u.has_moved = false;
                u.attacks_remaining = attacks;
                u.acted_this_turn = false;
            });
        }

        // Continue any queued MoveTo standing orders.
        for uid in units {
            if self
                .state
                .units()
                .get(uid)
                .is_some_and(|u| matches!(u.standing_order, StandingOrder::MoveTo { .. }))
            {
                self.advance_unit_move_to(actor, uid, events);
            }
        }

        self.settle_after_action(events);
    }
}
