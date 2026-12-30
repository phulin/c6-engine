//! Human review notices are separate from command validation.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnReview {
    Congress,
    Pantheon,
    Envoys,
    AppointGovernor,
    PromoteGovernor,
    AppointOrPromoteGovernor,
    IdleGovernor,
}

/// Readiness before unit cycling. The notification count and the auto-end
/// selection check treat formations that have already moved differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadyUnit {
    pub unit: UnitId,
    pub formation_moved: bool,
    pub overstacked: bool,
}

impl PlayerView<'_> {
    pub fn can_move_to_unit(&self, unit: UnitId, target: UnitId) -> bool {
        movement::orders::can_target_unit(
            self.rules(),
            self.world.state(),
            self.actor,
            unit,
            target,
            false,
        )
    }
    pub fn can_wait_for(&self, unit: UnitId, target: UnitId) -> bool {
        movement::orders::can_target_unit(
            self.rules(),
            self.world.state(),
            self.actor,
            unit,
            target,
            true,
        )
    }

    /// The ranged plot operation can be held when movement is spent.
    /// Immediate attacks and forecasts require movement now.
    pub fn can_queue_range_attack(&self, unit: UnitId, plot: PlotId) -> bool {
        combat::plot_order(self.world, self.actor, unit, plot, false).is_ok()
    }

    pub fn can_queue_air_attack(&self, unit: UnitId, plot: PlotId) -> bool {
        combat::plot_order(self.world, self.actor, unit, plot, true).is_ok()
    }
    pub fn can_force_end_turn(&self) -> bool {
        self.player.alive
            && self.world.state().active_player() == self.actor
            && self.world.state().phase() == c6_sim::state::Phase::Decisions
            && self.world.state().pending_capture().is_none()
            && (self.world.state().congress().agenda.is_empty()
                || self.world.state().congress().submitted(self.actor))
    }

    pub fn can_end_turn(&self) -> bool {
        self.can_force_end_turn() && self.iter_obligations().next().is_none()
    }

    fn human_decisions(&self) -> bool {
        self.can_force_end_turn()
            && self.player.human_difficulty.is_some()
            && self.world.state().congress().agenda.is_empty()
    }

    /// A temporary overstack restricts particular actions, not turn completion.
    pub fn is_overstacked(&self, unit: UnitId) -> bool {
        self.own_unit(unit)
            .is_some_and(|u| movement::orders::observed_crowded(self.world, u))
    }

    /// Awake human units in slot order, including partially moved formations.
    /// This does not perform the client's selection cycle.
    pub fn iter_ready_units(&self) -> impl Iterator<Item = ReadyUnit> + '_ {
        self.human_decisions()
            .then_some(self.player)
            .into_iter()
            .flat_map(Player::units_in_slot_order)
            .filter(|&unit| self.ready_to_move(unit))
            .map(|unit| ReadyUnit {
                unit,
                formation_moved: self
                    .world
                    .state()
                    .escort_group(unit)
                    .members()
                    .any(|id| self.own_unit(id).is_some_and(|u| u.has_moved)),
                overstacked: self.is_overstacked(unit),
            })
    }

    /// Strategic notices in addition to iter_obligations. These are not
    /// prerequisites for submitting a turn-complete message.
    pub fn turn_reviews(&self) -> Vec<TurnReview> {
        use TurnReview::*;
        if !self.human_decisions() {
            return Vec::new();
        }
        let p = self.player;
        let mut reviews = Vec::new();
        if self.congress_review_due() {
            reviews.push(Congress);
        }

        if self.world.state().pantheon_founder() == Some(self.actor)
            && p.pantheon.is_none()
            && p.religion.is_none()
            && p.faith >= self.pantheon_cost()
        {
            reviews.push(Pantheon);
        }
        if !p.envoys_considered
            && p.envoys_available > 0
            && self
                .world
                .state()
                .players()
                .iter()
                .any(|(id, _)| self.can_send_envoy(id))
        {
            reviews.push(Envoys);
        }
        if p.governors.considered {
            return reviews;
        }
        let hired = GovernorKind::ALL.into_iter().filter(|&g| p.has_governor(g));
        if p.governor_titles > 0 {
            let count = hired.clone().count();
            let appoint = count < GovernorKind::COUNT;
            let promote = c6_rules::GovernorPromotion::ALL
                .iter()
                .any(|&promotion| p.can_promote_governor(promotion));
            match (appoint, promote) {
                (true, true) => reviews.push(AppointOrPromoteGovernor),
                (false, true) => reviews.push(PromoteGovernor),
                (true, false) if count < p.cities.len() => reviews.push(AppointGovernor),
                _ => {}
            }
        }
        let mut assigned = 0;
        let mut idle = false;
        let mut envoy = false;
        for g in hired {
            let city = p.governor_assignments[g as usize];
            if city.is_some() {
                assigned += usize::from(p.cities.contains(&city));
            } else if p.governors.neutralized[g as usize] == 0 {
                idle = true;
                envoy |= g == GovernorKind::Amani;
            }
        }
        if idle && assigned < p.cities.len()
            || envoy
                && self.world.state().players().iter().any(|(id, minor)| {
                    minor.alive
                        && minor.kind == PlayerKind::CityState
                        && self.world.state().diplomacy().has_met(self.actor, id)
                        && minor
                            .cities
                            .iter()
                            .any(|&city| self.can_assign_governor(GovernorKind::Amani, city))
                })
        {
            reviews.push(IdleGovernor);
        }
        reviews
    }
}
