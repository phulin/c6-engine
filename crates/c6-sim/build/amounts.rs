//! Numeric expressions used by both installed channels and hypothetical queries.
use super::*;
use c6_rules::ModifierOp::*;

pub(super) fn scalar(m: &CompiledModifier) -> Option<String> {
    let expression = match m.def.op {
        ResourceDiversity(class, n) => format!(
            "{n} * improved_types(self, Some(c6_rules::ResourceClass::{class:?})).count() as i32"
        ),
        PerCompletedDistrict(role, n) => {
            format!("{n} * self.completed_count(c6_rules::DistrictRole::{role:?})")
        }
        PerCoastalWonder(n) => {
            format!("{n} * self.city.map_or(0,|c|coastal_wonders(self.state,c).count() as i32)")
        }
        PerHighestAllianceLevel(n) => format!("{n} * self.highest_alliance()"),
        PerTechCompletion(k, pct) => {
            format!("self.tech_completions(c6_core::TechKind::{k:?}) * {pct}")
        }
        HandicapScale { .. } => amount(m).unwrap(),
        _ => return amount(m).map(|x| format!("total=total.saturating_add({x});")),
    };
    Some(format!("total+={expression};"))
}

pub(super) fn income(m: &CompiledModifier) -> Option<String> {
    let trade = m.def.channel == Channel::TradeSent;
    let expression = match m.def.op {
        AddYields(y) => format!("total+={y:?};"),
        HandicapYields { origin, step } => {
            format!("total+=self.handicap_yields({},{step:?});", origin as i32)
        }
        PerReligion(metric, y) => {
            use c6_rules::ReligionMetric::*;
            let metric = match metric {
                District(k) => format!("District(c6_rules::DistrictRole::{k:?})"),
                _ => format!("{metric:?}"),
            };
            format!(
                "total+=({y:?}).scale_percent(religion.scale_percent(self.state,self.owner(),c6_rules::ReligionMetric::{metric})-100);"
            )
        }
        PerSpecialtyDistrict(y) if trade => {
            format!("total+=self.destination_specialties(observed,{y:?});")
        }
        PerOriginSpecialtyDistrict(y) | PerSpecialtyDistrict(y) => {
            format!("total+=self.origin_specialties({trade},{y:?});")
        }
        PerDestinationResource(c, y) if trade => format!(
            "total+=self.destination_resource(&mut deposits,c6_rules::ResourceClass::{c:?},{y:?});"
        ),
        PerDestinationResource(c, y) | PerOriginResource(c, y) => {
            format!("total+=self.origin_resource(c6_rules::ResourceClass::{c:?},{y:?});")
        }
        PerFlatOriginTerrain(t, y) => format!(
            "total+=self.assigned_income(false,{y:?},|b,p| b.terrain(p)==c6_rules::Terrain::{t:?} && !b.is_hills(p));"
        ),
        PerDestinationImprovement(k, y) => format!(
            "total+=self.assigned_income({trade},{y:?},|b,p| b.improvement(p)==Some(c6_core::ImprovementKind::{k:?}));"
        ),
        PerAdjacentFeature(f, y) => format!(
            "total+=self.adjacent_income({y:?},|b,p|b.feature(p)==c6_rules::Feature::{f:?});"
        ),
        PerAdjacentTerrain(t, y) => format!(
            "total+=self.adjacent_income({y:?},|b,p|b.terrain(p)==c6_rules::Terrain::{t:?});"
        ),
        PerImprovedResourceType(c, y) => {
            let class = c.map_or_else(
                || "None".into(),
                |c| format!("Some(c6_rules::ResourceClass::{c:?})"),
            );
            format!("total+=self.per_improved_resource_type({class},{y:?});")
        }
        PoweredBuildingBonus(n) => format!("total+=self.powered_bonus({n});"),
        PerMajorTradingPartner(y) => format!("total+=self.per_major_trading_partner({y:?});"),
        PerOriginFollower(y) => format!("total+=self.per_origin_follower({y:?});"),
        TradeProgressDifference(n) => format!("total+=self.trade_progress_difference({n:?});"),
        PerEarnedGreatPerson { percent, cap } => {
            format!("total+=self.per_earned_great_person({percent:?},{cap:?});")
        }
        PerCityTerrainPair(t, y) => {
            format!("total+=self.per_city_terrain_pair(c6_rules::Terrain::{t:?},{y:?});")
        }
        PerTerritoryTerrain(t, y) => {
            format!("total+=self.per_territory_terrain(c6_rules::Terrain::{t:?},{y:?});")
        }
        PerForeignRoutePassingThrough(y) => {
            format!("total+=self.per_foreign_route_passing_through({y:?});")
        }
        PerPopulation(y) => format!("total+=self.per_population({y:?});"),
        PerEnvoy(y) => format!("total+=self.per_envoy({y:?});"),
        PerSuzerainty(y) => format!("total+=self.per_suzerainty({y:?});"),
        PerAdjacentTerrainPair(t, y) => {
            format!("total+=self.per_adjacent_terrain_pair(c6_rules::Terrain::{t:?},{y:?});")
        }
        PerWonder(y) => format!("total+=self.per_wonder({y:?});"),
        _ => return None,
    };
    Some(expression)
}
