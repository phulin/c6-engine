//! Activation, queued movement, reconciliation and round boundaries.

pub(super) mod income;
mod roster;
mod round;
mod units;
use super::{GameEvent, Simulator};
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{Phase, PlayerKind, StandingOrder, Unit};
use crate::{diplomacy, economy, lifecycle, modifiers, progression, visibility};
use c6_core::{BitMask64, EntityId, PlayerId};

fn report_expiring_dedications(state: &crate::state::GameState, events: &mut Vec<GameEvent>) {
    for (player, p) in state.players().iter() {
        if p.alive && p.kind == PlayerKind::Major {
            for dedication in p.ages.dedications.iter() {
                events.push(GameEvent::DedicationEnded { player, dedication });
            }
        }
    }
}

pub(super) fn align_minors(
    r: &c6_rules::CompiledRules,
    w: &mut crate::WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    let touched = w.runtime().output.diplomacy;
    if touched.iter_ones().any(|i| {
        w.state()
            .players()
            .get(PlayerId::from_index(i))
            .is_some_and(|p| p.kind == PlayerKind::CityState)
    }) {
        diplomacy::war::align_minors(r, w, events);
    }
}

fn declare_pending_victory(
    r: &c6_rules::CompiledRules,
    w: &mut crate::WorldMut<'_>,
    events: &mut Vec<GameEvent>,
) {
    if w.state().pending_capture().is_none()
        && let Some(v) = w.state().pending_victory()
    {
        declare_victory(r, w, v, events);
    }
}

fn declare_victory(
    r: &c6_rules::CompiledRules,
    w: &mut crate::WorldMut<'_>,
    v: crate::state::Victory,
    events: &mut Vec<GameEvent>,
) {
    if w.state().world_era() == c6_rules::Era::Future {
        report_expiring_dedications(w.state(), events);
        progression::ages::on_victory(r, w);
    }
    w.set_victory(v);
    events.push(GameEvent::VictoryAchieved {
        winner: v.winner,
        kind: v.kind,
        turn: v.turn,
    });
}

impl Simulator {
    /// Initial sight and first player's activation.
    pub(super) fn initialize_match(&mut self) {
        self.runtime.output.clear();
        self.initial_arrivals();

        let mut world = self.state.world_with_rules(&self.rules, &mut self.runtime);
        visibility::refresh_all(&self.rules, &mut world);

        // Generation records contacts but does not open diplomacy sessions.
        world.close_first_meetings(|_| true);

        self.runtime.output.clear();

        let first = self.state.active_player();
        let mut events = Vec::new();
        crate::climate::advance(
            &self.rules,
            &mut self.state.world_with_rules(&self.rules, &mut self.runtime),
            &mut events,
        );
        self.begin_activation(first, &mut events);
    }

    /// Settle command-level consequences and collect player-facing reports.
    pub(super) fn finish_action(&mut self, events: &mut Vec<GameEvent>) {
        events.extend(self.runtime.output.reports.sites.iter().filter_map(
            |&report| match report {
                crate::state::Report::CampCleared { player, plot } => {
                    Some(GameEvent::CampCleared { player, plot })
                }
                crate::state::Report::MeteorClaimed { player, plot } => {
                    Some(GameEvent::MeteorClaimed { player, plot })
                }
                crate::state::Report::VillageReward(reward) => {
                    Some(GameEvent::VillageReward(reward))
                }
                crate::state::Report::VillageClaimed { player, plot } => {
                    Some(GameEvent::VillageClaimed { player, plot })
                }
                _ => None,
            },
        ));

        let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
        // City and Settler losses run callbacks during destruction.
        // Reconcile raw state changes and report each elimination once.
        let defeated = lifecycle::reconcile_defeats(&self.rules, &mut w);
        let eliminated = !w.runtime().output.reports.eliminated.is_empty();
        for &player in &w.runtime().output.reports.eliminated {
            events.push(GameEvent::PlayerEliminated { player });
        }
        let treaties = !w.runtime().output.diplomacy.is_empty();
        if eliminated {
            diplomacy::war::align_minors(&self.rules, &mut w, events);
        } else {
            align_minors(&self.rules, &mut w, events);
        }
        let lost_major = defeated.iter().any(|&pid| {
            w.state()
                .players()
                .get(pid)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        });

        if !w.state().diplomacy().levies().is_empty() {
            crate::diplomacy::levy::settle_with_rules(&self.rules, &mut w);
        }

        // Construction, repair, ownership and suzerainty changes can all
        // satisfy the same requirement, including on the first loaded action.
        if !self.reconciled
            || w.runtime().output.supply_changed
            || w.runtime().output.roster_changed
        {
            diplomacy::influence::nalanda(&self.rules, &mut w);
        }
        // Nalanda can grant a technology and reveal a resource.
        if w.runtime().output.supply_changed || w.runtime().output.roster_changed {
            economy::reconcile_resource_changes(&self.rules, &mut w);
        }

        if treaties || !w.runtime().output.diplomacy.is_empty() {
            diplomacy::borders::treaties(&mut w, events);
        }
        self.reconciled = w.state().pending_capture().is_none();

        income::report_city_changes(&w.runtime().output.reports.cities, events);
        income::report_progress(&mut w, events);
        // Victory check.
        if let Some(v) = lifecycle::action_victory(w.state(), lost_major) {
            if w.state().pending_capture().is_some() {
                w.claim_victory(v);
            } else {
                declare_victory(&self.rules, &mut w, v, events);
            }
        } else if w.state().starting_majors() > 0
            && !w
                .state()
                .players()
                .iter()
                .any(|(_, p)| p.alive && p.kind == PlayerKind::Major)
        {
            w.set_phase(Phase::Finished);
        }

        if self.verify_runtime {
            visibility::verify_sight(
                &self.rules,
                &self.state,
                &self.runtime,
                BitMask64(!self.runtime.cold.0),
            );
            self.runtime
                .verify_matches_rebuild(&self.state)
                .and_then(|()| self.runtime.verify_navigation(&self.rules, &self.state))
                .expect("SimRuntime spatial index drifted from authoritative GameState");
        }
        self.runtime.output.clear();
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
            let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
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
            &mut self.state.world_with_rules(&self.rules, &mut self.runtime),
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
        let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
        economy::stockpile::trim(&self.rules, &mut w, actor);
        w.clear_contacts(actor);
        if w.state()
            .players()
            .get(actor)
            .is_some_and(|p| !p.training_reports.is_empty() || !p.research_reports.is_empty())
        {
            let mut p = w.player_mut(actor).unwrap();
            p.training_reports_mut().clear();
            p.clear_research_reports();
        }
        self.finish_action(events);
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
                self.world_mut()
                    .player_mut(actor)
                    .unwrap()
                    .set_policy_unlocked_this_turn(false);
            }
        }
        crate::world::barbarians::reprisals(
            &self.rules,
            &mut self.state.world_with_rules(&self.rules, &mut self.runtime),
        );
        self.finish_action(events);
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
            self.world_mut().edit_spies(actor, |roster| {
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
                crate::state::UnitInstance::Unit(id) => id,
                crate::state::UnitInstance::Spy(index) => {
                    self.finish_spy_health(actor, usize::from(index));
                    continue;
                }
            };
            let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
            // DoEndTurn wakes HOLD even if the unit did not heal. Preserve
            // the queued operation behind a held move, fortify or repair.
            // Windows Standard 27187 wakes the warrior. The following
            // activation (28088) still has Fortify at the front of the queue.
            let Some(u) = w.state().units().get(uid) else {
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
                w.edit_unit(uid, |u| u.standing_order = order);
            }
            let Some(u) = w.state().units().get(uid) else {
                continue;
            };
            if w.state().has_fallout()
                && w.state()
                    .fallout(crate::combat::air::position(&self.rules, w.state(), u))
                    > 0
            {
                crate::combat::weapons::expose(&self.rules, &mut w, uid);

                continue;
            }
            let heal = super::healing::recovery(&self.rules, w.state(), w.runtime(), u);
            if heal > 0 {
                w.edit_unit(uid, |u| {
                    u.hp += heal;
                });
            }
        }

        self.world_mut().finish_unit_turn(pass);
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
        let mut world = self.state.world_with_rules(&self.rules, &mut self.runtime);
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
            && super::dispatch::Dispatch::Run(self, events, None)
                .progression(actor, &order)
                .is_ok()
        {
            self.opening_policies.pop_front();
            applied = true;
        }
        applied
    }

    /// Player::TurnManager runs empire income, player components, each city,
    /// pending loyalty transfers, resource maintenance and finally unit operations.
    fn begin_activation(&mut self, actor: PlayerId, events: &mut Vec<GameEvent>) {
        let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
        diplomacy::intelligence::gossip::flush(&mut w);
        events.push(GameEvent::TurnStarted {
            turn: w.state().turn(),
            player: actor,
        });
        let Some(player_kind) = w.state().players().get(actor).map(|p| p.kind) else {
            return;
        };

        if player_kind == PlayerKind::Major {
            diplomacy::borders::start(&self.rules, &mut w, actor, events);
            diplomacy::agendas::districts::start(&self.rules, &mut w, actor);
            diplomacy::agendas::environment::start(&self.rules, &mut w, actor);
            diplomacy::agendas::strength::start(&self.rules, &mut w, actor);
            diplomacy::opinion::start(&mut w, actor);
        }
        diplomacy::congress::emergency::review(&mut w, actor);
        // XP2 publishes the turn-start signal before freezing the score or
        // applying income. Finish the activation so extended play can resume.
        if w.state().victory().is_none()
            && w.state().reached_turn_limit()
            && !w.state().victory_options().score
        {
            w.set_phase(Phase::Finished);
            lifecycle::defeats(&self.rules, &mut w, true);
            self.finish_action(events);
            events.push(GameEvent::TimeDefeat {
                turn: self.state.turn(),
            });
            return;
        }
        if let Some(result) = lifecycle::activation_victory(&self.rules, w.state(), actor) {
            declare_victory(&self.rules, &mut w, result, events);
        }
        // TurnManager freezes every seat, including minors and barbarians.
        {
            let turn = w.state().turn();
            let score = lifecycle::victory_score(&self.rules, w.state(), actor);
            w.player_mut(actor).unwrap().save_score(turn, score);
        }
        if player_kind != PlayerKind::Barbarian {
            diplomacy::levy::settle_with_rules(&self.rules, &mut w);
            diplomacy::statements::settle(&mut w, actor, events);
            let mut cities = std::mem::take(&mut w.split().1.scratch.opening);
            let opening = income::opening_before_faith(
                &self.rules,
                self.stock_ids,
                &mut w,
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
            let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
            income::credit_faith(&mut w, actor, faith);

            let extracted =
                income::activate_components(&self.rules, self.stock_ids, &mut w, actor, events);
            income::report_progress(&mut w, events);
            crate::combat::history::snapshot(&self.rules, &mut w, actor);
            // Trade activation precedes city production and unit operations.
            // A trader completed or returned this turn misses this refresh.
            economy::trade::refresh_itineraries(&self.rules, &mut w, actor);
            // Stats samples after trade. Opening civic awards already count
            // for Nobel Peace, while city projects enter the next interval.
            if player_kind == PlayerKind::Major
                && w.state().players().get(actor).is_some_and(|p| {
                    p.favor_at_activation != p.diplomatic_favor || p.new_favor != 0
                })
            {
                w.player_mut(actor).unwrap().record_favor_at_activation();
            }
            diplomacy::agendas::stats(&self.rules, &mut w, actor);
            // Player Stats advances the expedition after passive conversions
            // and before the individual cities process their opening turns.
            declare_pending_victory(&self.rules, &mut w, events);
            progression::space::advance(&self.rules, &mut w, actor, events);
            declare_pending_victory(&self.rules, &mut w, events);

            progression::activate_era(&self.rules, &mut w, actor);
            // Rebase and capture improvements after era changes, before cities.
            crate::combat::air::opening(&self.rules, &mut w, actor);

            // 5. Settle production, growth, borders, loyalty and citizen assignments.
            let mut rebellions = Vec::new();
            for (cid, _) in cities.drain(..) {
                // Cities see redistributed luxuries and earlier cities' completions.
                let opening = economy::opening_yields(
                    &mut modifiers::YieldBatch::new(&self.rules, &self.state),
                    cid,
                );
                let mut world = self.state.world_with_rules(&self.rules, &mut self.runtime);
                let Some(mut step) = economy::settle_opening(&self.rules, &mut world, cid, opening)
                else {
                    continue;
                };

                events.extend(step.receipt.take());
                if let Some(item) = step.completed {
                    events.push(GameEvent::ProductionCompleted { city: cid, item });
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
                let mut world = self.state.world_with_rules(&self.rules, &mut self.runtime);
                income::report_progress(&mut world, events);
                if let Some(target) =
                    economy::finish_city(&self.rules, &mut world, cid, step.output)
                {
                    rebellions.push((cid, target));
                }
            }
            // Finish every city's pressure calculation before moving any borders.
            let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
            for (cid, target) in rebellions {
                if let Some(new_owner) =
                    lifecycle::ownership::rebel(&self.rules, &mut w, cid, target)
                {
                    events.push(GameEvent::CityRebelled {
                        city: cid,
                        previous_owner: actor,
                        new_owner,
                    });
                }
            }
            // XP2 dispatches plants after production and ownership transfers.
            let mut shortages = Vec::new();
            economy::power::dispatch_with_notices(
                &self.rules,
                &mut w,
                actor,
                Some(extracted),
                |event| shortages.push(event),
            );
            // Plant payments precede the end-of-dispatch shortage scan.
            income::report_progress(&mut w, events);
            events.extend(shortages);
            economy::stockpile::check_notifications(
                &self.rules,
                w.state().players().get(actor).unwrap(),
                events,
            );
            economy::trade::check_capacity_notification(&self.rules, &mut w, actor, events);
            self.runtime.scratch.opening = cities;
        } else {
            crate::world::barbarians::activate_research(
                &self.rules,
                &mut self.state.world_with_rules(&self.rules, &mut self.runtime),
                actor,
            );
            if self.awaiting_barbarian_research(actor) {
                self.finish_action(events);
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
        let mut w = self.state.world_with_rules(&self.rules, &mut self.runtime);
        // Free Cities' priority-four controller recruits after RestoreMovement.
        // Only defenders present at the start receive healing eligibility.
        if player_kind == PlayerKind::FreeCities {
            lifecycle::free_cities::activate(&self.rules, &mut w, actor);
        } else if player_kind == PlayerKind::Barbarian {
            crate::world::barbarians::activate(&self.rules, self.stock_ids, &mut w, actor, events);
        }

        let human = w
            .state()
            .players()
            .get(actor)
            .unwrap()
            .human_difficulty
            .is_some();

        if human || player_kind == PlayerKind::Barbarian {
            w.collect_exploration_regions(actor);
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

        lifecycle::ownership::queue_accession(&mut self.world_mut(), actor);
        self.finish_action(events);
        crate::combat::history::survey(
            &self.rules,
            &mut self.state.world_with_rules(&self.rules, &mut self.runtime),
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
    let mut w = sim.state.world_with_rules(&sim.rules, &mut sim.runtime);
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
            Moment::First(crate::state::MomentKey::RiverFloodPrevented),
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
