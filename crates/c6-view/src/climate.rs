//! Public climate trends and local effects under the viewer's current sight.
use super::{CityId, PlayerView, PlotId};

impl PlayerView<'_> {
    /// One dispatch with current cities, ongoing projects and reservations.
    /// Pass a legal power-related order to replace the front and simulate
    /// its completion before dispatch. See PowerForecast for timing details.
    pub fn power_forecast(
        &self,
        order: Option<(CityId, c6_state::ProductionItem)>,
    ) -> Option<c6_sim::economy::power::PowerForecast> {
        c6_sim::economy::power::forecast(
            self.rules,
            self.stock_ids,
            self.state,
            self.runtime,
            self.actor,
            order,
        )
    }

    /// Turn of initial ignition. Unseen plots never expose burning or regrowth.
    pub fn fire_started(&self, plot: PlotId) -> Option<u32> {
        if !self.is_visible(plot) || !self.state.board().feature(plot).fire_affected() {
            return None;
        }
        let d = &self.state.climate().disasters;
        d.active_fires
            .iter()
            .rev()
            .map(|&i| &d.history[i])
            .find(|e| e.plot == plot)
            .map(|e| e.turn)
    }
    pub fn lowland(&self, plot: PlotId) -> Option<c6_state::climate::Lowland> {
        self.is_discovered(plot)
            .then(|| self.state.board().lowland(plot))
            .flatten()
    }
    /// Storms currently centered on this visible plot.
    pub fn storms_at(
        &self,
        plot: PlotId,
    ) -> impl Iterator<
        Item = (
            c6_rules::disasters::Source,
            c6_rules::disasters::Severity,
            Option<c6_core::Direction>,
        ),
    > + '_ {
        let weather = &self.state.climate().disasters;
        weather.storms.iter().filter_map(move |storm| {
            let event = &weather.history[storm.history];
            (storm.active && event.current == plot && self.is_visible(plot)).then_some((
                event.source,
                event.severity,
                event.direction,
            ))
        })
    }
    pub fn reactor(&self, city: CityId) -> Option<&c6_state::disasters::Reactor> {
        if self.state.cities().get(city)?.owner != self.actor {
            return None;
        }
        self.state
            .climate()
            .disasters
            .reactors
            .iter()
            .find(|r| r.city == city)
    }
    pub fn drought(&self, plot: PlotId) -> Option<bool> {
        self.is_visible(plot)
            .then(|| self.state.climate().disasters.drought_at(plot))
    }
    pub fn fertility(&self, plot: PlotId) -> Option<c6_core::Yields> {
        self.is_visible(plot)
            .then(|| self.state.climate().disasters.fertility(plot))
    }
    pub fn volcano_active(&self, plot: PlotId) -> Option<bool> {
        if !self.is_discovered(plot) {
            return None;
        }
        self.state
            .climate()
            .disasters
            .volcanoes
            .iter()
            .find(|v| v.plot == plot)
            .map(|v| v.active_since.is_some())
    }
    pub fn flooded(&self, plot: PlotId) -> Option<bool> {
        self.is_visible(plot)
            .then(|| self.state.board().is_flooded(plot))
    }
    pub fn submerged(&self, plot: PlotId) -> Option<bool> {
        self.is_visible(plot)
            .then(|| self.state.board().is_submerged(plot))
    }
    pub fn climate_phase(&self) -> u8 {
        self.state.climate().phase
    }

    pub fn temperature_change(&self) -> f32 {
        self.state
            .climate()
            .temperature_change(self.rules, self.state.game_speed())
    }

    pub fn world_co2(&self) -> i32 {
        self.state
            .climate()
            .total_co2(self.rules, self.state.game_speed())
    }

    pub fn player_co2(&self) -> i32 {
        self.state
            .climate()
            .account(self.actor)
            .map_or(0, |a| a.co2(self.rules, self.state.game_speed(), false))
    }
}
