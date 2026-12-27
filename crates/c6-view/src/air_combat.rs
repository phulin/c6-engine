use super::*;
impl PlayerView<'_> {
    /// Forecast a conventional air mission without advancing gameplay RNG.
    pub fn forecast_air_strike(
        &self,
        attacker: UnitId,
        plot: PlotId,
    ) -> Option<combat::air::Forecast> {
        combat::air::forecast(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            attacker,
            plot,
        )
    }

    /// Project an observed aircraft's exchange against an owned unit.
    /// Range, attack balance and alternative primary targets are ignored.
    pub fn forecast_air_defense_at(
        &self,
        unit: UnitId,
        opponent: UnitId,
        origin: PlotId,
    ) -> Option<combat::air::DefenseForecast> {
        combat::air::project_defense(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            unit,
            opponent,
            origin,
        )
    }

    /// Hypothetical outgoing exchange, independent of action balance and range.
    pub fn projected_attack(
        &self,
        unit: UnitId,
        mode: AttackMode,
        plot: PlotId,
    ) -> Option<AttackOption> {
        let u = self.own_unit(unit)?;
        let def = self.rules.unit(u.kind);
        if !def.supports_attack_mode(mode) {
            return None;
        }
        let mission = if def.domain == c6_rules::Domain::Air {
            Some(combat::air::project_strike(
                self.rules,
                self.state,
                self.runtime,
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
            combat::projected_target(self.rules, self.state, self.runtime, u, plot)?
        } else {
            self.visible_target(mode, plot)?
        };
        let target_hp = match target {
            combat::CombatTarget::Unit(id) => self.state.units().get(id)?.hp,
            combat::CombatTarget::City(id) => self.state.cities().get(id)?.hp,
            combat::CombatTarget::District(id) => self.state.districts().get(id)?.hp,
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
                combat::forecast_counter(self.rules, self.state, self.runtime, plan, self.actor)
            } else {
                combat::forecast_attack(self.rules, self.state, self.runtime, plan)
            },
        })
    }
}
