use super::City;

impl City {
    pub fn powered_by_project(&self, rules: &c6_rules::CompiledRules) -> bool {
        self.district_activity(rules)
            .is_some_and(|a| a.fully_powered)
    }

    /// The required list stays fixed between power recalculations. Changes
    /// to the same building cancel if it returns to its previous status.
    pub fn power_consumer_changed(&mut self, kind: c6_core::BuildingKind) {
        self.pending_power_changes.0 ^= 1u128 << kind.index();
    }

    pub fn refresh_power_demand(&mut self, rules: &c6_rules::CompiledRules) {
        self.pending_power_changes = Default::default();
        self.power_demand = self.required_power(rules);
    }

    pub fn required_power(&self, rules: &c6_rules::CompiledRules) -> u16 {
        self.power_consumers(rules)
            .fold(self.modifier_power(), |load, b| {
                load.saturating_add(b.power_demand)
            })
    }

    pub fn modifier_power(&self) -> u16 {
        self.terrestrial_lasers
            .saturating_mul(c6_rules::SpaceProject::LASER_POWER)
    }

    pub fn power_consumers<'a>(
        &'a self,
        rules: &'a c6_rules::CompiledRules,
    ) -> impl Iterator<Item = &'a c6_rules::BuildingDef> + 'a {
        let operating = self.buildings.0 & !self.pillaged_buildings.0;
        c6_core::BitMask128(operating ^ self.pending_power_changes.0)
            .iter_ones()
            .map(|i| &rules.buildings[i])
            .filter(|b| b.power_demand > 0)
    }

    pub fn temporary_power(&self) -> u16 {
        self.power_supplied
            .saturating_sub(self.free_power_at_dispatch)
    }

    /// Last dispatch snapshot. The simulator also evaluates live free sources.
    pub fn fully_powered(&self, rules: &c6_rules::CompiledRules) -> bool {
        self.powered_by_project(rules)
            || self.power_supplied.max(self.free_power_at_dispatch) >= self.required_power(rules)
    }
}
