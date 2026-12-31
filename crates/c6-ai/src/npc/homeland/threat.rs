//! CityBuild saves the result of its own activation. An operation can test
//! the bit later, even when its target has disappeared into fog.
use super::*;
use crate::npc::{NpcAiState, NpcDriver};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Assessment {
    pub(super) id: CityId,
    generation: u32,
    pub(super) plot: PlotId,
    priority: i32,
    threat: Option<PlotId>,
    under_attack: bool,
}

impl Assessment {
    pub(super) fn matches(&self, c: &City) -> bool {
        self.id == c.id && self.generation == c.ownership_generation
    }

    pub(in crate::npc) fn priority(self) -> Option<i32> {
        self.threat.map(|_| self.priority)
    }

    pub(in crate::npc) fn defensive(self, c: &City) -> bool {
        self.threat.is_some() && (self.under_attack || c.hp < c.max_hp)
    }

    pub(super) fn home(self, c: &City) -> Home<'_> {
        Home {
            city: c,
            priority: self.priority,
            threat: self.threat,
            under_attack: self.under_attack,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::npc) struct Reviews {
    pub(super) cities: Vec<Assessment>,
    turn: Option<u32>,
}

impl Reviews {
    pub(in crate::npc) fn get(&self, c: &City) -> Option<Assessment> {
        self.cities.iter().copied().find(|r| r.matches(c))
    }

    pub(in crate::npc) fn review(
        &mut self,
        v: &PlayerView<'_>,
        c: &City,
        reports: &[Sighting],
        ops: &[NpcOperation],
    ) -> Assessment {
        let home = assess_with_operations(v, c, reports, ops);
        let result = Assessment {
            id: c.id,
            generation: c.ownership_generation,
            plot: c.plot,
            priority: home.priority,
            threat: home.threat,
            under_attack: home.under_attack,
        };
        self.cities.retain(|r| r.id != c.id);
        self.cities.push(result);
        result
    }
}

impl NpcDriver {
    /// Record the active major's CityBuild observation before its first
    /// command. Call finish_major before applying its EndTurn command.
    /// Repeated calls within an activation never advance sighting ages
    /// or recalculate the city's threat. MatchRunner calls this automatically.
    ///
    /// ```no_run
    /// # fn step(sim: &mut c6_sim::Simulator, npc: &mut c6_ai::NpcDriver, policy: &mut dyn c6_ai::Policy, rng: &mut c6_core::Rng) {
    /// let actor = sim.state().active_player();
    /// let view = c6_view::PlayerView::from_simulator(sim, actor).unwrap();
    /// let decision = if view.player().kind == c6_sim::state::PlayerKind::Major {
    ///     npc.observe_major(&view);
    ///     let command = policy.choose_command(&view, rng);
    ///     if command == c6_sim::Command::EndTurn { npc.finish_major(&view); }
    ///     command.into()
    /// } else {
    ///     npc.decide(sim)
    /// };
    /// sim.execute_decision(actor, decision).unwrap();
    /// # }
    /// ```
    pub fn observe_major(&mut self, v: &PlayerView<'_>) {
        if v.player().kind != PlayerKind::Major {
            return;
        }
        let seat = self.state.seat_mut(v.actor());
        let first = seat.reviews.turn != Some(v.turn());

        seat.reviews
            .cities
            .retain(|r| v.own_city(r.id).is_some_and(|c| r.matches(c)));
        if first {
            age_reports(v, &mut seat.observations);
            observe(v, &mut seat.observations);
            seat.reviews.turn = Some(v.turn());
            for (_, c) in v.cities_in_slot_order() {
                seat.reviews.review(v, c, &seat.observations, &[]);
            }
        }
    }

    /// Refresh only the deactivating major's sightings for its next
    /// activation. Its cities retain their previously calculated threat.
    pub fn finish_major(&mut self, v: &PlayerView<'_>) {
        if v.player().kind != PlayerKind::Major {
            return;
        }
        self.observe_major(v);
        observe(v, &mut self.state.seat_mut(v.actor()).observations);
    }
}

impl NpcAiState {
    // Only the operation's yes/no condition crosses seats. The incident
    // follows the objective city even when ownership changes.
    pub(in crate::npc) fn threatened_incidents(&self, v: &PlayerView<'_>) -> Vec<u64> {
        v.cities_in_slot_order()
            .filter_map(|(_, home)| {
                let raid = home.identity.independent.as_ref()?.retaliation.as_ref()?;
                let (_, owner, ..) = v
                    .retaliation_defenses()
                    .find(|&(city, _, plot, ..)| city == raid.city && plot == raid.plot)?;
                let owner = self.seats.get(owner.index())?;
                owner
                    .reviews
                    .cities
                    .iter()
                    .any(|r| r.id == raid.city && r.plot == raid.plot && r.priority().is_some())
                    .then_some(raid.sequence)
            })
            .collect()
    }
}

impl NpcOperation {
    pub(in crate::npc) fn at_home(&self, plot: PlotId) -> bool {
        matches!(self, Garrison{home_plot,..} | Relief{home_plot,..} | DefendHome{home_plot,..} if *home_plot == plot)
    }
}

impl crate::npc::MinorSeat {
    pub(in crate::npc) fn review_ownership(&mut self, v: &PlayerView<'_>) {
        self.reviews.cities.retain(|r| {
            if v.own_city(r.id).is_some_and(|c| r.matches(c)) {
                return true;
            }
            self.development.lose_city(r.id);
            self.operations.retain(|op| !op.at_home(r.plot));
            self.activation.defense.remove_home(r.plot);
            false
        });
    }
}
