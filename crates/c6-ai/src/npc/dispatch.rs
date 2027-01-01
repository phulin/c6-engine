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
            Self::Fortified(id) => v.own_unit(id).is_none_or(|u| {
                u.orders != c6_sim::state::UnitOrders::active(c6_sim::state::UnitOperation::Fortify)
            }),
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
                | MovementOrder::ClearForPromotion { .. }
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
    FollowThrough(Command),
}

impl NpcDriver {
    pub fn decide_from_view(&mut self, v: &PlayerView<'_>) -> c6_sim::Decision {
        let decision = v
            .preview_decision(|rng| self.dispatch_command(v, rng))
            .unwrap_or_else(|| {
                self.finish_major(v);
                Command::EndTurn.into()
            });
        if !matches!(
            v.player().kind,
            PlayerKind::CityState | PlayerKind::FreeCities
        ) {
            return decision;
        }
        let seat = self.state.seat_mut(v.actor());
        if let Some(mut ballot) = seat.pending_research.take() {
            ballot.target = seat.research_target;
            return decision.with_research(ballot);
        }
        decision
    }

    fn dispatch_command(&mut self, v: &PlayerView<'_>, rng: &mut c6_sim::DecisionDraws) -> Command {
        if v.player().kind == PlayerKind::Barbarian && !v.player().research_reports.is_empty() {
            return Command::Progression(research::barbarian(v, rng));
        }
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
        seat.research_target = v.player().research_ballot.as_ref().and_then(|b| b.target);
        let opening = seat.activation.turn != Some(v.turn());
        if opening {
            seat.activation = Activation::new(v.turn());
        }
        self.targets.influence.values = std::mem::take(&mut seat.activation.military_danger);
        if self.targets.influence.values.is_empty() {
            let mut q = v.spatial_queries(std::mem::take(scratch));
            self.targets.influence.get(&mut q);
            *scratch = q.into_scratch(None);
        }
        if opening {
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
            if let Some(b) = &v.player().research_ballot {
                for row in &b.techs {
                    if row.turns > 0 {
                        seat.activation.efficiency_techs.insert(row.id);
                    }
                }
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
            .interrupt(v, scratch, &mut self.targets)
            .unwrap_or_else(|| Decision::Issue(seat.dispatch(v, rng, scratch, &mut self.targets)));
        let (command, review) = match decision {
            Decision::Issue(cmd) => {
                let review = Review::issued(&cmd);
                (cmd, review)
            }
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
        seat.activation.military_danger = std::mem::take(&mut self.targets.influence.values);
        command
    }
}

impl MinorSeat {
    // One interruption ladder per decision. Completing the current phase
    // inside dispatch never restarts this ladder.
    fn interrupt(
        &mut self,
        v: &PlayerView<'_>,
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
                        self.price_cities(v);
                        self.savings.observe_markets(v);
                        self.development.review_sites(v);
                    }
                    match kind {
                        PlayerKind::Barbarian => Tribe,
                        _ => {
                            self.activation.works = collections::plan(v);
                            Research(Default::default())
                        }
                    }
                }
                Tribe => {
                    if let Some(cmd) = self.tribe_command(v, scratch, targets) {
                        return cmd;
                    }
                    Rampage(0)
                }
                Research(_) => {
                    while let Some(c6_sim::progression::works::Order::Move { from, to }) =
                        self.activation.works.pop()
                    {
                        if v.can_move_work(from, to) {
                            return Command::GreatWork(c6_sim::progression::works::Order::Move {
                                from,
                                to,
                            });
                        }
                    }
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
                    self.deposits.clear();
                    for (_, city) in v.cities_in_slot_order() {
                        for &p in &city.territory {
                            if v.distance(city.plot, p) <= 3
                                && let Some(m) = v.remembered_plot(p)
                                && m.resource.is_some()
                                && m.improvement.is_none()
                            {
                                self.deposits.push((
                                    city.id,
                                    city.ownership_generation,
                                    m.resource,
                                ));
                            }
                        }
                    }
                    if let Some(cmd) = self.development.choose_worker(
                        &mut self.activation,
                        &self.operations,
                        v,
                        scratch,
                        &mut targets.influence,
                    ) {
                        return cmd;
                    }
                    self.prune_roster(v);
                    Garrison(0)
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
                Rampage(_) => {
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
                    Fortify { cursor: 0 }
                }
                Fortify { .. } => {
                    if let Some(cmd) = self.fortify(v) {
                        return cmd;
                    }
                    Workers {
                        pass: Default::default(),
                    }
                }
                Workers { .. } => {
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
                        homeland::observe(v, &mut self.observations);
                    }
                    self.activation.progress = End;
                    if let Some(order) = self.retry_research(v, rng) {
                        return Command::Progression(order);
                    }
                    return Command::EndTurn;
                }
                End => return Command::EndTurn,
            };
            // A tactical list is exhausted. Commands that suspended it
            // returned above and retain the remaining choices.
            self.activation.finish_tactical_pass();
        }
    }
}
