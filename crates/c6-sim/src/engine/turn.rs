//! Activation, queued movement, reconciliation and round boundaries.

use c6_core::UnitKind;
pub(super) mod income;
mod roster;
mod round;
mod units;
use super::Simulator;
use crate::diplomacy::intelligence::gossip::{self, Gossip};
use crate::state::{Phase, PlayerKind, Unit, UnitOrders};
use crate::{diplomacy, economy, lifecycle, progression, visibility};
use c6_core::{EntityId, PlayerId};

pub(super) fn align_minors(w: &mut crate::WorldMut<'_>) {
    let touched = w.runtime().changes.diplomacy;
    if touched.iter_ones().any(|i| {
        w.state()
            .players()
            .get(PlayerId::from_index(i))
            .is_some_and(|p| p.kind == PlayerKind::CityState)
    }) {
        diplomacy::war::align_minors(w);
    }
}

fn declare_pending_victory(w: &mut crate::WorldMut<'_>) {
    if w.state().pending_capture().is_none()
        && let Some(v) = w.state().pending_victory()
    {
        declare_victory(w, v);
    }
}

fn declare_victory(w: &mut crate::WorldMut<'_>, v: crate::state::Victory) {
    if w.state().world_era() == c6_rules::Era::Future {
        progression::ages::on_victory(w);
    }
    w.set_victory(v);
}

impl Simulator {
    /// Initial sight and selection of the first player.
    pub(super) fn initialize_match(&mut self) {
        self.runtime.changes = Default::default();
        self.initial_arrivals();

        let mut world = self.world_mut();
        visibility::refresh_all(&mut world);

        // Generation records contacts but does not open diplomacy sessions.
        world.close_first_meetings(|_| true);

        self.runtime.changes = Default::default();

        let first = self.state.active_player();

        self.begin_world_turn();
        self.world_mut().select_next_player(first);
        self.runtime.changes = Default::default();
    }

    /// Settle command-level consequences and collect player-facing reports.
    pub(super) fn finish_action(&mut self) {
        let mut w = self.state.world_mut(&mut self.runtime);
        // City and Settler losses run callbacks during destruction.
        // Reconcile raw state changes and report each elimination once.
        let defeated = lifecycle::reconcile_defeats(&mut w);
        let eliminated = w.runtime().changes.eliminated;
        let treaties = !w.runtime().changes.diplomacy.is_empty();
        if eliminated {
            diplomacy::war::align_minors(&mut w);
        } else {
            align_minors(&mut w);
        }
        let lost_major = defeated.iter().any(|&pid| {
            w.state()
                .players()
                .get(pid)
                .is_some_and(|p| p.kind == PlayerKind::Major)
        });

        if !w.state().diplomacy().levies().is_empty() {
            crate::diplomacy::levy::settle(&mut w);
        }

        // Construction, repair, ownership and suzerainty changes can all
        // satisfy the same requirement, including on the first loaded action.
        if !self.reconciled
            || !w.runtime().changes.supply.is_empty()
            || w.runtime().changes.roster_changed
        {
            diplomacy::influence::nalanda(&mut w);
        }
        // Nalanda can grant a technology and reveal a resource.
        if !w.runtime().changes.supply.is_empty() || w.runtime().changes.roster_changed {
            economy::reconcile_resource_changes(&mut w);
        }

        if treaties || !w.runtime().changes.diplomacy.is_empty() {
            diplomacy::borders::treaties(&mut w);
        }
        self.reconciled = w.state().pending_capture().is_none();

        // Victory check.
        if let Some(v) = lifecycle::action_victory(w.state(), lost_major) {
            if w.state().pending_capture().is_some() {
                w.claim_victory(v);
            } else {
                declare_victory(&mut w, v);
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

        self.runtime.changes = Default::default();
    }

    // Cities::CheckUnhandledCityDecisions runs after diplomacy and before
    // resource trimming. Only a human's unhandled decisions issue Keep.
    // A computer clears the flags without a disposition or its rewards.
    fn finish_city_decisions(&mut self, actor: PlayerId) {
        lifecycle::ownership::queue_accession(&mut self.world_mut(), actor);
        while let Some(pending) = self.state.pending_capture() {
            let city = pending.city;
            let Some(c) = self.state.cities().get(city) else {
                break;
            };
            if c.owner != actor {
                break;
            }
            let player = self.state.players().get(actor).unwrap();
            let conquest = c.identity.rebelled_from.is_none() && c.identity.gifted_from.is_none();
            let keep = player.human_difficulty.is_some()
                || (conquest && player.computer_difficulty().is_none());
            let mut w = self.world_mut();
            if keep {
                let disposition = crate::CaptureDisposition::Keep;
                lifecycle::ownership::resolve(&mut w, city, disposition);
            } else {
                w.set_city_rebelled_from(city, None);
                w.set_city_gifted_from(city, None);
                w.set_pending_capture(None);
                lifecycle::ownership::queue_accession(&mut w, actor);
            }
        }
    }

    pub(super) fn finish_activation(&mut self, actor: PlayerId) {
        self.runtime.closing_orders = true;
        self.finish_unit_orders(actor);
        self.runtime.closing_orders = false;
        if self.state.phase() == Phase::Finished {
            return;
        }
        // Closing MoveTo may take a unit out of a transit stack. XP2
        // searches from the occupied origin before forced placement.
        if crate::movement::orders::needs_dispersion(&self.state, actor) {
            self.world_mut().disperse_stacks(actor);
        }
        crate::espionage::survey(&mut self.world_mut(), actor, false);
        diplomacy::intelligence::deactivate(&mut self.world_mut(), actor);
        self.finish_city_decisions(actor);
        let mut w = self.world_mut();
        economy::stockpile::trim(&mut w, actor);
        w.clear_contacts(actor);
        if w.state()
            .players()
            .get(actor)
            .is_some_and(|p| !p.training_reports.is_empty())
        {
            w.clear_turn_reports(actor);
        }
        self.finish_action();
        if self.state.phase() == Phase::Finished {
            return;
        }

        self.advance_roster(actor);
    }

    /// Game::Processor ends the outgoing turn once, in player ID order.
    /// An attack by a later seat therefore precedes the defender's healing.
    fn finish_world_turn(&mut self) {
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
                self.world_mut().set_policy_unlocked_this_turn(actor, false);
            }
        }
        crate::world::barbarians::reprisals(&mut self.world_mut());
        diplomacy::sessions::close_all(&mut self.world_mut());
        self.finish_action();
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
            .and_then(|post| crate::espionage::post_plot(s, post))
        else {
            return;
        };
        let damage = if s.fallout(plot) > 0 {
            spy.damage
                + crate::combat::weapons::fallout_damage(self.state.rules().unit(UnitKind::Spy))
        } else if spy.damage > 0 {
            let mut unit = crate::world::fresh_unit(s, actor, UnitKind::Spy, plot, None);
            unit.hp -= spy.damage;
            unit.promotions = spy.promotions;
            spy.damage - super::healing::rate(self.state(), &unit).clamp(0, spy.damage)
        } else {
            return;
        };
        if damage != spy.damage {
            if damage >= Unit::MAX_HP {
                self.world_mut().remove_spy(actor, index);
            } else {
                self.world_mut().set_spy_damage(actor, index, damage);
            }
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
            let mut w = self.world_mut();
            let Some(u) = w.state().units().get(uid).filter(|u| u.plot.is_some()) else {
                continue;
            };
            if w.state().has_fallout() && w.state().fallout(u.plot) > 0 {
                crate::combat::weapons::expose(&mut w, uid);
            } else {
                let heal = super::healing::recovery(w.state(), u);
                if heal > 0 {
                    w.heal_unit(uid, heal);
                }
            }
            // DoEndTurn wakes HOLD even if the unit did not heal. Preserve
            // the queued operation behind a held move, fortify or repair.
            // Windows Standard 27187 wakes the warrior. The following
            // activation (28088) still has Fortify at the front of the queue.
            let Some(u) = w.state().units().get(uid).filter(|u| u.plot.is_some()) else {
                continue;
            };
            if !human && u.fortified_turns != 0 {
                continue;
            }
            let next = match u.orders.operation {
                Some(crate::state::Operation::Held(
                    kind @ (crate::state::UnitOperation::Fortify
                    | crate::state::UnitOperation::MoveTo { .. }),
                )) => Some(UnitOrders::pending(kind)),
                // A failed replacement can leave HOLD on a pending order.
                // Wake the unit without discarding the retry.
                _ if u.orders.activity == crate::state::Activity::Skip => Some(UnitOrders {
                    activity: crate::state::Activity::Awake,
                    ..u.orders
                }),
                _ => None,
            };
            if let Some(order) = next {
                w.set_unit_orders(uid, order);
            }
        }

        self.world_mut().finish_unit_turn(pass);
    }

    fn heal_cities(&mut self, actor: PlayerId) {
        // Garrison healing is per district. Outer defenses are repaired
        // separately, and neither a siege nor fallout permits recovery.
        let mut cursor = 0;
        let mut w = self.world_mut();
        while let Some(city) = w.players().get(actor).unwrap().next_city(&mut cursor) {
            let count = w.cities().get(city).unwrap().districts.len();
            for i in 0..count {
                let c = w.cities().get(city).unwrap();
                let id = c.districts[i];
                let Some(d) = w.state().districts().get(id) else {
                    continue;
                };
                let center = d.plot == c.plot;
                let damaged = if center {
                    c.hp < c.max_hp
                } else {
                    d.hp < d.max_hp
                };
                if !center && !damaged {
                    continue;
                }
                if crate::combat::besieged(w.state(), id) {
                    if center {
                        gossip::notify(&mut w, Gossip::Besieged(city), actor, None);
                    }
                } else if damaged && !d.pillaged && w.state().fallout(d.plot) == 0 {
                    if center {
                        w.heal_city(city, 20);
                    } else {
                        w.heal_district(id, 20);
                    }
                }
            }
        }
    }

    /// Player::TurnManager runs empire income, player components, each city,
    /// pending loyalty transfers, resource maintenance and finally unit operations.
    fn begin_activation(&mut self, actor: PlayerId) {
        let mut w = self.world_mut();
        diplomacy::intelligence::gossip::select(&mut w);
        diplomacy::statements::start(&mut w, actor);

        let Some(player_kind) = w.state().players().get(actor).map(|p| p.kind) else {
            return;
        };

        if player_kind == PlayerKind::Major {
            diplomacy::borders::start(&mut w, actor);
            diplomacy::agendas::districts::start(&mut w, actor);
            diplomacy::agendas::environment::start(&mut w, actor);
            diplomacy::agendas::strength::start(&mut w, actor);
            diplomacy::opinion::start(&mut w, actor);
        }
        diplomacy::congress::emergency::review(&mut w, actor);
        // Finish the activation after a victory so extended play can resume.
        if w.state().victory().is_none()
            && w.state().reached_turn_limit()
            && !w.state().victory_options().score
        {
            w.set_phase(Phase::Finished);
            lifecycle::defeats(&mut w, true);
            self.finish_action();

            return;
        }
        if let Some(result) = lifecycle::activation_victory(w.state(), actor) {
            declare_victory(&mut w, result);
        }
        // TurnManager freezes every seat, including minors and barbarians.
        {
            let turn = w.state().turn();
            let score = lifecycle::victory_score(w.state(), actor);
            w.save_score(actor, turn, score);
        }
        if player_kind != PlayerKind::Barbarian {
            diplomacy::levy::settle(&mut w);
        }
        income::activate(&mut w, actor);
        // Unit readiness precedes the AI controller activation. Restoring
        // new outpost recruits here would give them a second movement budget.
        self.activate_units(actor);
        let mut w = self.world_mut();
        // The controller's off-turn assessment is complete before Targets
        // surveys this activation. Keep it until that player's next turn.
        w.assess_partisans(actor);
        // Free Cities' priority-four controller recruits after RestoreMovement.
        // Only defenders present at the start receive healing eligibility.
        if player_kind == PlayerKind::FreeCities {
            lifecycle::free_cities::activate(&mut w, actor);
        } else if player_kind == PlayerKind::Barbarian {
            crate::world::barbarians::share_research(&mut w, actor);
            crate::world::barbarians::activate(&mut w, actor);
        }

        if matches!(player_kind, PlayerKind::Major | PlayerKind::Barbarian) {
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
        // The same rule covers a barbarian pair: moving the Builder
        // can hide an enemy before its escort receives the next order.
        if self.state.external_controller(actor) {
            let mut q = crate::movement::SpatialQueries::with_scratch(
                &self.state,
                actor,
                std::mem::take(&mut self.runtime.spatial),
            );
            let danger = q.take_observed_influence();
            self.runtime.spatial = q.into_scratch(None);
            self.state.initial_danger = Some(danger.into_boxed_slice());
        }
        self.resume_orders(actor);

        if self
            .state
            .players()
            .get(actor)
            .unwrap()
            .human_difficulty
            .is_some()
        {
            lifecycle::ownership::queue_accession(&mut self.world_mut(), actor);
        }
        self.finish_action();
        crate::combat::history::survey(&mut self.world_mut(), actor);
        crate::espionage::survey(&mut self.world_mut(), actor, true);
    }
}

#[test]
fn flood_protection_on_the_era_boundary_counts_before_expiration_and_congress() {
    use c6_rules::{Age, Dedication, Era, Leader};
    use progression::ages::{self, Moment};
    let mut sim = Simulator::new_stock(crate::MatchConfig {
        roster: crate::Roster {
            leaders: &[Leader::Trajan, Leader::QinShiHuang],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let player = PlayerId::new(0);
    let mut w = sim.world_mut();
    w.set_turn(61);
    w.set_world_era(Era::Classical);
    let dedication = Dedication::FreeInquiry;
    w.set_age(player, Age::Dark);
    w.set_dedication(player, dedication);
    w.set_era_start_shift(player, 0);
    w.set_age_threshold_adjustment(player, -5);
    w.set_era_score(player, 22);
    w.schedule_era_transition(121);
    w.set_turn(121);
    for _ in 0..2 {
        ages::record(
            &mut w,
            player,
            Moment::First(crate::state::MomentKey::RiverFloodPrevented),
        );
    }

    sim.settle_round_boundary();

    assert_eq!(
        sim.state
            .players()
            .get(player)
            .unwrap()
            .ages
            .era_start_score,
        23
    );
}
pub(crate) fn record_stats(w: &mut crate::WorldMut<'_>, actor: PlayerId) {
    // Trade activation precedes city production and unit operations.
    // A trader completed or returned this turn misses this refresh.
    economy::trade::refresh_itineraries(w, actor);
    crate::combat::history::snapshot(w, actor);
    // Stats samples after trade. Opening civic awards already count
    // for Nobel Peace, while city projects enter the next interval.
    if w.state().players().get(actor).unwrap().kind == PlayerKind::Major
        && w.state()
            .players()
            .get(actor)
            .is_some_and(|p| p.favor_at_activation != p.diplomatic_favor || p.new_favor != 0)
    {
        w.record_favor_at_activation(actor);
    }
    diplomacy::agendas::stats(w, actor);
    // Player Stats advances the expedition after passive conversions
    // and before the individual cities process their opening turns.
    declare_pending_victory(w);
    progression::space::advance(w, actor);
    declare_pending_victory(w);
}
