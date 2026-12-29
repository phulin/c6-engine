use super::City;

impl City {
    pub fn powered_by_project(&self, rules: &c6_rules::CompiledRules) -> bool {
        self.district_activity(rules)
            .is_some_and(|a| a.fully_powered)
    }

    /// Buildings can be completed or pillaged after the last fuel dispatch.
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
        self.buildings
            .iter_ones()
            .filter(|&i| !self.pillaged_buildings.contains(i))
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
