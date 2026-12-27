use super::City;

impl City {
    pub fn powered_by_project(&self, rules: &c6_rules::CompiledRules) -> bool {
        self.district_activity(rules)
            .is_some_and(|a| a.fully_powered)
    }

    /// Buildings can be completed or pillaged after the last fuel dispatch.
    pub fn required_power(&self, rules: &c6_rules::CompiledRules) -> u16 {
        let lasers = self
            .terrestrial_lasers
            .saturating_mul(c6_rules::SpaceProject::LASER_POWER);
        self.buildings
            .iter_ones()
            .filter(|&i| !self.pillaged_buildings.contains(i))
            .fold(lasers, |load, i| {
                load.saturating_add(rules.buildings[i].power_demand)
            })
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
