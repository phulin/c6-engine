use super::*;

/// XP2 applies each production modifier to the multiplier in Q8. Negative
/// percentages also round toward negative infinity when stored.
pub(crate) fn production_bonus_q8(
    rules: &CompiledRules,
    state: &GameState,
    channel: Channel,
    ctx: &EvalContext,
) -> i32 {
    let rounding = if channel == Channel::UnitProductionPercent
        && let Some(kind) = ctx.target_unit_kind
        && let Some(player) = state.players().get(ctx.player)
    {
        let local = ctx
            .city
            .and_then(|id| state.cities().get(id))
            .filter(|c| c.owner == ctx.player)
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
    ) && let Some(city) = ctx.city.and_then(|id| state.cities().get(id))
    {
        use c6_state::{ProductionItem::*, entities::ConstructionRounding};
        let data = &city.construction_rounding;
        let district = |k| ConstructionRounding::for_district(&data.districts, k);
        match (channel, ctx.production) {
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
    rounding
        + matching_modifiers(rules, state, TargetKind::City, channel, ctx)
            .map(|m| match m.def.op {
                ModifierOp::PerTechCompletion(k, pct) => {
                    tech_completions(state, ctx, k) * (pct * 256).div_euclid(100)
                }
                ModifierOp::AddPercent(pct) => (pct * 256).div_euclid(100),
                _ => 0,
            })
            .sum::<i32>()
}
