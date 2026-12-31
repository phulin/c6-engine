use super::*;
impl PlayerView<'_> {
    /// Project an observed aircraft's exchange against an owned unit.
    /// Range, attack balance and alternative primary targets are ignored.
    pub fn forecast_air_defense_at(
        &self,
        unit: UnitId,
        opponent: UnitId,
        origin: PlotId,
    ) -> Option<combat::air::DefenseForecast> {
        combat::air::project_defense(self.sim.state(), self.actor, unit, opponent, origin)
    }

    /// Hypothetical outgoing exchange, independent of action balance and range.
    pub fn projected_attack(
        &self,
        unit: UnitId,
        mode: AttackMode,
        plot: PlotId,
    ) -> Option<AttackOption> {
        let u = self.own_unit(unit)?;
        let def = self.rules().unit(u.kind);
        if !def.supports_attack_mode(mode) {
            return None;
        }
        let mission = if def.domain == c6_rules::Domain::Air {
            Some(combat::air::project_strike(
                self.sim.state(),
                self.actor,
                unit,
                mode,
                plot,
            )?)
        } else {
            None
        };
        let target = if let Some(f) = mission {
            f.target
        } else if mode == AttackMode::Theological {
            if plot.index() >= self.plot_count() {
                return None;
            }
            combat::projected_target(self.sim.state(), u, plot)?
        } else {
            self.visible_target(mode, plot)
                .or_else(|| match self.visible_target(AttackMode::Melee, plot)? {
                    target @ combat::CombatTarget::Unit(id)
                        if self.visible_threat(id).is_some_and(|t| {
                            self.rules().unit(t.unit.kind).formation
                                == c6_rules::FormationClass::Support
                        }) =>
                    {
                        Some(target)
                    }
                    _ => None,
                })
                .or_else(|| self.assault_site(plot).map(|s| s.target))?
        };
        let target_hp = match target {
            combat::CombatTarget::Unit(id) => self.sim.state().units().get(id)?.hp,
            combat::CombatTarget::City(id) => self.sim.state().cities().get(id)?.hp,
            combat::CombatTarget::District(id) => self.sim.state().districts().get(id)?.hp,
            combat::CombatTarget::Location(_) => 0,
        };
        let plan = combat::AttackPlan {
            priority: false,
            attacker: unit,
            mode,
            target,
            target_plot: plot,
            defense: Default::default(),
        };
        Some(AttackOption {
            target,
            target_hp,
            mode,
            target_plot: plot,
            forecast: if let Some(f) = mission {
                f.combat
            } else if mode == AttackMode::Theological {
                combat::forecast_counter(self.sim.state(), plan, self.actor)
            } else {
                combat::forecast_attack(self.sim.state(), plan)
            },
        })
    }
}
