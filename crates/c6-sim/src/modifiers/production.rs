use super::*;

impl Evaluation<'_> {
    /// XP2 rounds each production modifier down to Q8, including penalties.
    pub(crate) fn production_bonus_q8(&self, channel: Channel) -> i32 {
        let (rules, state) = (self.state.rules(), self.state);
        let rounding = if channel == Channel::UnitProductionPercent
            && let Some(kind) = self.target
            && let Some(player) = self.player
        {
            let local = self
                .city
                .filter(|c| c.owner == self.owner())
                .map_or(0, |city| {
                    let industry = match rules
                        .industry
                        .as_ref()
                        .and_then(|m| m.unit_effects[kind.index()])
                    {
                        Some(c6_rules::IndustryEffect::Military) => city.industry_rounding.military,
                        Some(c6_rules::IndustryEffect::Civilian) => city.industry_rounding.civilian,
                        _ => 0,
                    };
                    if rules.unit(kind).formation == c6_rules::FormationClass::Civilian {
                        industry
                    } else {
                        industry + city.construction_rounding.military
                    }
                });
            player.unit_production_rounding_q8(kind) + local
        } else if matches!(
            channel,
            Channel::DistrictProductionPercent | Channel::BuildingProductionPercent
        ) && let Some(city) = self.city
        {
            use crate::state::{ProductionItem::*, entities::ConstructionRounding};
            let data = &city.construction_rounding;
            let district =
                |k| data.all_districts + ConstructionRounding::for_district(&data.districts, k);
            match (channel, self.production) {
                (Channel::BuildingProductionPercent, Some(Building(k) | RepairBuilding(k))) => {
                    ConstructionRounding::for_district(&data.buildings, rules.building(k).district)
                }
                (Channel::DistrictProductionPercent, Some(District { kind, .. })) => district(kind),
                (Channel::DistrictProductionPercent, Some(RepairDistrict(id))) => {
                    state.districts().get(id).map_or(0, |d| district(d.kind))
                }
                _ => 0,
            }
        } else {
            0
        };
        let bonus = |m: &CompiledModifier| match m.def.op {
            ModifierOp::PerTechCompletion(k, pct) => {
                self.tech_completions(k) * (pct * 256).div_euclid(100)
            }
            ModifierOp::AddPercent(pct) => (pct * 256).div_euclid(100),
            _ => 0,
        };
        let percent = if let Some(table) = self.city_table() {
            table.live(self, channel).map(bonus).sum::<i32>()
        } else {
            self.matching(TargetKind::City, channel).map(bonus).sum()
        };
        rounding + percent
    }
}
