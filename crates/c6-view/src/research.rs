use super::{CivicKind, PlayerView, TechKind, progression};

impl PlayerView<'_> {
    /// Includes the active choice and any completed entries still behind it.
    pub fn tech_queue(&self) -> impl Iterator<Item = TechKind> + '_ {
        self.player.tech_queue()
    }

    pub fn civic_queue(&self) -> impl Iterator<Item = CivicKind> + '_ {
        self.player.civic_queue()
    }

    /// Match-specific base cost and prerequisites, once revealed.
    pub fn technology_node(&self, kind: TechKind) -> Option<c6_sim::state::research::Node> {
        let d = self.rules().techs.get(kind.index())?;
        if d.era == c6_rules::Era::Future {
            self.world.state().research()?;
        }
        let node = self.world.state().technology_node(d);
        (d.era != c6_rules::Era::Future || self.player().technology_revealed(kind, node))
            .then_some(node)
    }
    pub fn civic_node(&self, kind: CivicKind) -> Option<c6_sim::state::research::Node> {
        let d = self.rules().civics.get(kind.index())?;
        if d.era == c6_rules::Era::Future {
            self.world.state().research()?;
        }
        let node = self.world.state().civic_node(d);
        (d.era != c6_rules::Era::Future || self.player().civic_revealed(kind, node)).then_some(node)
    }
    /// Cost in hundredths of science at the current world era.
    pub fn technology_cost(&self, kind: TechKind) -> Option<i32> {
        Some(progression::research_cost_at_speed(
            self.technology_node(kind)?.cost,
            self.rules().tech(kind).era,
            self.world.state().world_era(),
            self.world.state().game_speed(),
        ))
    }
    /// Cost in hundredths of culture at the current world era.
    pub fn civic_cost(&self, kind: CivicKind) -> Option<i32> {
        Some(progression::research_cost_at_speed(
            self.civic_node(kind)?.cost,
            self.rules().civic(kind).era,
            self.world.state().world_era(),
            self.world.state().game_speed(),
        ))
    }

    pub fn available_techs(&self) -> Vec<TechKind> {
        self.iter_available_techs().collect()
    }

    pub fn iter_available_techs(&self) -> impl Iterator<Item = TechKind> + '_ {
        self.rules()
            .techs
            .iter()
            .filter(|t| {
                progression::can_research_tech(self.rules(), self.world.state(), self.actor, t.kind)
            })
            .map(|t| t.kind)
    }

    pub fn available_civics(&self) -> Vec<CivicKind> {
        self.iter_available_civics().collect()
    }

    pub fn iter_available_civics(&self) -> impl Iterator<Item = CivicKind> + '_ {
        self.rules()
            .civics
            .iter()
            .filter(|c| {
                progression::can_research_civic(
                    self.rules(),
                    self.world.state(),
                    self.actor,
                    c.kind,
                )
            })
            .map(|c| c.kind)
    }
}
