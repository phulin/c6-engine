use super::{CivicKind, PlayerView, TechKind, progression};

impl PlayerView<'_> {
    pub fn research_tourism(&self, tech: TechKind) -> i32 {
        let s = self.sim.state();
        self.owned_cities()
            .flat_map(|(_, c)| &c.territory)
            .filter_map(|&plot| {
                let k = s.board().improvement(plot)?;
                // The Mine has a zero TourismScalingFactor.
                if k == c6_core::ImprovementKind::Mine {
                    return None;
                }
                let d = s.rules().improvement(k);
                [
                    d.food_tourism_tech,
                    d.culture_tourism_tech,
                    d.faith_tourism_tech,
                ]
                .contains(&Some(tech))
                .then(|| progression::culture::improvement_tourism_source(s, plot, k))
            })
            .sum()
    }

    /// Includes the active choice and any completed entries still behind it.
    pub fn tech_queue(&self) -> impl Iterator<Item = TechKind> + '_ {
        self.player.tech_queue()
    }

    /// Match-specific base cost and prerequisites, once revealed.
    pub fn technology_node(&self, kind: TechKind) -> Option<c6_sim::state::research::Node> {
        let d = self.rules().techs.get(kind.index())?;
        if d.era == c6_rules::Era::Future {
            self.sim.state().research()?;
        }
        let node = self.sim.state().technology_node(d);
        (d.era != c6_rules::Era::Future
            || matches!(
                self.player.kind,
                c6_sim::state::PlayerKind::CityState | c6_sim::state::PlayerKind::FreeCities
            )
            || self.player().technology_revealed(kind, node))
        .then_some(node)
    }
    pub fn civic_node(&self, kind: CivicKind) -> Option<c6_sim::state::research::Node> {
        let d = self.rules().civics.get(kind.index())?;
        if d.era == c6_rules::Era::Future {
            self.sim.state().research()?;
        }
        let node = self.sim.state().civic_node(d);
        (d.era != c6_rules::Era::Future
            || matches!(
                self.player.kind,
                c6_sim::state::PlayerKind::CityState | c6_sim::state::PlayerKind::FreeCities
            )
            || self.player().civic_revealed(kind, node))
        .then_some(node)
    }
    /// Cost in hundredths of science at the current world era.
    pub fn technology_cost(&self, kind: TechKind) -> Option<i32> {
        Some(progression::research_cost_at_speed(
            self.technology_node(kind)?.cost,
            self.rules().tech(kind).era,
            self.sim.state().world_era(),
            self.sim.state().game_speed(),
        ))
    }
    /// Cost in hundredths of culture at the current world era.
    pub fn civic_cost(&self, kind: CivicKind) -> Option<i32> {
        Some(progression::research_cost_at_speed(
            self.civic_node(kind)?.cost,
            self.rules().civic(kind).era,
            self.sim.state().world_era(),
            self.sim.state().game_speed(),
        ))
    }

    pub fn iter_available_techs(&self) -> impl Iterator<Item = TechKind> + '_ {
        self.rules()
            .techs
            .iter()
            .filter(|t| progression::can_research_tech(self.sim.state(), self.actor, t.kind))
            .map(|t| t.kind)
    }

    pub fn iter_available_civics(&self) -> impl Iterator<Item = CivicKind> + '_ {
        self.rules()
            .civics
            .iter()
            .filter(|c| progression::can_research_civic(self.sim.state(), self.actor, c.kind))
            .map(|c| c.kind)
    }
}
