//! Activation progress belongs to the NPC seat. A command suspends the
//! current phase. Reactions never send the seat back through setup.
use super::*;
use c6_sim::{MovementOrder, movement::SpatialScratch};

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
}

impl Activation {
    fn issued(&mut self, cmd: &Command) {
        self.review = match cmd {
            Command::EndTurn => Review::Field,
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
impl NpcDriver {
    pub fn choose_command(&mut self, v: &PlayerView<'_>, rng: &mut Rng) -> Command {
        self.targets.influence.begin_decision();
        let seat = self.state.seat_mut(v.actor());
        if seat.activation.turn != Some(v.turn()) {
            seat.activation = Activation::new(v.turn());
            for tech in seat.pending_research.prior_tech_proposals() {
                seat.activation.efficiency_techs.insert(tech.index());
            }
        }
        let scratch = if v.player().kind == PlayerKind::Barbarian {
            &mut self.barbarian
        } else {
            &mut self.spatial
        };
        // A non-major conquest destroys the city immediately in combat.
        // Only a separately queued accession can need a choice here.
        let cmd = if let Some(city) = v.pending_capture() {
            Command::City(CityOrder::ResolveCapture {
                city,
                disposition: c6_sim::CaptureDisposition::Keep,
            })
        } else {
            // Completion can occur at opening yields or during a field
            // order. Do not consume the interrupted order's combat review.
            if let Some(order) = seat.after_completion(v, rng) {
                return Command::Progression(order);
            }
            let reason = std::mem::take(&mut seat.activation.review);
            let review = reason.needed(v);
            if review && reason != Review::Orders {
                self.targets.invalidate();
            }
            if let Some(cmd) = seat
                .activation
                .next_pending(v, &mut self.targets, &seat.operations)
            {
                // A retreat may end in Skip or Fortify. The interrupted
                // move still needs its visibility and combat review.
                seat.activation.review = Review::Field;
                return cmd;
            }
            seat.dispatch(v, rng, scratch, &mut self.targets, review)
        };
        seat.activation.issued(&cmd);
        cmd
    }
}

impl MinorSeat {
    fn dispatch(
        &mut self,
        v: &PlayerView<'_>,
        rng: &mut Rng,
        scratch: &mut SpatialScratch,
        targets: &mut tactics::Targets,
        review: bool,
    ) -> Command {
        use ActivationPhase::*;
        let kind = v.player().kind;
        if review {
            if self.activation.phase > Tribe
                && kind == PlayerKind::Barbarian
                && let Some(cmd) = self.tribe_command(v, scratch, targets)
            {
                return cmd;
            }
            if self.activation.phase > Strike
                && kind != PlayerKind::Barbarian
                && let Some(strike) = tactics::defensive_strike(v)
            {
                return strike;
            }
        }
        loop {
            self.activation.phase = match self.activation.phase {
                Setup => {
                    if kind == PlayerKind::CityState
                        && let Some(cmd) = self.opening_orders(v, rng, targets, scratch)
                    {
                        return cmd;
                    }
                    self.plan(v, scratch);
                    if matches!(kind, PlayerKind::Barbarian | PlayerKind::FreeCities) {
                        self.find_battle_lines(v, targets, scratch);
                    }
                    if kind == PlayerKind::CityState {
                        production::plan(v, &mut self.development, rng)
                    }
                    if kind == PlayerKind::Barbarian {
                        Tribe
                    } else {
                        Research
                    }
                }
                Tribe => {
                    if let Some(cmd) = self.tribe_command(v, scratch, targets) {
                        return cmd;
                    }
                    Rampage
                }
                Research => {
                    if let Some(order) = self.choose_research(v, rng) {
                        return Command::Progression(order);
                    }
                    if kind == PlayerKind::FreeCities {
                        Mobilize
                    } else {
                        Economy
                    }
                }
                Mobilize => {
                    if let Some(cmd) =
                        homeland::mobilize(v, &self.operations, &mut self.activation.cursor)
                    {
                        return Command::Raid(cmd);
                    }
                    self.activation.cursor = 0;
                    Economy
                }
                Economy => {
                    if kind == PlayerKind::CityState {
                        if let Some(cmd) = production::choose(
                            v,
                            &mut self.development,
                            &mut self.savings,
                            &self.observations,
                            self.activation.efficiency_techs,
                            &mut self.activation.economy,
                        ) {
                            return cmd;
                        }
                    } else {
                        while let Some(&city) = v.player().cities.get(self.activation.cursor) {
                            self.activation.cursor += 1;
                            if let Some(c) = v.own_city(city)
                                && c.queue.is_empty()
                                && let Some(item) = homeland::production(v, c)
                            {
                                return Command::City(CityOrder::SetProduction { city, item });
                            }
                        }
                    }
                    self.activation.cursor = 0;
                    Garrison
                }
                Garrison => {
                    if let Some(order) =
                        homeland::garrison_move(v, &self.operations, scratch, &mut self.activation)
                    {
                        return Command::Movement(order);
                    }
                    self.activation.cursor = 0;
                    Strike
                }
                Strike => {
                    if let Some(cmd) = tactics::defensive_strike(v) {
                        return cmd;
                    }
                    Combat
                }
                Rampage | Combat | Workers | Movement | Exploration | Fortify | End => {
                    return self.tactics(v, rng, scratch, targets, review);
                }
            }
        }
    }
}
