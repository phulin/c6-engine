use super::{PlayerView, PlotId};

impl PlayerView<'_> {
    pub fn lowland(&self, plot: PlotId) -> Option<c6_sim::state::climate::Lowland> {
        self.is_discovered(plot)
            .then(|| self.sim.state().board().lowland(plot))
            .flatten()
    }
    /// Active storms covering this plot. XP2 reveals a storm as soon as
    /// any plot in its current footprint has been discovered. Restrict the
    /// query to discovered plots, including those now under fog.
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
            .active_storms_at(plot)
            .filter(move |_| self.is_discovered(plot))
            .map(|event| (event.source, event.severity, event.direction))
    }

    pub fn submerged(&self, plot: PlotId) -> Option<bool> {
        self.is_visible(plot)
            .then(|| self.sim.state().board().is_submerged(plot))
    }
}
