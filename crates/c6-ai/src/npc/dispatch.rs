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
                .is_none_or(|u| u.standing_order != c6_state::StandingOrder::Fortify),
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
    pub fn choose_command(&mut self, v: &PlayerView<'_>, rng: &mut Rng) -> Command {
        self.targets.influence.begin_decision();
        // A checkpoint can resume after a change to the observed board
        // even if our last command was a research or production order.
        self.targets.invalidate();
        let seat = self.state.seat_mut(v.actor());
        if seat.activation.turn != Some(v.turn()) {
            seat.activation = Activation::new(v.turn());
            seat.savings.observe_opening(v);
            for tech in seat.pending_research.prior_tech_proposals() {
                seat.activation.efficiency_techs.insert(tech.index());
            }
        }
        if v.player().kind == PlayerKind::CityState {
            seat.check_assaults(v);
        } else if v.player().kind == PlayerKind::FreeCities {
            seat.review_retaliation(v);
        }
        let scratch = if v.player().kind == PlayerKind::Barbarian {
            &mut self.barbarian
        } else {
            &mut self.spatial
        };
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
        rng: &mut Rng,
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
        if !barbarian
            && phase > Strike
            && let Some(cmd) = tactics::defensive_strike(v)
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
        rng: &mut Rng,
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
                    self.plan(v, scratch);
                    if matches!(kind, PlayerKind::Barbarian | PlayerKind::FreeCities) {
                        self.find_battle_lines(v, targets, scratch);
                    }
                    if kind == PlayerKind::CityState {
                        production::plan(
                            v,
                            &mut self.development,
                            &self.observations,
                            self.activation.efficiency_techs,
                            rng,
                        )
                    }
                    if kind == PlayerKind::Barbarian {
                        Tribe
                    } else {
                        Research(Default::default())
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
                        PlayerKind::FreeCities => Mobilize(0),
                        PlayerKind::CityState => Economy(Default::default()),
                        _ => FreeProduction(0),
                    }
                }
                Mobilize(cursor) => {
                    if let Some(cmd) = homeland::mobilize(v, &self.operations, cursor) {
                        return Command::Raid(cmd);
                    }
                    FreeProduction(0)
                }
                Economy(production::EconomicActivation::Defense) => {
                    if let Some(cmd) = self.defend(v, targets, scratch) {
                        return cmd;
                    }
                    if let Some(cmd) = self.attack_cities(v, targets, scratch) {
                        return cmd;
                    }
                    Economy(production::EconomicActivation::after_defense(
                        v,
                        &mut self.savings,
                    ))
                }
                Economy(_) => {
                    if let Some(cmd) = production::choose(
                        v,
                        &mut self.development,
                        &mut self.savings,
                        &self.observations,
                        &mut self.activation,
                        scratch,
                        targets,
                    ) {
                        return cmd;
                    }
                    if matches!(
                        self.activation.progress,
                        Economy(production::EconomicActivation::Defense)
                    ) {
                        continue;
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
                            return Command::City(CityOrder::SetProduction { city, item });
                        }
                    }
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
                    if let Some(cmd) = tactics::defensive_strike(v) {
                        return cmd;
                    }
                    Combat(Default::default())
                }
                Rampage => {
                    targets.observe(v);
                    if let Some(cmd) = self.rampage(v, targets, scratch) {
                        return cmd;
                    }
                    Combat(Default::default())
                }
                Combat(_) => {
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
