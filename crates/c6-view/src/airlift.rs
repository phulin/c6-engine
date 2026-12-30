//! Player-directed air transport and precision attacks. These are
//! explicit commands, independent of standard combat target selection.
use super::*;

impl PlayerView<'_> {
    /// Predict which base will actually receive the flight, including
    /// a return to a docked carrier with a free city slot.
    pub fn forecast_air_order(&self, order: combat::air::Order) -> Option<combat::air::Placement> {
        combat::air::forecast_order(self.rules, self.state, self.actor, order)
    }

    /// Occupied and total slots, including deployed patrols.
    pub fn carrier_capacity(&self, carrier: UnitId) -> Option<(i32, i32)> {
        combat::air::carrier_capacity(self.rules, self.state, self.actor, carrier)
    }

    /// The stock picker checks the departure district for occupation.
    /// Use can_order_aircraft to check an explicit order before issuing it.
    pub fn iter_rebase_targets(
        &self,
        unit: UnitId,
    ) -> impl Iterator<Item = c6_sim::state::air::Base> + '_ {
        combat::air::rebase_targets(self.rules, self.state, self.actor, unit)
    }

    /// Legal deployment requests. A spent fighter starts intercepting on its
    /// current tile. Use forecast_air_order for the resulting position.
    pub fn iter_patrol_targets(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        combat::air::patrol_targets(self.rules, self.state, self.actor, unit)
    }

    pub fn can_airlift(&self, unit: UnitId, to: PlotId) -> bool {
        movement::airlift::Flight::Airlift.can_land(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            unit,
            to,
        )
    }

    /// The airport picker excludes city centers and nearby runways.
    /// Explicit destinations are tested separately by can_airlift.
    pub fn iter_airlift_targets(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        let geom = self.state.board().geometry();
        self.owned_cities()
            .flat_map(|(_, city)| city.districts.iter())
            .filter_map(move |&id| self.state.districts().get(id))
            .filter(move |d| self.rules.district(d.kind).role == c6_rules::DistrictRole::Aerodrome)
            .flat_map(move |d| geom.neighborhood(d.plot, 1))
            .filter(move |&to| {
                movement::airlift::Flight::Airlift.listed(
                    self.rules,
                    self.state,
                    self.runtime,
                    self.actor,
                    unit,
                    to,
                )
            })
    }

    pub fn can_paradrop(&self, unit: UnitId, to: PlotId) -> bool {
        movement::airlift::Flight::Paradrop.can_land(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            unit,
            to,
        )
    }

    pub fn iter_paradrop_targets(&self, unit: UnitId) -> impl Iterator<Item = PlotId> + '_ {
        self.own_unit(unit).into_iter().flat_map(move |u| {
            self.state
                .board()
                .geometry()
                .neighborhood(u.plot, movement::airlift::LONG_RANGE as u16)
                .filter(move |&p| self.can_paradrop(unit, p))
        })
    }

    pub fn forecast_priority_target(&self, attacker: UnitId, plot: PlotId) -> Option<AttackOption> {
        let plan = combat::prepare_priority_target(
            self.rules,
            self.state,
            self.runtime,
            self.actor,
            attacker,
            plot,
        )
        .ok()?;
        let combat::CombatTarget::Unit(id) = plan.target else {
            return None;
        };
        Some(AttackOption {
            target: plan.target,
            target_hp: self.state.units().get(id)?.hp,
            mode: plan.mode,
            target_plot: plot,
            forecast: combat::forecast_attack(self.rules, self.state, self.runtime, plan),
        })
    }

    pub fn iter_priority_targets(
        &self,
        attacker: UnitId,
    ) -> impl Iterator<Item = AttackOption> + '_ {
        self.own_unit(attacker)
            .into_iter()
            .filter(|u| self.rules.unit(u.kind).flags.bypass_combat)
            .flat_map(move |u| {
                let range = combat::attack_range(
                    self.rules,
                    self.state,
                    self.runtime,
                    u,
                    AttackMode::Ranged,
                );
                self.state
                    .board()
                    .geometry()
                    .neighborhood(
                        combat::air::position(self.rules, self.state, u),
                        range as u16,
                    )
                    .filter_map(move |p| self.forecast_priority_target(attacker, p))
            })
    }
}
