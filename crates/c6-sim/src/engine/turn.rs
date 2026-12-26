//! Activation, queued movement, reconciliation and round boundaries.

use super::{GameEvent, Simulator};
use crate::modifiers::EvalContext;
use crate::{diplomacy, economy, lifecycle, modifiers, movement, progression, visibility};
use c6_core::EntityId;
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_rules::{Channel, Domain, TargetKind};
use c6_state::{DirtyMask, Phase, PlayerKind, StandingOrder, Unit};

impl Simulator {
    /// Initial visibility publication and first player's activation.
    pub(super) fn initialize_match(&mut self) {
        self.deltas.clear();
        self.initial_arrivals();
        self.resolve_arrivals();
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            visibility::refresh_all(&self.rules, &mut world, &mut self.runtime);
        }
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        self.deltas.clear();

        let first = self.state.active_player();
        let mut events = Vec::new();
        crate::climate::advance(
            &self.rules,
            &mut self.state.world_mut(&mut self.deltas),
            &mut events,
        );
        self.begin_activation(first, &mut events);
    }

    /// Delta-driven post-action settlement: sync spatial index, reconcile defeats & luxury
    /// amenities only when dirtied, refresh visibility for affected players, check victory.
    pub(super) fn settle_after_action(&mut self, events: &mut Vec<GameEvent>) {
        if self.deltas.dirty().has(DirtyMask::SITE_REWARD) {
            events.extend(
                self.deltas
                    .entries()
                    .iter()
                    .filter_map(|&delta| match delta {
                        c6_state::Delta::CampCleared { player, plot } => {
                            Some(GameEvent::CampCleared { player, plot })
                        }
                        c6_state::Delta::VillageClaimed { player, plot } => {
                            Some(GameEvent::VillageClaimed { player, plot })
                        }
                        _ => None,
                    }),
            );
        }
        // 1. Sync spatial index from command deltas.
        self.runtime.sync_spatial(&self.state, &mut self.deltas);

        // 2. Defeat check (e.g. last city captured or last settler taken).
        let defeated = if self.state.pending_capture().is_some() {
            Vec::new()
        } else {
            let mut world = self.state.world_mut(&mut self.deltas);
            lifecycle::reconcile_defeats(&self.rules, &mut world)
        };
        // Envoys, governor assignments, and elimination can all change the
        // suzerain of a city-state without a declaration of war.
        let minor_diplomacy = |delta: &c6_state::Delta| {
            let c6_state::Delta::DiplomacyChanged { a, b } = *delta else {
                return false;
            };
            [a, b].into_iter().any(|id| {
                self.state
                    .players()
                    .get(id)
                    .is_some_and(|p| p.kind == PlayerKind::CityState)
            })
        };
        if !defeated.is_empty() || self.deltas.entries().iter().any(minor_diplomacy) {
            diplomacy::war::align_minors(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                events,
            );
        }
        for pid in defeated {
            events.push(GameEvent::PlayerEliminated { player: pid });
        }

        if !self.state.diplomacy().levies().is_empty() {
            let mut world = self.state.world_mut(&mut self.deltas);
            crate::diplomacy::levy::settle_with_rules(&self.rules, &mut world);
        }

        // 3. Reconcile luxury amenities ONLY if amenities dirty bit fired.
        if self.deltas.dirty().has(DirtyMask::AMENITIES) {
            let mut world = self.state.world_mut(&mut self.deltas);
            economy::reconcile_luxury_amenities(&self.rules, &mut world);
        }

        // 4. Resolve arrival effects and sync new moves and removals.
        self.resolve_arrivals();
        self.runtime.sync_spatial(&self.state, &mut self.deltas);

        self.publish_sight();
        self.runtime.sync_spatial(&self.state, &mut self.deltas);
        self.state
            .world_mut(&mut self.deltas)
            .invalidate_waypoints();
        self.reconciled = self.state.pending_capture().is_none();

        // 6. Victory check.
        if let Some(v) = lifecycle::evaluate_victory_with_rules(&self.rules, &self.state) {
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
                .and_then(|()| self.runtime.verify_navigation(&self.rules, &self.state))
                .expect("SimRuntime spatial index drifted from authoritative GameState");
        }
        self.deltas.clear();
    }

    pub(super) fn publish_sight(&mut self) {
        // 5. Refresh visibility only for players touched by deltas.
        let (dirty_vis, memory) =
            self.runtime
                .sight_updates_with_rules(&self.rules, &self.state, &self.deltas);
        if dirty_vis.is_empty() && memory.is_empty() {
            self.deltas.mark_sight_published();
            return;
        }
        let incremental = !dirty_vis.is_empty()
            && visibility::units::plan(
                &self.rules,
                &self.state,
                &mut self.runtime,
                dirty_vis,
                self.deltas.pending_sight(),
            );
        let mut rescan = c6_core::BitMask64::EMPTY;
        if !incremental || !memory.is_empty() {
            use c6_state::Delta;
            let plots = &mut self.runtime.scratch.seen_changes;
            plots.clear();
            for &delta in self.deltas.pending_sight() {
                match delta {
                    Delta::PlotChanged { plot } | Delta::DistrictChanged { plot, .. } => {
                        plots.push(plot)
                    }
                    Delta::FullRebuild => rescan = dirty_vis,
                    Delta::PlayerResearchChanged { player } => {
                        rescan.insert(player.index());
                    }
                    _ => {}
                }
            }
        }
        let mut world = self.state.world_mut(&mut self.deltas);
        if incremental {
            visibility::units::publish(&self.rules, &mut world, &mut self.runtime, dirty_vis);
        } else if !dirty_vis.is_empty() {
            visibility::refresh_changed(
                &self.rules,
                &mut world,
                &mut self.runtime,
                dirty_vis,
                rescan,
            );
        }
        // A rebuild snapshots edited plots itself. Incremental publication
        // touches only new sight, so also refresh plots that stayed visible.
        let memory = if incremental {
            memory
        } else {
            c6_core::BitMask64(memory.0 & !dirty_vis.0)
        };
        if !memory.is_empty() {
            visibility::refresh_memory(
                &self.rules,
                &mut world,
                memory,
                &self.runtime.scratch.seen_changes,
            );
        }
        self.deltas.mark_sight_published();
        if self.verify_runtime {
            visibility::verify_sight(
                &self.rules,
                &self.state,
                &self.runtime,
                c6_core::BitMask64(dirty_vis.0 | memory.0),
            );
        }
    }

    /// End current player's activation (healing, round wrap, advance to next living player).
    pub(super) fn finish_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        diplomacy::intelligence::deactivate(
            &self.rules,
            &mut self.state.world_mut(&mut self.deltas),
            actor,
        );
        economy::stockpile::trim(
            &self.rules,
            &mut self.state.world_mut(&mut self.deltas),
            actor,
        );
        self.settle_deactivation_healing(actor);
        crate::combat::weapons::expose(
            &self.rules,
            &mut self.state.world_mut(&mut self.deltas),
            actor,
        );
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
                if world.state().quests().needs_cleanup() {
                    world.edit_quests(|log| log.cleanup());
                }
                let mut reopened = Vec::new();
                for p in world.state().fallout_expiring(new_turn) {
                    if let Some(city) = world.state().board().city_owner(p)
                        && !reopened.contains(&city)
                    {
                        reopened.push(city);
                    }
                }
                world.set_turn(new_turn);
                for city in reopened {
                    economy::reassign_citizens(&self.rules, &mut world, city);
                }
                diplomacy::deals::settle_with_rules(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    events,
                );
            }
            crate::climate::advance(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                events,
            );
            self.settle_round_boundary(events);
            if self.state.phase() == Phase::Finished {
                return;
            }
            if let Some(voter) = diplomacy::congress::next_voter(&self.state) {
                self.state
                    .world_mut(&mut self.deltas)
                    .set_active_player(voter);
                return;
            }
        }
        self.start_roster_player(next_player, events);
    }

    pub(super) fn continue_session(&mut self, events: &mut Vec<GameEvent>) {
        let mut world = self.state.world_mut(&mut self.deltas);
        if let Some(voter) = diplomacy::congress::next_voter(world.state()) {
            world.set_active_player(voter);
            self.settle_after_action(events);
            return;
        }
        diplomacy::congress::resolve(&self.rules, &mut world, events);
        self.settle_after_action(events);
        let first = self
            .state
            .players()
            .iter()
            .find_map(|(id, p)| p.alive.then_some(id));
        if self.state.phase() != Phase::Finished
            && let Some(first) = first
        {
            self.start_roster_player(first, events);
        }
    }

    fn start_roster_player(&mut self, next_player: PlayerId, events: &mut Vec<GameEvent>) {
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
            if u.hp >= Unit::MAX_HP
                || ((u.acted_this_turn
                    || self.state.flight(uid).is_some_and(|f| f.patrol.is_some()))
                    && !modifiers::has_ability(
                        &self.rules,
                        &self.state,
                        u,
                        c6_rules::RuleFlag::HealAfterAction,
                    ))
                || (self.state.has_fallout()
                    && self.state.fallout(crate::combat::air::position(
                        &self.rules,
                        &self.state,
                        u,
                    )) > 0
                    && self
                        .state
                        .players()
                        .get(actor)
                        .is_some_and(|p| p.kind != c6_state::PlayerKind::Barbarian))
            {
                continue;
            }
            let def = self.rules.unit(u.kind);
            // Strategic healing needs one unreserved copy even when the
            // unit has no ongoing maintenance cost.
            if let Some(resource) = def.prereq_resource
                && let Some(player) = self.state.players().get(actor)
                && matches!(player.kind, PlayerKind::Major | PlayerKind::FreeCities)
                && economy::stockpile::available(&self.rules, &self.state, player, resource) < 1
            {
                continue;
            }
            let owner_of_plot = self.state.board().owner(u.plot);
            if owner_of_plot != Some(actor)
                && modifiers::has_flag(
                    &self.rules,
                    &self.state,
                    c6_rules::RuleFlag::NoForeignHealing,
                    &EvalContext::for_player(actor),
                )
            {
                continue;
            }
            let in_own_city = self
                .state
                .city_at_plot(u.plot)
                .is_some_and(|(_, c)| c.owner == actor);
            let heal: i16 = match def.domain {
                Domain::Sea => {
                    use crate::movement::borders::{Territory, territory};
                    match territory(&self.state, actor, u.plot) {
                        Territory::Friendly => 20,
                        Territory::Neutral => modifiers::unit_bonus(
                            &self.rules,
                            &self.state,
                            u,
                            Channel::NeutralHealing,
                        ) as i16,
                        Territory::Enemy => modifiers::unit_bonus(
                            &self.rules,
                            &self.state,
                            u,
                            Channel::EnemyHealing,
                        ) as i16,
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
            let heal = heal
                .saturating_add(
                    self.state
                        .congress()
                        .emergency_healing(u.owner, self.state.board().owner(u.plot)),
                )
                .saturating_add(crate::progression::great_people::actions::healing(
                    &self.state,
                    u,
                ))
                .saturating_add(
                    modifiers::unit_bonus(&self.rules, &self.state, u, Channel::Healing) as i16,
                );
            let heal = if def.domain == Domain::Land {
                let b = self.state.board();
                let bonus = b
                    .geometry()
                    .neighbors_raw(u.plot)
                    .into_iter()
                    .filter_map(c6_core::PlotId::into_option)
                    .filter_map(|p| b.landmark(p))
                    .map(|s| s.healing)
                    .max()
                    .unwrap_or_default();
                heal.saturating_add(i16::from(bonus))
            } else {
                heal
            };
            if heal > 0 {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(uid, |u| {
                    u.hp = (u.hp + heal).min(Unit::MAX_HP);
                });
            }
        }

        // Garrison healing is per district. Outer defenses are repaired
        // separately, and neither a siege nor fallout permits recovery.
        let mut heal = Vec::new();
        for &city in &self.state.players().get(actor).unwrap().cities {
            let Some(c) = self.state.cities().get(city) else {
                continue;
            };
            for &id in &c.districts {
                let Some(d) = self.state.districts().get(id) else {
                    continue;
                };
                let center = d.plot == c.plot;
                let damaged = if center {
                    c.hp < c.max_hp
                } else {
                    d.hp < d.max_hp
                };
                if damaged
                    && d.completed
                    && !d.pillaged
                    && self.state.fallout(d.plot) == 0
                    && !crate::combat::besieged(&self.rules, &self.state, &self.runtime, id)
                {
                    heal.push((id, center.then_some(city)));
                }
            }
        }
        let mut world = self.state.world_mut(&mut self.deltas);
        for (id, city) in heal {
            if let Some(city) = city {
                world.edit_city(city, |c| c.hp = (c.hp + 20).min(c.max_hp));
            } else {
                world.edit_district(id, |d| d.hp = (d.hp + 20).min(d.max_hp));
            }
        }
    }

    /// Round boundary for the world era and Congress.
    fn settle_round_boundary(&mut self, events: &mut Vec<GameEvent>) {
        diplomacy::decay_grievances(&self.rules, &mut self.state.world_mut(&mut self.deltas));
        let mut world = self.state.world_mut(&mut self.deltas);
        for (player, age) in progression::ages::begin_round(&self.rules, &mut world) {
            progression::expire_policies(&self.rules, &mut world, player);
            events.push(GameEvent::AgeStarted {
                player,
                age,
                era: world.state().world_era(),
            });
        }

        progression::great_people::begin_round(&self.rules, &mut world);
        diplomacy::congress::emergency::settle(&self.rules, self.stock_ids, &mut world, events);
        diplomacy::congress::competitions::settle(&self.rules, &mut world, events);
        diplomacy::award_favor(&self.rules, &mut world);
        if self.state.world_era() >= c6_rules::Era::Medieval {
            let mut world = self.state.world_mut(&mut self.deltas);
            diplomacy::congress::advance_with_rules(&self.rules, &mut world, events);
        }

        self.settle_after_action(events);
    }

    /// Start-of-turn settlement in exact verified Civ VI order:
    /// Science -> Gold -> Culture -> Faith -> Influence -> Resources -> Per-City (Prod/Growth/Borders/Citizens) -> Units readiness.
    fn begin_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        diplomacy::intelligence::gossip::flush(&mut self.state.world_mut(&mut self.deltas));
        events.push(GameEvent::TurnStarted {
            turn: self.state.turn(),
            player: actor,
        });
        let Some(player_kind) = self.state.players().get(actor).map(|p| p.kind) else {
            return;
        };

        if player_kind == PlayerKind::Major {
            let turn = self.state.turn();
            let score = lifecycle::victory_score(&self.rules, &self.state, actor);
            self.state
                .world_mut(&mut self.deltas)
                .player_mut(actor)
                .unwrap()
                .save_score(turn, score);
        }
        if player_kind == PlayerKind::Major
            && self
                .state
                .players()
                .get(actor)
                .is_some_and(|p| p.favor_at_activation != p.diplomatic_favor || p.new_favor != 0)
        {
            let mut w = self.state.world_mut(&mut self.deltas);
            let mut p = w.player_mut(actor).unwrap();
            p.set_new_favor(p.diplomatic_favor - p.favor_at_activation);
            p.set_favor_at_activation(p.diplomatic_favor);
        }
        if player_kind != PlayerKind::Barbarian {
            crate::combat::air::opening(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
            );
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            if self
                .state
                .players()
                .get(actor)
                .is_some_and(|p| !p.espionage.spies.is_empty())
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                crate::espionage::settle(&self.rules, self.stock_ids, &mut world, actor, events);
            }
            // Aggregate empire opening yields across all owned cities.
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                if world
                    .state()
                    .players()
                    .get(actor)
                    .is_some_and(|p| p.governors.need_tick(&p.governor_assignments))
                {
                    let influence =
                        diplomacy::influence::Influence::ambassador(world.state(), actor);
                    if world.advance_governors(actor) {
                        if let Some(before) = influence {
                            before.resolve(&self.rules, &mut world, actor);
                        }
                        diplomacy::war::align_minors(&self.rules, &mut world, events);
                    }
                }
                diplomacy::levy::settle_with_rules(&self.rules, &mut world);
                diplomacy::statements::settle(&mut world, actor, events);
                diplomacy::weariness::settle(&mut world, actor);
                crate::climate::reset_consumption(&mut world, actor);
                economy::collect_strategic_resources(&self.rules, &mut world, actor);
                economy::power::settle(&self.rules, &mut world, actor);
                progression::space::advance(&self.rules, &mut world, actor, events);
            }
            let mut batch = modifiers::YieldBatch::new(&self.rules, &self.state);
            let mut total = batch.sum(
                TargetKind::Player,
                Channel::YieldFlat,
                &EvalContext::for_player(actor),
            );
            let mut bldg_maint = 0i32;
            let mut has_siphon = false;
            let Some(player) = self.state.players().get(actor) else {
                return;
            };
            let mut cities = std::mem::take(&mut self.runtime.scratch.opening);
            cities.clear();
            for &cid in &player.cities {
                let opening = economy::opening_yields(&mut batch, cid);
                cities.push((cid, opening));
                total += opening.yields;
                if let Some(c) = self.state.cities().get(cid) {
                    has_siphon |= c.siphoned_gold > 0;
                    for bi in c.buildings.iter_ones() {
                        if !c.pillaged_buildings.contains(bi) {
                            let building = &self.rules.buildings[bi];
                            bldg_maint += if building.blocks_coastal_flooding {
                                crate::climate::coast::multiplier(&self.state, c)
                            } else {
                                building.maintenance
                            };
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
            let pct = batch.sum(
                TargetKind::Player,
                Channel::LocalYieldPercent,
                &EvalContext::for_player(actor),
            );
            total.science = total.science * (100 + pct.science) / 100;
            total.culture = total.culture * (100 + pct.culture) / 100;
            diplomacy::alliances::add_yields(&self.rules, &self.state, actor, &mut total);
            let unit_disc = modifiers::sum_i32(
                &self.rules,
                &self.state,
                TargetKind::Player,
                Channel::MaintenanceDiscount,
                &EvalContext::for_player(actor),
            );
            let unit_maint: i32 = player
                .units
                .iter()
                .filter_map(|&uid| self.state.units().get(uid))
                .map(|u| economy::treasury::upkeep(&self.rules, u, unit_disc))
                .sum();
            let agents = player.espionage.spies.iter().flatten().count() as i32;
            let unit_maint = unit_maint
                + agents * (self.rules.unit(self.stock_ids.spy).maintenance - unit_disc).max(0);

            let weapon_discount = modifiers::sum_i32(
                &self.rules,
                &self.state,
                TargetKind::Player,
                Channel::WeaponMaintenanceDiscount,
                &EvalContext::for_player(actor),
            );
            let weapons = crate::combat::weapons::maintenance(player) * (100 - weapon_discount);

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
                let losses = if has_siphon {
                    economy::treasury::apply_siphon_losses(&mut world, &cities)
                } else {
                    0
                };
                let net_gold = (total.gold as i64)
                    + diplomacy::congress::emergency::hostile::envoy_gold(world.state(), actor)
                    - losses
                    - ((bldg_maint + unit_maint) as i64) * 100
                    - i64::from(weapons);
                economy::treasury::settle(
                    &self.rules,
                    &mut world,
                    actor,
                    net_gold,
                    unit_disc,
                    events,
                );
                if let Some(mut p) = world.player_mut(actor) {
                    p.set_faith(p.faith.saturating_add(total.faith.max(0) as i64));
                }
            }

            // 3. Culture (Civics).
            let completed_civic = {
                let mut world = self.state.world_mut(&mut self.deltas);
                let completed =
                    progression::credit_culture(&self.rules, &mut world, actor, total.culture);
                progression::culture::settle_tourism(&self.rules, &mut world, actor);
                completed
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
                diplomacy::influence_income(&self.rules, &mut world, actor);
                progression::religion::settle_pressure(&self.rules, &mut world, actor);
                progression::great_people::settle_great_people(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    actor,
                );
            }
            self.runtime.sync_spatial(&self.state, &mut self.deltas);

            // 5. Settle production, growth and citizen assignments before loyalty.
            let mut rebellions = Vec::new();
            for (cid, opening) in cities.drain(..) {
                let before = self
                    .state
                    .cities()
                    .get(cid)
                    .map(|c| (c.population, c.territory.len(), c.worked_plots.is_empty()));
                let completed = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    economy::settle_opening(&self.rules, &mut world, &self.runtime, cid, opening)
                };
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
                if let Some(item) = completed {
                    events.push(GameEvent::ProductionCompleted { city: cid, item });
                }
                let mut world = self.state.world_mut(&mut self.deltas);
                let yields =
                    if completed.is_some()
                        || before
                            != world.state().cities().get(cid).map(|c| {
                                (c.population, c.territory.len(), c.worked_plots.is_empty())
                            })
                    {
                        economy::opening_yields(
                            &mut modifiers::YieldBatch::new(&self.rules, world.state()),
                            cid,
                        )
                    } else {
                        opening
                    };
                if let Some(target) =
                    diplomacy::loyalty::settle(&self.rules, &mut world, &self.runtime, cid, yields)
                {
                    rebellions.push((cid, target));
                }
                economy::reassign_citizens(&self.rules, &mut world, cid);
            }
            // Finish every city's pressure calculation before moving any borders.
            for (cid, target) in rebellions {
                let mut world = self.state.world_mut(&mut self.deltas);
                if let Some(new_owner) = lifecycle::ownership::rebel(
                    &self.rules,
                    self.stock_ids,
                    &mut world,
                    cid,
                    target,
                ) {
                    events.push(GameEvent::CityRebelled {
                        city: cid,
                        previous_owner: actor,
                        new_owner,
                    });
                    self.runtime.sync_spatial(&self.state, &mut self.deltas);
                }
            }
            self.runtime.scratch.opening = cities;
        } else {
            crate::world::barbarians::activate(
                &self.rules,
                self.stock_ids,
                &mut self.state,
                &mut self.deltas,
                &mut self.runtime,
                actor,
            );
        }

        // 6. Units readiness restore.
        let units: Vec<UnitId> = self
            .state
            .players()
            .get(actor)
            .map(|p| p.units.clone())
            .unwrap_or_default();
        for uid in &units {
            let max_mp = self
                .state
                .units()
                .get(*uid)
                .map_or(MovementPoints::ZERO, |u| {
                    movement::allowance(&self.rules, &self.state, u, u.plot, u.embarked)
                });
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

        if !self.state.trade_routes().is_empty() {
            economy::trade::settle_routes(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
            );
            self.resolve_arrivals();
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            self.publish_sight();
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

        lifecycle::ownership::queue_accession(&mut self.state.world_mut(&mut self.deltas), actor);
        self.settle_after_action(events);
        if player_kind == PlayerKind::Major {
            crate::espionage::survey(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                &mut self.runtime,
                actor,
            );
        }
    }
}
