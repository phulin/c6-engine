use super::{PlayerView, PlotId};

impl PlayerView<'_> {
    pub fn lowland(&self, plot: PlotId) -> Option<c6_sim::state::climate::Lowland> {
        self.is_discovered(plot)
            .then(|| self.sim.state().board().lowland(plot))
            .flatten()
    }
    /// Discovering any part of a storm reveals its current footprint.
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
        self.sim
            .state()
            .active_storms_at(plot, self.player)
            .map(|event| (event.source, event.severity, event.direction))
    }

    pub fn drought_at(&self, plot: PlotId) -> bool {
        plot.index() < self.plot_count()
            && self
                .sim
                .state()
                .climate()
                .disasters
                .droughts
                .iter()
                .any(|d| {
                    d.active
                        && d.plots.contains(&plot)
                        && d.plots
                            .iter()
                            .any(|&p| p.is_some() && self.is_discovered(p))
                })
    }

    pub fn submerged(&self, plot: PlotId) -> Option<bool> {
        self.is_visible(plot)
            .then(|| self.sim.state().board().is_submerged(plot))
    }
}
