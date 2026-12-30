//! Activation progress belongs to the NPC seat. A command suspends the
//! current phase. Reactions never send the seat back through setup.
use super::*;
use c6_sim::{MovementOrder, movement::SpatialScratch};
use tactics::Progress;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ActivationPhase {
    #[default]
    Setup,
    Tribe,
    Research,
    Mobilize,
    Economy,
    Garrison,
    Strike,
    Rampage,
    Combat,
    Movement,
    Exploration,
    Fortify,
    Workers,
    End,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Review {
    #[default]
    None,
    Field,
    Fortified(UnitId),
    Orders,
}

impl Review {
    fn needed(self, v: &PlayerView<'_>) -> bool {
        match self {
            Self::None => false,
            Self::Field | Self::Orders => true,
            // A completed fortification cannot reveal new targets. If
            // the order wasn't applied, the caller has supplied a different
            // position and the ordinary combat assumptions no longer hold.
            Self::Fortified(id) => v
                .own_unit(id)
                .is_none_or(|u| u.standing_order != c6_sim::state::StandingOrder::Fortify),
        }
    }

    fn issued(cmd: &Command) -> Self {
        match cmd {
            Command::EndTurn => Review::Field,
            // The controller has finished. Alternate placement at deactivation
            // cannot restart the tactical pass even if it reveals an enemy.
            Command::Movement(MovementOrder::DisperseStacks) => Review::None,
            Command::Movement(MovementOrder::FortifyUnit { unit }) => Review::Fortified(*unit),
            // Changing an assignment or an escort can alter the next
            // legal action without changing which foreign units are visible.
            Command::Movement(
                MovementOrder::SkipUnit { .. }
                | MovementOrder::Cancel { .. }
                | MovementOrder::Wake { .. }
                | MovementOrder::Escort { .. }
                | MovementOrder::BreakEscort { .. },
            )
            | Command::Raid(_) => Review::Orders,
            Command::Combat(_)
            | Command::Movement(_)
            | Command::Unit(_)
            | Command::City(CityOrder::ResolveCapture { .. }) => Review::Field,
            _ => Review::None,
        }
    }
}

// Normal commands determine their own review. Continuations inherit
// a review from the interrupted work.
enum Decision {
    Issue(Command),
    Completion(c6_sim::ProgressionOrder),
    FollowThrough(Command),
}

impl NpcDriver {
    /// Inspect the order only. Use decide_from_view and execute_decision
    /// when applying it, so gameplay draws are committed with the order.
    pub fn choose_command(&mut self, v: &PlayerView<'_>, _policy: &mut Rng) -> Command {
        self.decide_from_view(v, None).command().clone()
    }

    pub fn decide_from_view(
        &mut self,
        v: &PlayerView<'_>,
        log: Option<&mut Vec<(u16, u16)>>,
    ) -> c6_sim::Decision {
        v.preview_decision(log, |rng| self.dispatch_command(v, rng))
            .unwrap_or_else(|| {
                self.finish_major(v);
                Command::EndTurn.into()
            })
    }

    fn dispatch_command(&mut self, v: &PlayerView<'_>, rng: &mut c6_sim::DecisionDraws) -> Command {
        if v.player().kind == PlayerKind::Barbarian && !v.player().research_reports.is_empty() {
            return Command::Progression(research::barbarian(v, rng));
        }
        self.targets.influence.begin_decision();
        // A checkpoint can resume after a change to the observed board
        // even if our last command was a research or production order.
        self.targets.invalidate();
        let incidents =
            (v.player().kind == PlayerKind::FreeCities).then(|| self.state.threatened_incidents(v));
        let seat = self.state.seat_mut(v.actor());
        let scratch = if v.player().kind == PlayerKind::Barbarian {
            &mut self.barbarian
        } else {
            &mut self.spatial
        };
        let opening = seat.activation.turn != Some(v.turn());
        if opening {
            seat.activation = Activation::new(v.turn());
            if v.player().kind == PlayerKind::Barbarian {
                let mut q = v.spatial_queries_with_scratch(std::mem::take(scratch));
                seat.activation.scout_danger = self.targets.influence.get(&mut q).to_vec();
                *scratch = q.into_scratch(None);
            }
            if matches!(
                v.player().kind,
                PlayerKind::CityState | PlayerKind::FreeCities
            ) {
                seat.activation.city_activations = v
                    .cities_in_slot_order()
                    .map(|(id, c)| (id, c.ownership_generation))
                    .collect();
                seat.activation.city_activations.reverse();
            }
            seat.collect_operation_targets(v, &mut self.targets, scratch, opening);
            for tech in seat.pending_research.prior_tech_proposals() {
                seat.activation.efficiency_techs.insert(tech.index());
            }
        }
        if matches!(
            v.player().kind,
            PlayerKind::CityState | PlayerKind::FreeCities
        ) {
            seat.controllers.sync_cities(v);
        }
        if v.player().kind == PlayerKind::CityState {
            seat.observe_refits(v);
            seat.review_ownership(v);
            seat.check_assaults(v);
        } else if v.player().kind == PlayerKind::FreeCities {
            seat.review_retaliation(v);
            seat.update_incidents(v, incidents.unwrap());
        }
        if !opening {
            seat.retain_planners(v);
        }
        if !opening && seat.war_started(v) {
            seat.collect_operation_targets(v, &mut self.targets, scratch, opening);
            seat.find_battle_lines(v, &mut self.targets, scratch);
            seat.update_defense_contacts(v, &self.targets);
            seat.activation.review = Review::Field;
        }
        let decision = seat
            .interrupt(v, rng, scratch, &mut self.targets)
            .unwrap_or_else(|| Decision::Issue(seat.dispatch(v, rng, scratch, &mut self.targets)));
        let (command, review) = match decision {
            Decision::Issue(cmd) => {
                let review = Review::issued(&cmd);
                (cmd, review)
            }
            Decision::Completion(order) => (Command::Progression(order), seat.activation.review),
            // A retreat can end with Skip or Fortify. Review the entire move.
            Decision::FollowThrough(cmd) => (cmd, Review::Field),
        };
        if let Command::Unit(c6_sim::UnitOrder::UpgradeUnit { unit }) = command {
            seat.expect_upgrade(v, unit);
        }
        if command == Command::EndTurn {
            seat.deactivate_planners();
        }
        seat.activation.review = review;
        command
    }
}

impl MinorSeat {
    // One interruption ladder per decision. Completing the current phase
    // inside dispatch never restarts this ladder.
    fn interrupt(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        scratch: &mut SpatialScratch,
        targets: &mut tactics::Targets,
    ) -> Option<Decision> {
        use ActivationPhase::*;
        if let Some(city) = v.pending_capture() {
            return Some(Decision::Issue(Command::City(CityOrder::ResolveCapture {
                city,
                disposition: c6_sim::CaptureDisposition::Keep,
            })));
        }
        if let Some(order) = self.after_completion(v, rng) {
            return Some(Decision::Completion(order));
        }
        // OnUnitEnterBarbarianCamp prefers dispersal within eight tiles
        // of home, without a city, or when a repeat raid is unavailable.
        if v.barbarian_clans()
            && matches!(
                v.player().kind,
                PlayerKind::CityState | PlayerKind::FreeCities
            )
        {
            for (unit, u) in v.owned_units() {
                let Some(options) = v.clan_options(unit) else {
                    continue;
                };
                let nearest = v
                    .owned_cities()
                    .map(|(_, c)| v.distance(c.plot, u.plot))
                    .min();
                let order = if options.raid_gold().is_some() && nearest.is_some_and(|d| d >= 9) {
                    c6_sim::CombatOrder::RaidClan { unit }
                } else {
                    c6_sim::CombatOrder::DisperseClan { unit }
                };
                return Some(Decision::Issue(Command::Combat(order)));
            }
        }
        let reason = self.activation.review;
        let review = reason.needed(v);
        if review && reason != Review::Orders {
            targets.invalidate();
        }
        if let Some(cmd) = self.activation.next_pending(v, targets, &self.operations) {
            return Some(Decision::FollowThrough(cmd));
        }

        let phase = self.activation.phase();
        if !review {
            // A confirmed stationary fortification cannot reveal an enemy.
            // Continue the camp list before looking for fresh shots.
            if let Progress::Combat(pass) = self.activation.progress
                && pass.started()
            {
                targets.observe(v);
                return self.resume_camps(v, targets, scratch).map(Decision::Issue);
            }
            return None;
        }
        let barbarian = v.player().kind == PlayerKind::Barbarian;
        if barbarian
            && phase > Tribe
            && let Some(cmd) = self.tribe_command(v, scratch, targets)
        {
            return Some(Decision::Issue(cmd));
        }
        // In Combat the ordinary phase already does this once. Later
        // phases can expose targets and must resume where interrupted.
        if phase > Combat {
            targets.observe(v);
            return self.choose_action(v, targets, scratch).map(Decision::Issue);
        }
        None
    }

    fn dispatch(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut c6_sim::DecisionDraws,
        scratch: &mut SpatialScratch,
        targets: &mut tactics::Targets,
    ) -> Command {
        use Progress::*;
        let kind = v.player().kind;
        loop {
            self.activation.progress = match &mut self.activation.progress {
                Setup(_) => {
                    if kind == PlayerKind::CityState
                        && let Some(cmd) = self.opening_orders(v, rng, targets, scratch)
                    {
                        return cmd;
                    }
                    if kind == PlayerKind::CityState {
                        self.activation.defense.remember(&self.operations);
                    }
                    if kind == PlayerKind::FreeCities {
                        self.remember_sieges(v);
                    }
                    // The research preview needs the likely defenders.
                    // CityBuild creates real trees later, interleaved with
                    // each city's other requests after Economic.
                    let preview = (kind == PlayerKind::CityState).then(|| self.controllers.clone());
                    self.plan(v);
                    if let Some(original) = preview {
                        self.controllers = original;
                    }
                    if matches!(kind, PlayerKind::Barbarian | PlayerKind::FreeCities) {
                        self.find_battle_lines(v, targets, scratch);
                    }
                    if kind == PlayerKind::CityState {
                        self.savings.observe_markets(v);
                        self.development.review_sites(v);
                    }
                    // FreeCities::Manager issues empty-queue orders at
                    // activation priority 4, ahead of Research (3) and
                    // the military trees in the subsequent DoTurn pass.
                    match kind {
                        PlayerKind::Barbarian => Tribe,
                        PlayerKind::FreeCities => FreeProduction(0),
                        _ => Research(Default::default()),
                    }
                }
                Tribe => {
                    if let Some(cmd) = self.tribe_command(v, scratch, targets) {
                        return cmd;
                    }
                    Rampage
                }
                Research(_) => {
                    if let Some(order) = self.choose_research(v, rng) {
                        return Command::Progression(order);
                    }
                    match kind {
                        PlayerKind::FreeCities => {
                            // CityBuild::DoTurnActivate only samples threat for
                            // independent cities. Preserve it through the raid.
                            self.review_ownership(v);
                            for (_, c) in v.cities_in_slot_order() {
                                self.reviews
                                    .review(v, c, &self.observations, &self.operations);
                            }
                            Mobilize(0)
                        }
                        PlayerKind::CityState => Economy(Default::default()),
                        _ => Garrison(0),
                    }
                }
                Mobilize(cursor) => {
                    if let Some(cmd) = homeland::mobilize(v, &self.operations, cursor) {
                        return Command::Raid(cmd);
                    }
                    Strike
                }
                Economy(_) => {
                    if let Some(cmd) = self.economy(v, rng, scratch, targets) {
                        return cmd;
                    }
                    self.prune_roster(v);
                    Garrison(0)
                }
                FreeProduction(cursor) => {
                    while let Some(&city) = v.player().cities.get(*cursor) {
                        *cursor += 1;
                        if let Some(c) = v.own_city(city)
                            && c.queue.is_empty()
                            && let Some(item) = homeland::production(v, c)
                        {
                            return Command::City(CityOrder::Produce {
                                append: false,
                                city,
                                item,
                            });
                        }
                    }
                    Research(Default::default())
                }
                Garrison(_) => {
                    if let Some(order) =
                        homeland::garrison_move(v, &self.operations, scratch, &mut self.activation)
                    {
                        return Command::Movement(order);
                    }
                    Strike
                }
                Strike => {
                    if kind == PlayerKind::FreeCities
                        && let Some(cmd) = self.free_city_trees(v, targets, scratch)
                    {
                        return cmd;
                    }
                    Combat(Default::default())
                }
                Rampage => {
                    self.recruit_patrol(v);
                    targets.observe(v);
                    if let Some(cmd) = self.rampage(v, targets, scratch) {
                        return cmd;
                    }
                    Combat(Default::default())
                }
                Combat(_) => {
                    self.recruit_patrol(v);
                    targets.observe(v);
                    if let Some(cmd) = self.choose_action(v, targets, scratch) {
                        return cmd;
                    }
                    Movement(Default::default())
                }
                Movement(_) => {
                    targets.observe(v);
                    if let Some(cmd) = self.travel(v, rng, scratch, targets) {
                        return cmd;
                    }
                    Fortify {
                        cursor: 0,
                        reposition: false,
                    }
                }
                Fortify { reposition, .. } => {
                    let reposition = *reposition;
                    if let Some(cmd) = self.fortify(v) {
                        return cmd;
                    }
                    Workers {
                        pass: Default::default(),
                        reposition,
                    }
                }
                Workers { reposition, .. } => {
                    let reposition = *reposition;
                    targets.observe(v);
                    if kind == PlayerKind::CityState {
                        if let Some(cmd) = self.recruit_homeland(v) {
                            return cmd;
                        }
                        if let Some(cmd) = self.activation.settle(v, rng, scratch) {
                            return cmd;
                        }
                        if let Some(cmd) = self.homeland_action(v, targets, scratch) {
                            return cmd;
                        }
                        // The improvement tree ends with Build Improvement.
                        // Sweep temporary slots after its command has resolved
                        // so the next activation can issue a fresh trigger.
                        let active = v
                            .player()
                            .cities_in_slot_order()
                            .flat_map(|city| self.development.events(v, city))
                            .collect::<Vec<_>>();
                        self.controllers.finish_events(&active);
                    }
                    if kind != PlayerKind::Barbarian {
                        homeland::observe(v, &mut self.observations, false);
                    }
                    self.activation.progress = End { reposition };
                    if v.needs_dispersion() {
                        return Command::Movement(MovementOrder::DisperseStacks);
                    }
                    return Command::EndTurn;
                }
                End { .. } => return Command::EndTurn,
            }
        }
    }
}
