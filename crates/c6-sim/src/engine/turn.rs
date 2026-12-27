//! Activation, queued movement, reconciliation and round boundaries.

use super::{GameEvent, Simulator};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::{diplomacy, economy, lifecycle, modifiers, movement, progression, visibility};
use c6_core::{BitMask64, EntityId};
use c6_core::{MovementPoints, PlayerId, UnitId};
use c6_state::{DirtyMask, Phase, PlayerKind, StandingOrder, Unit};

impl Simulator {
    /// Initial visibility publication and first player's activation.
    pub(super) fn initialize_match(&mut self) {
        self.deltas.clear();
        self.initial_arrivals();
        self.resolve_arrivals();
        self.deltas.mark_sight_published();
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            visibility::refresh_all(&self.rules, &mut world, &mut self.runtime);
        }
        self.publish_sight();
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
                        c6_state::Delta::MeteorClaimed { player, plot } => {
                            Some(GameEvent::MeteorClaimed { player, plot })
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
        let lost_major = defeated.iter().any(|&pid| {
            self.state
                .players()
                .get(pid)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        });
        for pid in defeated {
            events.push(GameEvent::PlayerEliminated { player: pid });
        }

        if !self.state.diplomacy().levies().is_empty() {
            let mut world = self.state.world_mut(&mut self.deltas);
            crate::diplomacy::levy::settle_with_rules(&self.rules, &mut world);
        }

        // Construction, repair, ownership and suzerainty changes can all
        // satisfy the same requirement, including on the first loaded action.
        if !self.reconciled || self.deltas.dirty().has(DirtyMask::AMENITIES) {
            diplomacy::influence::nalanda(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                events,
            );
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
        if let Some(v) = lifecycle::action_victory(&self.state, lost_major) {
            self.declare_victory(v, events);
        } else if self.state.starting_majors() > 0
            && !self
                .state
                .players()
                .iter()
                .any(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        {
            self.state
                .world_mut(&mut self.deltas)
                .set_phase(Phase::Finished);
        }

        if self.verify_runtime {
            self.runtime
                .verify_matches_rebuild(&self.state)
                .and_then(|()| self.runtime.verify_navigation(&self.rules, &self.state))
                .expect("SimRuntime spatial index drifted from authoritative GameState");
        }
        self.deltas.clear();
    }

    fn publish_claim(&mut self, events: &mut Vec<GameEvent>) {
        if self.state.pending_capture().is_none()
            && let Some(v) = self.state.pending_victory()
        {
            self.declare_victory(v, events);
        }
    }

    fn declare_victory(&mut self, v: c6_state::Victory, events: &mut Vec<GameEvent>) {
        let mut world = self.state.world_mut(&mut self.deltas);
        world.set_victory(v);
        events.push(GameEvent::VictoryAchieved {
            winner: v.winner,
            kind: v.kind,
            turn: v.turn,
        });
    }

    pub(super) fn publish_sight(&mut self) {
        // Discoveries and first contact can finish quests, unlock techs
        // or change suzerainty. Publish each new source before verifying
        // the final footprints, without replaying earlier moves.
        let mut touched = BitMask64::EMPTY;
        while !self.deltas.pending_sight().is_empty() {
            let (dirty, memory) =
                self.runtime
                    .sight_updates_with_rules(&self.rules, &self.state, &self.deltas);
            if dirty.is_empty() && memory.is_empty() {
                self.deltas.mark_sight_published();
                break;
            }
            touched.0 |= dirty.0 | memory.0;
            self.publish_sight_batch(dirty, memory);
        }
        if self.verify_runtime && !touched.is_empty() {
            visibility::verify_sight(&self.rules, &self.state, &self.runtime, touched);
        }
    }

    fn publish_sight_batch(&mut self, dirty_vis: BitMask64, memory: BitMask64) {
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
                        // A patron's new visibility also applies to deposits the
                        // minor can already see, without adding a sight source.
                        for (id, p) in self.state.players().iter() {
                            if p.kind == PlayerKind::CityState && dirty_vis.contains(id.index()) {
                                rescan.insert(id.index());
                            }
                        }
                    }
                    Delta::DiplomacyChanged { a, b } => {
                        for id in [a, b] {
                            if self
                                .state
                                .players()
                                .get(id)
                                .is_some_and(|p| p.kind == PlayerKind::CityState)
                            {
                                rescan.insert(id.index());
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        // Consume only the input batch. The callbacks below append their own deltas.
        self.deltas.mark_sight_published();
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
    }

    /// End current player's activation (healing, round wrap, advance to next living player).
    pub(super) fn finish_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        if let Some(mut p) = self.state.world_mut(&mut self.deltas).player_mut(actor) {
            p.set_policy_unlocked_this_turn(false);
            p.set_government_review(c6_state::GovernmentReview::None);
        }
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
        self.state.world_mut(&mut self.deltas).clear_contacts(actor);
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

    pub(super) fn advance_roster(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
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
        // A rebellion can eliminate a major or leave the Free Cities seat
        // without orders. The latter stays alive for a later accession.
        if self.state.phase() != Phase::Finished
            && self.state.players().get(next_player).is_some_and(|p| {
                !p.alive
                    || (p.kind == PlayerKind::FreeCities
                        && p.cities.is_empty()
                        && p.units.is_empty())
            })
        {
            self.advance_roster(next_player, events);
        }
    }

    fn settle_deactivation_healing(&mut self, actor: PlayerId) {
        if self
            .state
            .players()
            .get(actor)
            .is_some_and(|p| p.kind == c6_state::PlayerKind::Barbarian)
        {
            return;
        }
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
            if !super::healing::resource_available(&self.rules, &self.state, u) {
                continue;
            }
            let heal = super::healing::rate(&self.rules, &self.state, &self.runtime, u);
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
        let mut sieges = Vec::new();
        let reports = self.state.players().iter().any(|(p, _)| {
            self.state
                .intelligence()
                .contact(p, actor)
                .is_some_and(|c| c.level >= 1)
        });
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
                let eligible =
                    damaged && d.completed && !d.pillaged && self.state.fallout(d.plot) == 0;
                // The city-center signal also fires at full health.
                if !eligible && !(center && reports) {
                    continue;
                }
                if crate::combat::besieged(&self.rules, &self.state, &self.runtime, id) {
                    if center {
                        sieges.push(city);
                    }
                } else if eligible {
                    heal.push((id, center.then_some(city)));
                }
            }
        }
        let mut world = self.state.world_mut(&mut self.deltas);
        for city in sieges {
            gossip::notify(&mut world, Gossip::Besieged(city), actor, None);
        }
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

        // XP2 publishes the turn-start signal before freezing the score or
        // applying income. Finish the activation so extended play can resume.
        if self.state.victory().is_none()
            && self.state.reached_turn_limit()
            && !self.state.victory_options().score
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_phase(Phase::Finished);
            for player in lifecycle::defeats(&self.rules, &mut world, true) {
                events.push(GameEvent::PlayerEliminated { player });
            }
            events.push(GameEvent::TimeDefeat {
                turn: self.state.turn(),
            });
            self.settle_after_action(events);
            return;
        }
        if let Some(result) = lifecycle::activation_victory(&self.rules, &self.state, actor) {
            self.declare_victory(result, events);
        }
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
            }
            let mut cities = std::mem::take(&mut self.runtime.scratch.opening);
            cities.clear();
            let economy::treasury::OpeningBudget {
                total,
                unit_disc,
                has_siphon,
                maintenance,
            } = economy::treasury::budget(
                &self.rules,
                self.stock_ids,
                &self.state,
                actor,
                |cid, opening| cities.push((cid, opening)),
            );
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
                let income = if world
                    .state()
                    .players()
                    .get(actor)
                    .unwrap()
                    .anarchy
                    .is_some()
                {
                    0
                } else {
                    i64::from(total.gold)
                        + diplomacy::congress::emergency::hostile::envoy_gold(world.state(), actor)
                };
                let net_gold = income - losses - maintenance;
                economy::treasury::settle(
                    &self.rules,
                    &mut world,
                    actor,
                    net_gold,
                    unit_disc,
                    events,
                );
            }

            // 3. Culture (Civics).
            let completed_civic = {
                let mut world = self.state.world_mut(&mut self.deltas);
                let first_era_turn = world.state().turn() == world.state().era_start_turn();
                if let Some(mut p) = world.player_mut(actor)
                    && (p.current_civic.is_none()
                        || first_era_turn && p.ages.age != c6_rules::Age::Normal)
                {
                    p.set_policy_unlocked_this_turn(true);
                }
                // DoCulture restores the government before culture and faith.
                // Tax and research have already settled without their yields.
                let yields = if progression::government::restore(&self.rules, &mut world, actor) {
                    cities.clear();
                    economy::treasury::budget(
                        &self.rules,
                        self.stock_ids,
                        world.state(),
                        actor,
                        |city, opening| cities.push((city, opening)),
                    )
                    .total
                } else {
                    total
                };
                let completed =
                    progression::credit_culture(&self.rules, &mut world, actor, yields.culture);
                if let Some(mut p) = world.player_mut(actor) {
                    p.set_faith(p.faith.saturating_add(yields.faith.max(0) as i64));
                }
                if completed.is_none()
                    && world
                        .state()
                        .players()
                        .get(actor)
                        .unwrap()
                        .active_policies
                        .iter()
                        .any(|&c| self.rules.policy(c).requires_available_person.is_some())
                {
                    progression::expire_policies(&self.rules, &mut world, actor);
                }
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
                economy::allocate_luxuries(&self.rules, &mut world, actor);
            }
            // Player Stats advances the expedition after passive conversions
            // and before the individual cities process their opening turns.
            self.publish_claim(events);
            progression::space::advance(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                events,
            );
            self.publish_claim(events);
            let mut world = self.state.world_mut(&mut self.deltas);
            progression::activate_era(&self.rules, &mut world, actor);
            self.runtime.sync_spatial(&self.state, &mut self.deltas);

            // 5. Settle production, growth, borders, loyalty and citizen assignments.
            let mut rebellions = Vec::new();
            for (cid, _) in cities.drain(..) {
                // Cities see redistributed luxuries and earlier cities' completions.
                let yields = |s: &c6_state::GameState| {
                    economy::opening_yields(&mut modifiers::YieldBatch::new(&self.rules, s), cid)
                };
                let changes = |c: &c6_state::City| {
                    (c.population, c.territory.len(), c.worked_plots.is_empty())
                };
                let opening = yields(&self.state);
                let before = self.state.cities().get(cid).map(changes);
                let completed = {
                    let mut world = self.state.world_mut(&mut self.deltas);
                    economy::settle_opening(&self.rules, &mut world, &self.runtime, cid, opening)
                };
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
                if let Some(item) = completed {
                    events.push(GameEvent::ProductionCompleted { city: cid, item });
                }
                let mut world = self.state.world_mut(&mut self.deltas);
                let yields = if completed.is_some()
                    || before != world.state().cities().get(cid).map(changes)
                {
                    yields(world.state())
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
                if let Some(new_owner) =
                    lifecycle::ownership::rebel(&self.rules, &mut world, cid, target)
                {
                    events.push(GameEvent::CityRebelled {
                        city: cid,
                        previous_owner: actor,
                        new_owner,
                    });
                    self.runtime.sync_spatial(&self.state, &mut self.deltas);
                }
            }
            self.runtime.scratch.opening = cities;
            if player_kind == PlayerKind::FreeCities {
                lifecycle::free_cities::activate(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    &self.runtime,
                    actor,
                );
                self.runtime.sync_spatial(&self.state, &mut self.deltas);
            }
        } else {
            crate::world::barbarians::activate(
                &self.rules,
                self.stock_ids,
                &mut self.state,
                &mut self.deltas,
                &mut self.runtime,
                actor,
                events,
            );
        }

        // 6. Units readiness restore.
        let units: Vec<UnitId> = self
            .state
            .players()
            .get(actor)
            .map(|p| p.units.clone())
            .unwrap_or_default();
        if units
            .iter()
            .any(|id| self.state.units().get(*id).is_some_and(Unit::is_on_alert))
        {
            // City production and territorial changes precede TurnStartCheck.
            self.resolve_arrivals();
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            self.publish_sight();
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
        }
        let human = self
            .state
            .players()
            .get(actor)
            .is_some_and(|p| p.human_difficulty.is_some());
        for uid in &units {
            let wake_alert = self.state.units().get(*uid).is_some_and(|u| {
                u.is_on_alert()
                    && movement::orders::enemy_in_sight(&self.rules, &self.state, &self.runtime, u)
            });
            let stop_healing = self.state.units().get(*uid).is_some_and(|u| {
                matches!(
                    u.standing_order,
                    StandingOrder::HeldHeal
                        | StandingOrder::FortifyUntilHealed
                        | StandingOrder::HeldRestRepair
                        | StandingOrder::RestRepair
                ) && (u.hp >= Unit::MAX_HP
                    || movement::orders::healing_blocked(&self.rules, &self.state, u))
            });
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
                u.movement = max_mp;
                u.movement_start = max_mp;
                u.exit_cost = MovementPoints::ZERO;
                u.has_moved = false;
                u.attacks_remaining = attacks;
                u.acted_this_turn = false;
                match u.standing_order {
                    StandingOrder::Alert
                    | StandingOrder::HeldAlert
                    | StandingOrder::AlertSentry => {
                        if wake_alert {
                            u.standing_order = StandingOrder::None;
                        } else {
                            movement::orders::alert(&self.rules, u);
                        }
                    }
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
                        }
                    }
                    StandingOrder::Skip if human || u.fortified_turns == 0 => {
                        u.standing_order = StandingOrder::None
                    }
                    StandingOrder::HeldRestRepair | StandingOrder::RestRepair => {
                        // Unlike Heal, RestRepair is still queued after damage
                        // reaches zero. Only the next TurnStartCheck wakes it.
                        if stop_healing {
                            u.standing_order = StandingOrder::None;
                        } else {
                            movement::orders::rest_repair(u);
                        }
                    }
                    StandingOrder::HeldHeal | StandingOrder::FortifyUntilHealed => {
                        if stop_healing {
                            u.standing_order = StandingOrder::None;
                        } else {
                            movement::orders::heal(u);
                        }
                    }
                    StandingOrder::HeldFortify | StandingOrder::Fortify
                        if u.has_pending_operation() =>
                    {
                        movement::orders::fortify(u)
                    }
                    _ => {}
                }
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

        if player_kind != PlayerKind::Barbarian {
            economy::trade::refresh_itineraries(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
            );
        }
        if human {
            self.resolve_arrivals();
            self.runtime.sync_spatial(&self.state, &mut self.deltas);
            self.publish_sight();
            self.state
                .world_mut(&mut self.deltas)
                .collect_exploration_regions(actor);
        }
        // Continue the active player's queued movement operations.
        for uid in units {
            match self.state.units().get(uid).map(|u| u.standing_order) {
                Some(StandingOrder::MoveTo { .. }) => {
                    self.advance_unit_move_to(actor, uid, true, events)
                }
                Some(StandingOrder::AutomateExploration) => {
                    self.advance_exploration(actor, uid, events)
                }
                _ => {}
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
