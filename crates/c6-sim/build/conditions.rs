//! Lower boolean expressions before play. Identical expressions share one
//! branch. The leaf tests use the same implementation as previews and grants.
use c6_rules::{Channel, CompiledModifier, Predicate, TargetKind};
use std::fmt::Write;

#[derive(Default)]
pub struct Conditions(Vec<String>);

impl Conditions {
    pub fn index(&mut self, expr: String) -> usize {
        if let Some(i) = self.0.iter().position(|e| *e == expr) {
            return i;
        }
        self.0.push(expr);
        self.0.len() - 1
    }

    pub fn emit(self, out: &mut String) {
        out.push_str("impl Evaluation<'_> { fn test(&self, check: u16, m: &CompiledModifier) -> bool { match check {\n");
        for (i, expr) in self.0.iter().enumerate() {
            let expr = expr
                .strip_prefix('(')
                .and_then(|s| s.strip_suffix(')'))
                .unwrap_or(expr);
            writeln!(out, "{i} => {expr},").unwrap();
        }
        out.push_str("_ => unreachable!(), } } }\n");
    }
}

pub fn condition(p: &Predicate) -> String {
    use Predicate::*;
    match p {
        Always => "true".into(),
        Not(inner) => format!("!({})", condition(inner)),
        All(ps) | Any(ps) => {
            let all = matches!(p, All(_));
            if ps.is_empty() {
                return all.to_string();
            }
            let terms = ps.iter().map(condition).collect::<Vec<_>>();
            format!("({})", terms.join(if all { " && " } else { " || " }))
        }
        _ => format!("self.fact(&Predicate::{}).unwrap_or(false)", literal(p)),
    }
}

// Only invariant prerequisites may suppress a row on installation. In
// particular, the inland exceptions depend on the plot supplied at query time.
pub fn gate(m: &CompiledModifier) -> String {
    use Predicate::*;
    use TargetKind::*;
    let d = &m.def;
    let city = d.target == City;
    let require = || "self.requirements(m)".to_string();
    if city && super::channels::fixed_sources(d.channel) {
        return require();
    }
    match &d.predicate {
        All(parts) if matches!(d.target, City | Plot | Player) => {
            let mut terms = Vec::new();
            for p in parts {
                let check = match p {
                    GoldenDedication(_) => condition(p),
                    InWonderCity(_) if city || d.target == Plot => condition(p),
                    ReceivesCityStateBonus(k)
                        if *k == c6_rules::CityState::Auckland
                            || city && *k == c6_rules::CityState::NanMadol =>
                    {
                        format!(
                            "self.state.has_city_state_bonus(self.owner(),c6_rules::CityState::{k:?})"
                        )
                    }
                    CityStatePlayer | CityStateOfCategory(_) if city => condition(&CityStatePlayer),
                    HasBuilding(_)
                    | HasTech(_)
                    | Retired(_)
                    | EstablishedPromotion(_)
                    | ReceivesCityStateBonus(_)
                        if city && super::settled(p) =>
                    {
                        condition(p)
                    }
                    _ => continue,
                };
                terms.push(check);
            }
            if !terms.is_empty() {
                return terms.join(" && ");
            }
        }
        MajorHandicap { .. } if city => {
            return "self.player.is_some_and(|p|p.kind == PlayerKind::Major)".into();
        }
        EstablishedPromotion(_) if city && d.channel == Channel::GrowthPercent => return require(),
        InWonderCity(_) | Retired(_) | HasCivic(_) if city && d.channel == Channel::TourismFlat => {
            return require();
        }
        _ => {}
    }
    "true".into()
}

fn literal(p: &Predicate) -> String {
    use Predicate::*;
    macro_rules! typed {
        ($($kind:path => $($name:ident),+;)+) => {
            match p {
                $($($name(k) => format!("{}({}::{k:?})",stringify!($name),stringify!($kind)),)+)+
                MajorHandicap{human,min,max} => format!("MajorHandicap{{human:{human},min:c6_rules::Difficulty::{min:?},max:c6_rules::Difficulty::{max:?}}}"),
                TrainingClass{class,first,last} => format!("TrainingClass{{class:c6_rules::UnitClass::{class:?},first:c6_rules::Era::{first:?},last:c6_rules::Era::{last:?}}}"),
                WonderEraBetween(a,b) => format!("WonderEraBetween(c6_rules::Era::{a:?},c6_rules::Era::{b:?})"),
                NearWonder(k,r) => format!("NearWonder(c6_core::WonderKind::{k:?},{r})"),
                CityTerrainCount(t,n) => format!("CityTerrainCount(c6_rules::Terrain::{t:?},{n})"),
                AbilityTags(tags) => format!("AbilityTags(c6_rules::AbilityTags::from_bits({}))",tags.bits()),
                // Unit variants and integer or boolean fields are already Rust literals.
                _ => format!("{p:?}"),
            }
        };
    }
    typed! {
        c6_core::DistrictKind => AdjacentDistrict, DistrictNearShallowWater, HasDistrict, ProducingDistrictType;
        c6_core::BuildingKind => HasBuilding, HasExactBuilding, ProducingBuilding;
        c6_core::ImprovementKind => AdjacentImprovement, Improvement, ReplacingImprovement;
        c6_core::ResourceKind => PlotResource;
        c6_core::UnitKind => UnitType, NearbyFriendlyUnit;
        c6_core::WonderKind => InWonderCity;
        c6_core::TechKind => HasTech;
        c6_core::CivicKind => HasCivic;
        c6_rules::Era => OpponentEraAtLeast, PlayerEraAtLeast, UnitEraAtMost, WonderEraAtMost;
        c6_rules::Age => Age, OpponentAge;
        c6_rules::Dedication => GoldenDedication;
        c6_rules::GovernorKind => EstablishedGovernor;
        c6_rules::GovernorPromotion => EstablishedPromotion;
        c6_rules::DistrictRole => DistrictRole, ProducingBuildingIn, ProducingDistrict;
        c6_rules::Feature => Feature, AdjacentFeature, OwnedFeatureWithinThree;
        c6_rules::Terrain => Terrain, AdjacentTerrain;
        c6_rules::UnitClass => PromotionClass, UnitClass, CombatVsUnitClass;
        c6_rules::Domain => CombatVsDomain, UnitDomain;
        c6_rules::MilitaryFormation => Formation;
        c6_rules::AttackMode => CombatMethod;
        c6_rules::ResourceClass => ImprovedResource;
        c6_rules::CityState => ReceivesCityStateBonus, SuzerainOf;
        c6_rules::CityStateCategory => CityStateOfCategory;
        c6_rules::GreatPersonClass => GpClass;
        c6_rules::great_people::actions::Legacy => Retired;
    }
}
