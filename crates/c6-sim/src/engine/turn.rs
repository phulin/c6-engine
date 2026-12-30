//! Activation, queued movement, reconciliation and round boundaries.

pub(super) mod income;
mod roster;
mod round;
mod units;
use super::{GameEvent, Simulator};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::{diplomacy, economy, lifecycle, modifiers, progression, visibility};
use c6_core::{BitMask64, EntityId, PlayerId};
use c6_state::{DirtyMask, Phase, PlayerKind, StandingOrder, Unit};

fn report_expiring_dedications(state: &c6_state::GameState, events: &mut Vec<GameEvent>) {
    for (player, p) in state.players().iter() {
        if p.alive && p.kind == PlayerKind::Major {
            for dedication in p.ages.dedications.iter() {
                events.push(GameEvent::DedicationEnded { player, dedication });
            }
        }
    }
}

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
        // Generation records contacts but does not open diplomacy sessions.
        self.state
            .world_mut(&mut self.deltas)
            .close_first_meetings(|_| true);
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);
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
                        c6_state::Delta::VillageReward(reward) => {
                            Some(GameEvent::VillageReward(reward))
                        }
                        c6_state::Delta::VillageClaimed { player, plot } => {
                            Some(GameEvent::VillageClaimed { player, plot })
                        }
                        _ => None,
                    }),
            );
        }
        // 1. Sync spatial index from command deltas.
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);

        // 2. City and Settler losses run callbacks during destruction.
        // Reconcile raw state changes and publish each elimination once.
        let defeated =
            lifecycle::reconcile_defeats(&self.rules, &mut self.state.world_mut(&mut self.deltas));
        let mut eliminated = false;
        for delta in self.deltas.entries() {
            if let c6_state::Delta::PlayerEliminated { player } = *delta {
                eliminated = true;
                events.push(GameEvent::PlayerEliminated { player });
            }
        }
        self.align_minor_changes(0, eliminated, events);
        let lost_major = defeated.iter().any(|&pid| {
            self.state
                .players()
                .get(pid)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        });

        if !self.state.diplomacy().levies().is_empty() {
            let mut world = self.state.world_mut(&mut self.deltas);
            crate::diplomacy::levy::settle_with_rules(&self.rules, &mut world);
        }

        // Construction, repair, ownership and suzerainty changes can all
        // satisfy the same requirement, including on the first loaded action.
        if !self.reconciled || self.deltas.dirty().has(DirtyMask::AMENITIES) {
            diplomacy::influence::nalanda(&self.rules, &mut self.state.world_mut(&mut self.deltas));
        }
        // 3. Check for supply changes before redistributing luxuries.
        if self.deltas.dirty().has(DirtyMask::AMENITIES) {
            let mut world = self.state.world_mut(&mut self.deltas);
            economy::reconcile_resource_changes(&self.rules, &mut world);
        }

        // 4. Resolve arrival effects and sync new moves and removals.
        self.resolve_arrivals();
        self.runtime
            .sync_spatial(&self.rules, &self.state, &mut self.deltas);

        self.publish_contact_effects(events);
        self.state
            .world_mut(&mut self.deltas)
            .invalidate_waypoints();
        if self
            .deltas
            .entries()
            .iter()
            .any(|d| matches!(d, c6_state::Delta::DiplomacyChanged { .. }))
        {
            diplomacy::borders::treaties(&mut self.state.world_mut(&mut self.deltas), events);
        }
        self.reconciled = self.state.pending_capture().is_none();

        income::report_city_changes(&self.deltas, events);
        income::report_progress(&mut self.state.world_mut(&mut self.deltas), events);
        // 6. Victory check.
        if let Some(v) = lifecycle::action_victory(&self.state, lost_major) {
            if self.state.pending_capture().is_some() {
                self.state.world_mut(&mut self.deltas).claim_victory(v);
            } else {
                self.declare_victory(v, events);
            }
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

    /// A discovery can finish an envoy quest (including Writing on
    /// first contact). Resolve the resulting wars, levies and imports
    /// before returning control or crossing the world era boundary.
    pub(super) fn publish_contact_effects(&mut self, events: &mut Vec<GameEvent>) {
        loop {
            let since = self.deltas.entries().len();
            self.publish_sight();
            self.runtime
                .sync_spatial(&self.rules, &self.state, &mut self.deltas);
            if !self.align_minor_changes(since, false, events) {
                break;
            }
            economy::reconcile_resource_changes(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
            );
            self.resolve_arrivals();
            self.runtime
                .sync_spatial(&self.rules, &self.state, &mut self.deltas);
        }
    }

    fn align_minor_changes(
        &mut self,
        since: usize,
        eliminated: bool,
        events: &mut Vec<GameEvent>,
    ) -> bool {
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
        if eliminated || self.deltas.entries()[since..].iter().any(minor_diplomacy) {
            diplomacy::war::align_minors(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                events,
            );
            return true;
        }
        false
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
        if world.state().world_era() == c6_rules::Era::Future {
            report_expiring_dedications(world.state(), events);
            progression::ages::on_victory(&self.rules, &mut world);
        }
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
            crate::movement::zoc::release_after_removal(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                &self.runtime,
            );
            let (dirty, memory) =
                self.runtime
                    .sight_updates_with_rules(&self.rules, &self.state, &self.deltas);
            if dirty.is_empty() && memory.is_empty() {
                self.deltas.mark_sight_published();
                break;
            }
            touched.0 |= dirty.0 | memory.0;
            let before = self.verify_runtime.then(|| {
                dirty
                    .iter_ones()
                    .filter_map(|i| {
                        let id = PlayerId::from_index(i);
                        self.state
                            .players()
                            .get(id)
                            .map(|p| (id, p.visible.clone()))
                    })
                    .collect::<Vec<_>>()
            });
            let end = self.deltas.entries().len();
            let start = end - self.deltas.pending_sight().len();
            self.publish_sight_batch(dirty, memory);
            if let Some(before) = before {
                visibility::verify_territory_contacts(
                    &self.state,
                    &before,
                    &self.deltas.entries()[start..end],
                );
            }
        }
        if self.verify_runtime && !touched.is_empty() {
            visibility::verify_sight(&self.rules, &self.state, &self.runtime, touched);
        }
    }

    fn publish_sight_batch(&mut self, dirty_vis: BitMask64, memory: BitMask64) {
        let retained =
            visibility::units::geometry::detached_detection(&self.rules, &self.state, &self.deltas);
        let incremental = retained.is_empty()
            && !dirty_vis.is_empty()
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
        let ordered = !dirty_vis.is_empty()
            && visibility::units::stage(
                &self.rules,
                &self.state,
                &mut self.runtime,
                &self.deltas,
                incremental,
                &retained,
            );
        if !incremental
            && let Some(records) = visibility::units::geometry::retain(
                &self.rules,
                &self.state,
                self.deltas.pending_sight(),
            )
        {
            self.state
                .world_mut(&mut self.deltas)
                .replace_placed_sight(records);
        }
        // A destroyed detector loses its inner ring only. Include the
        // detached outer counts in the final roster before rewinding.
        if !retained.is_empty() {
            self.state.world_mut(&mut self.deltas).retain_detection(
                &retained
                    .iter()
                    .map(|&(_, owner, plot)| (owner, plot))
                    .collect::<Vec<_>>(),
            );
        }
        if ordered && !incremental {
            rescan.0 |=
                visibility::units::rewind(&self.rules, &self.state, &mut self.runtime, dirty_vis).0;
        }
        // Consume only the input batch. The callbacks below append their own deltas.
        self.deltas.mark_sight_published();
        let mut world = self.state.world_mut(&mut self.deltas);
        if incremental || ordered {
            visibility::units::publish(&self.rules, &mut world, &mut self.runtime, dirty_vis);
        }
        if !incremental && !dirty_vis.is_empty() {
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

    // Cities::CheckUnhandledCityDecisions runs after diplomacy and before
    // resource trimming. Only a human's unhandled decisions issue Keep.
    // A computer clears the flags without a disposition or its rewards.
    fn finish_accessions(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        while let Some(pending) = self.state.pending_capture() {
            let city = pending.city;
            let Some(c) = self.state.cities().get(city) else {
                break;
            };
            if c.owner != actor
                || (c.identity.rebelled_from.is_none() && c.identity.gifted_from.is_none())
            {
                break;
            }
            let mut w = self.state.world_mut(&mut self.deltas);
            if w.state()
                .players()
                .get(actor)
                .unwrap()
                .human_difficulty
                .is_some()
            {
                let disposition = crate::CaptureDisposition::Keep;
                lifecycle::ownership::resolve(&self.rules, &mut w, city, disposition);
                events.push(GameEvent::CaptureResolved {
                    city,
                    disposition,
                    owner: Some(actor),
                });
            } else {
                w.edit_city(city, |c| {
                    c.identity.rebelled_from = None;
                    c.identity.gifted_from = None;
                });
                w.set_pending_capture(None);
                lifecycle::ownership::queue_accession(&mut w, actor);
            }
        }
    }

    // Windows can save after the outgoing player's intelligence update
    // but before the next player activates (Standard seed 45, event 44426).
    pub(super) fn finish_orders_and_contacts(
        &mut self,
        actor: PlayerId,
        events: &mut Vec<GameEvent>,
    ) {
        self.finish_unit_orders(actor, events);
        self.survey_armies(actor, false);
        diplomacy::intelligence::deactivate(
            &self.rules,
            &mut self.state.world_mut(&mut self.deltas),
            actor,
        );
    }

    /// End this seat's activation. Recovery waits for the last seat.
    pub(super) fn finish_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        #[cfg(feature = "native-replay")]
        let finished = self.finished_orders.take() == Some(actor);
        #[cfg(not(feature = "native-replay"))]
        let finished = false;
        if !finished {
            self.finish_orders_and_contacts(actor, events);
        }
        self.finish_accessions(actor, events);
        economy::stockpile::trim(
            &self.rules,
            &mut self.state.world_mut(&mut self.deltas),
            actor,
        );
        self.state.world_mut(&mut self.deltas).clear_contacts(actor);
        if self
            .state
            .players()
            .get(actor)
            .is_some_and(|p| !p.training_reports.is_empty() || !p.research_reports.is_empty())
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            let mut p = world.player_mut(actor).unwrap();
            p.training_reports_mut().clear();
            p.clear_research_reports();
        }
        self.settle_after_action(events);
        if self.state.phase() == Phase::Finished {
            return;
        }

        self.advance_roster(actor, events);
    }

    /// Game::Processor ends the outgoing turn once, in player ID order.
    /// An attack by a later seat therefore precedes the defender's healing.
    fn finish_world_turn(&mut self, events: &mut Vec<GameEvent>) {
        for actor in roster::order(&self.state) {
            if !self.state.players().get(actor).is_some_and(|p| p.alive) {
                continue;
            }
            self.finish_unit_turn(actor);
            self.heal_cities(actor);
            // DoCulture resets the review target on activation. Only the
            // civic-completed flag expires here, after the city pass.
            if self
                .state
                .players()
                .get(actor)
                .unwrap()
                .policy_unlocked_this_turn
            {
                self.state
                    .world_mut(&mut self.deltas)
                    .player_mut(actor)
                    .unwrap()
                    .set_policy_unlocked_this_turn(false);
            }
        }
        crate::world::barbarians::reprisals(
            &self.rules,
            &mut self.state,
            &mut self.deltas,
            &mut self.runtime,
        );
        self.settle_after_action(events);
    }

    // Spies share the local unit cursor. Radiation kills during this sweep
    // reserve the departed slot until the next sweep, just like field units.
    fn finish_spy_health(&mut self, actor: PlayerId, index: usize) {
        let s = &self.state;
        let spy = s.players().get(actor).unwrap().espionage.spies[index].unwrap();
        if spy.damage == 0 && !s.has_fallout() {
            return;
        }
        let Some(plot) = spy
            .station
            .and_then(|post| crate::espionage::post_plot(&self.rules, s, post))
        else {
            return;
        };
        let damage = if s.fallout(plot) > 0 {
            spy.damage + crate::combat::weapons::fallout_damage(self.rules.unit(self.stock_ids.spy))
        } else if spy.damage > 0 {
            let mut unit =
                crate::world::fresh_unit(&self.rules, s, actor, self.stock_ids.spy, plot, None);
            unit.hp -= spy.damage;
            unit.promotions = spy.promotions;
            spy.damage
                - super::healing::rate(&self.rules, s, &self.runtime, &unit).clamp(0, spy.damage)
        } else {
            return;
        };
        if damage != spy.damage {
            self.state
                .world_mut(&mut self.deltas)
                .edit_spies(actor, |roster| {
                    if damage >= Unit::MAX_HP {
                        roster[index] = None;
                    } else {
                        roster[index].as_mut().unwrap().damage = damage;
                    }
                });
        }
    }

    fn finish_unit_turn(&mut self, actor: PlayerId) {
        let player = self.state.players().get(actor).unwrap();
        let human = player.human_difficulty.is_some();
        let barbarian = player.kind == PlayerKind::Barbarian;
        let mut pass = player.unit_turn_end();
        while let Some(member) = pass.next_instance(&self.state) {
            if barbarian {
                continue;
            }
            let uid = match member {
                c6_state::UnitInstance::Unit(id) => id,
                c6_state::UnitInstance::Spy(index) => {
                    self.finish_spy_health(actor, usize::from(index));
                    continue;
                }
            };
            // DoEndTurn wakes HOLD even if the unit did not heal. Preserve
            // the queued operation behind a held move, fortify or repair.
            // Windows Standard 27187 wakes the warrior. The following
            // activation (28088) still has Fortify at the front of the queue.
            let Some(u) = self.state.units().get(uid) else {
                continue;
            };
            let next = match u.standing_order {
                // A guard that already earned defense keeps HOLD just
                // like a fortified unit that skips (Standard 74846/77877).
                StandingOrder::HeldFortify if human || u.fortified_turns == 0 => {
                    Some(StandingOrder::QueuedFortify)
                }
                // A builder completing the Great Wall also receives
                // fortification before its move is held (Standard 44, 226549).
                StandingOrder::HeldMoveTo {
                    destination,
                    allow_attack,
                } if human || u.fortified_turns == 0 => Some(StandingOrder::QueuedMoveTo {
                    destination,
                    allow_attack,
                }),
                StandingOrder::Skip if human || u.fortified_turns == 0 => Some(StandingOrder::None),
                _ => None,
            };
            if let Some(order) = next {
                self.state
                    .world_mut(&mut self.deltas)
                    .edit_unit(uid, |u| u.standing_order = order);
            }
            let Some(u) = self.state.units().get(uid) else {
                continue;
            };
            if self.state.has_fallout()
                && self
                    .state
                    .fallout(crate::combat::air::position(&self.rules, &self.state, u))
                    > 0
            {
                crate::combat::weapons::expose(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    uid,
                );
                self.runtime
                    .sync_spatial(&self.rules, &self.state, &mut self.deltas);
                continue;
            }
            let heal = super::healing::recovery(&self.rules, &self.state, &self.runtime, u);
            if heal > 0 {
                let mut world = self.state.world_mut(&mut self.deltas);
                world.edit_unit(uid, |u| {
                    u.hp += heal;
                });
            }
        }

        self.state
            .world_mut(&mut self.deltas)
            .finish_unit_turn(pass);
    }

    fn heal_cities(&mut self, actor: PlayerId) {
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
        for city in self
            .state
            .players()
            .get(actor)
            .unwrap()
            .cities_in_slot_order()
        {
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

    // The opening AI edit belongs to a civic unlock. A legal paid edit
    // earlier in the turn would spend gold and change city yields too soon.
    #[cfg(feature = "native-replay")]
    fn apply_opening_policies(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) -> bool {
        let mut applied = false;
        while let Some((seat, policies)) = self.opening_policies.front()
            && *seat == actor
            && let Some(player) = self.state.players().get(actor)
            && player.policy_unlocked_this_turn
            && let Ok(order) = policies.resolve(&self.rules, &self.state, player)
            && let Ok(plan) = self.prepare_progression(actor, &order, player)
        {
            self.opening_policies.pop_front();
            self.apply_progression(actor, plan, events);
            applied = true;
        }
        applied
    }

    /// Player::TurnManager runs empire income, player components, each city,
    /// pending loyalty transfers, resource maintenance and finally unit operations.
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
            let mut world = self.state.world_mut(&mut self.deltas);
            diplomacy::borders::start(&self.rules, &mut world, actor, events);
            diplomacy::agendas::districts::start(&self.rules, &mut world, actor);
            diplomacy::agendas::environment::start(&self.rules, &mut world, actor);
            diplomacy::agendas::strength::start(&self.rules, &mut world, actor);
            diplomacy::opinion::start(&mut world, actor);
        }
        diplomacy::congress::emergency::review(&mut self.state.world_mut(&mut self.deltas), actor);
        // XP2 publishes the turn-start signal before freezing the score or
        // applying income. Finish the activation so extended play can resume.
        if self.state.victory().is_none()
            && self.state.reached_turn_limit()
            && !self.state.victory_options().score
        {
            let mut world = self.state.world_mut(&mut self.deltas);
            world.set_phase(Phase::Finished);
            lifecycle::defeats(&self.rules, &mut world, true);
            self.settle_after_action(events);
            events.push(GameEvent::TimeDefeat {
                turn: self.state.turn(),
            });
            return;
        }
        if let Some(result) = lifecycle::activation_victory(&self.rules, &self.state, actor) {
            self.declare_victory(result, events);
        }
        // TurnManager freezes every seat, including minors and barbarians.
        {
            let turn = self.state.turn();
            let score = lifecycle::victory_score(&self.rules, &self.state, actor);
            self.state
                .world_mut(&mut self.deltas)
                .player_mut(actor)
                .unwrap()
                .save_score(turn, score);
        }
        if player_kind != PlayerKind::Barbarian {
            {
                let mut world = self.state.world_mut(&mut self.deltas);
                diplomacy::levy::settle_with_rules(&self.rules, &mut world);
                diplomacy::statements::settle(&mut world, actor, events);
            }
            let mut cities = std::mem::take(&mut self.runtime.scratch.opening);
            let opening = income::opening_before_faith(
                &self.rules,
                self.stock_ids,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                &mut cities,
                events,
                income::Scope::Live,
            );

            // XP2 grants the civic's policy change after tax and culture,
            // before Religion samples the capital's God King yield.
            let faith = opening.gross.faith;
            #[cfg(feature = "native-replay")]
            let faith = if self.apply_opening_policies(actor, events) {
                economy::treasury::budget(
                    &self.rules,
                    self.stock_ids,
                    &self.state,
                    actor,
                    |_, _| {},
                )
                .total
                .faith
            } else {
                faith
            };
            income::credit_faith(&mut self.state.world_mut(&mut self.deltas), actor, faith);

            let extracted = self.activate_components(actor, events);
            income::report_progress(&mut self.state.world_mut(&mut self.deltas), events);
            crate::combat::history::snapshot(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
            );
            // Trade activation precedes city production and unit operations.
            // A trader completed or returned this turn misses this refresh.
            economy::trade::refresh_itineraries(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
            );
            // Stats samples after trade. Opening civic awards already count
            // for Nobel Peace, while city projects enter the next interval.
            if player_kind == PlayerKind::Major
                && self.state.players().get(actor).is_some_and(|p| {
                    p.favor_at_activation != p.diplomatic_favor || p.new_favor != 0
                })
            {
                let mut w = self.state.world_mut(&mut self.deltas);
                w.player_mut(actor).unwrap().record_favor_at_activation();
            }
            diplomacy::agendas::stats(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
            );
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
            // Rebase and capture improvements after era changes, before cities.
            crate::combat::air::opening(&self.rules, &mut world, actor);
            self.runtime
                .sync_spatial(&self.rules, &self.state, &mut self.deltas);

            // 5. Settle production, growth, borders, loyalty and citizen assignments.
            let mut rebellions = Vec::new();
            for (cid, _) in cities.drain(..) {
                // Cities see redistributed luxuries and earlier cities' completions.
                let opening = economy::opening_yields(
                    &mut modifiers::YieldBatch::new(&self.rules, &self.state),
                    cid,
                );
                let Some(mut step) = economy::settle_opening(
                    &self.rules,
                    &mut self.state.world_mut(&mut self.deltas),
                    &self.runtime,
                    cid,
                    opening,
                ) else {
                    continue;
                };
                self.runtime
                    .sync_spatial(&self.rules, &self.state, &mut self.deltas);
                events.extend(step.receipt.take());
                if let Some(item) = step.completed {
                    events.push(GameEvent::ProductionCompleted { city: cid, item });
                    self.publish_unit_arrivals();
                }
                // Both production (Standard 45, 152382) and population
                // growth (Standard 46, 251221) can inspire a civic. Apply
                // its policy change before the next city takes its turn.
                let refresh = step.completed.is_some();
                #[cfg(feature = "native-replay")]
                let refresh = self.apply_opening_policies(actor, events) || refresh;
                if refresh {
                    // Arrivals and policy changes can affect loyalty.
                    step.output = economy::opening_yields(
                        &mut modifiers::YieldBatch::new(&self.rules, &self.state),
                        cid,
                    );
                }
                let mut world = self.state.world_mut(&mut self.deltas);
                income::report_progress(&mut world, events);
                if let Some(target) =
                    economy::finish_city(&self.rules, &mut world, &self.runtime, cid, step.output)
                {
                    rebellions.push((cid, target));
                }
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
                    self.runtime
                        .sync_spatial(&self.rules, &self.state, &mut self.deltas);
                }
            }
            // XP2 dispatches plants after production and ownership transfers.
            let mut shortages = Vec::new();
            economy::power::dispatch_with_notices(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                Some(extracted),
                |event| shortages.push(event),
            );
            // Plant payments precede the end-of-dispatch shortage scan.
            income::report_progress(&mut self.state.world_mut(&mut self.deltas), events);
            events.extend(shortages);
            economy::stockpile::check_notifications(
                &self.rules,
                self.state.players().get(actor).unwrap(),
                events,
            );
            economy::trade::check_capacity_notification(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
                events,
            );
            self.runtime.scratch.opening = cities;
        } else {
            crate::world::barbarians::activate_research(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                actor,
            );
            if self.awaiting_barbarian_research(actor) {
                self.settle_after_action(events);
                return;
            }
        }
        self.continue_activation(actor, events);
    }

    pub(super) fn continue_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        let player_kind = self.state.players().get(actor).unwrap().kind;
        // Unit readiness precedes the AI controller activation. Restoring
        // new outpost recruits here would give them a second movement budget.
        self.activate_units(actor, events);
        // Free Cities' priority-four controller recruits after RestoreMovement.
        // Only defenders present at the start receive healing eligibility.
        if player_kind == PlayerKind::FreeCities {
            lifecycle::free_cities::activate(
                &self.rules,
                &mut self.state.world_mut(&mut self.deltas),
                &self.runtime,
                actor,
            );
            self.publish_unit_arrivals();
        } else if player_kind == PlayerKind::Barbarian {
            crate::world::barbarians::activate(
                &self.rules,
                self.stock_ids,
                &mut self.state,
                &mut self.deltas,
                &mut self.runtime,
                actor,
                events,
            );
            self.publish_unit_arrivals();
        }

        let human = self
            .state
            .players()
            .get(actor)
            .unwrap()
            .human_difficulty
            .is_some();

        if human || player_kind == PlayerKind::Barbarian {
            self.resolve_arrivals();
            self.runtime
                .sync_spatial(&self.rules, &self.state, &mut self.deltas);
            self.publish_sight();
            self.state
                .world_mut(&mut self.deltas)
                .collect_exploration_regions(actor);
        }
        // XP2 plans civilian moves with danger as assessed before the
        // tactical attacks. China kills a warrior at 81026 but still
        // avoids his reach at 81086 (Standard).
        // The same snapshot includes ranged exposure. Standard 43 kills
        // a horse archer at 132408 but the settler still avoids its fire
        // at 132478.
        // City-states also keep this snapshot. In Standard 45, 253132,
        // an archer reveals a scout after activation. The builder at
        // 253153 still walks into its reach.
        #[cfg(feature = "native-replay")]
        if self.external_ai {
            self.initial_danger = matches!(player_kind, PlayerKind::Major | PlayerKind::CityState)
                .then(|| {
                    let mut q = crate::movement::SpatialQueries::new(
                        &self.rules,
                        &self.state,
                        &self.runtime,
                        actor,
                    );
                    (actor, q.civilian_danger())
                });
        }
        self.resume_orders(actor, events);

        lifecycle::ownership::queue_accession(&mut self.state.world_mut(&mut self.deltas), actor);
        self.settle_after_action(events);
        crate::combat::history::survey(
            &self.rules,
            &mut self.state.world_mut(&mut self.deltas),
            actor,
        );
        self.survey_armies(actor, true);
    }
}

#[test]
fn flood_protection_on_the_era_boundary_counts_before_expiration_and_congress() {
    use c6_rules::{Age, Dedication, Era, Leader};
    use progression::ages::{self, Moment};
    let mut sim = Simulator::new_stock_with_leaders(
        Default::default(),
        &[Leader::Trajan, Leader::QinShiHuang],
    );
    let player = PlayerId::new(0);
    let mut w = sim.state.world_mut(&mut sim.deltas);
    w.set_turn(61);
    w.set_world_era(Era::Classical);
    let dedication = Dedication::FreeInquiry;
    w.edit_age(player, |p| {
        p.age = Age::Dark;
        p.dedications.insert(dedication as usize);
        p.era_start_shift = 0;
        p.age_threshold_adjustment = -5;
        p.era_score = 22;
    });
    w.schedule_era_transition(121);
    w.set_turn(121);
    for _ in 0..2 {
        ages::record(
            &mut w,
            player,
            Moment::First(c6_state::MomentKey::RiverFloodPrevented),
        );
    }
    let mut events = vec![];
    sim.settle_round_boundary(&mut events);
    assert_eq!(
        events[..3],
        [
            GameEvent::EraScoreAwarded {
                player,
                points: 1,
                total: 23,
                dedication: None
            },
            GameEvent::DedicationEnded { player, dedication },
            GameEvent::AgeStarted {
                player,
                age: Age::Heroic,
                era: Era::Medieval
            },
        ]
    );
    assert_eq!(
        sim.state
            .players()
            .get(player)
            .unwrap()
            .ages
            .era_start_score,
        23
    );
    assert!(events[3..].contains(&GameEvent::CongressOpened));
}
