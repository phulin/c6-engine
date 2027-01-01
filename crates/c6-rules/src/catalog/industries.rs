//! Monopolies and Corporations mode. Industry effects belong to the
//! purchasing city even when the plot is unworked or changes hands.
use super::*;
use c6_core::UnitKind;

pub(super) fn install(r: &mut Ruleset) {
    use crate::works::{Collection, Product};
    use IndustryEffect::*;
    use ModifierOp::{Add, AddPercent, AddYields, GreatPersonPoints};
    use Predicate::{All, Any, CityIndustry, IndustryUnit, ProducingBuildingIn};
    for product in Product::ALL {
        let res = &r.resources[product.resource().index()];
        let kind = ProjectKind::new(r.projects.len() as u16);
        if r.content.project_enabled(kind) {
            r.industry
                .as_mut()
                .unwrap()
                .products
                .push((kind, res.kind, product));
        }
        r.projects.push(ProjectDef {
            collection_index: 39 + product as u16,
            prerequisite: None,
            aid_score: 0,
            competition: None,
            repair_outer_defenses: false,
            plant: None,
            prereq_civic: None,
            recapture: None,
            kind,
            key: format!("create_corporation_product_{}", res.key),
            name: format!("Create {} Product", res.name),
            district: c6_core::DistrictKind::CityCenter,
            cost: 500,
            progress_target_percent: None,
            activity: None,
            once_per_player: false,
            citizen_pressure_q8: 0,
            completion_loyalty: 0,
            space: None,
            weapon: None,
            prereq_tech: None,
        });
    }
    let merchant = GreatPersonClass::Merchant.unit(r);
    let Some(industry) = &mut r.industry else {
        return;
    };
    // Monopolies gives the Great Merchant a single build charge in
    // addition to the individual’s Great Person activations.
    let merchant = merchant.expect("Great Merchant");
    r.improvements[industry.corporation.index()].exclusive_builder = Some(merchant);
    let merchant = &mut r.units[merchant.index()];
    merchant.build_charges = true;
    merchant.charges = 1;
    r.improvements[industry.kind.index()].exclusive_builder = Some(UnitKind::Builder);
    // AdjustCityAllMilitaryUnitsProduction checks prerequisites, never
    // the owner's era (even for a unit with no prerequisite). Support
    // formations qualify. The civilian effect has an explicit list.
    industry.unit_effects = r
        .units
        .iter()
        .map(|unit| {
            if [UnitKind::Builder, UnitKind::Settler, UnitKind::Trader].contains(&unit.kind) {
                Some(Civilian)
            } else if unit.formation != FormationClass::Civilian
                && unit
                    .prereq_civic
                    .is_none_or(|k| r.civics[k.index()].era <= Era::Information)
                && unit
                    .prereq_tech
                    .is_none_or(|k| r.techs[k.index()].era <= Era::Information)
            {
                Some(Military)
            } else {
                None
            }
        })
        .collect();
    industry.effects = r
        .resources
        .iter()
        .map(|resource| {
            Some(match resource.key.as_str() {
                "cocoa" | "salt" | "sugar" => Growth,
                "honey" if r.content.maya_gran_colombia => Growth,
                "citrus" | "cotton" | "tobacco" | "ivory" | "whales" => Military,
                "furs" | "olives" => Civilian,
                "gypsum" | "marble" => Buildings,
                "diamonds" | "jade" | "silver" | "truffles" => Gold,
                "mercury" | "tea" | "turtles" => Science,
                "amber" | "dyes" | "incense" | "pearls" => Faith,
                "coffee" | "silk" | "spices" | "wine" => Culture,
                _ => return None,
            })
        })
        .collect();
    let mut add = |channel, predicate, op| {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel,
            predicate,
            op,
        })
    };
    add(
        Channel::GreatPersonFlat,
        CityIndustry(None),
        GreatPersonPoints(GreatPersonClass::Merchant, 1),
    );

    for building in &mut r.buildings {
        if matches!(building.key.as_str(), "stock_exchange" | "seaport") {
            building.collection = Collection::Products;
            building.work_slots = 3;
        }
    }
    // Each Product modifier has SubjectStackLimit=1 per luxury. Other
    // luxuries with the same effect have distinct modifier definitions.
    for effect in [
        Growth, Military, Civilian, Buildings, Gold, Science, Faith, Culture,
    ] {
        let sources = [
            (CityIndustry(Some(effect)), 1, false),
            (Predicate::CityCorporation(effect), 2, false),
        ]
        .into_iter()
        .chain(
            // Keep declaration positions independent of the Honey pack.
            // Only enabled products can be created by an industry project.
            Product::ALL
                .into_iter()
                .filter(|&p| {
                    if p == Product::Honey {
                        effect == Growth
                    } else {
                        industry.effects[p.resource().index()] == Some(effect)
                    }
                })
                .map(|p| (Predicate::CityProduct(p), 1, p == Product::Coffee)),
        );
        for (has, m, coffee) in sources {
            match effect {
                Growth => {
                    add(Channel::GrowthPercent, has.clone(), AddPercent(20 * m));
                    add(Channel::Housing, has, Add(3 * m));
                }
                Military | Civilian => add(
                    Channel::UnitProductionPercent,
                    All(vec![has, IndustryUnit(effect)]),
                    AddPercent(30 * m),
                ),
                Buildings => {
                    use DistrictRole::*;
                    let districts = [
                        Center,
                        Campus,
                        HolySite,
                        CommercialHub,
                        Harbor,
                        IndustrialZone,
                        TheaterSquare,
                        Encampment,
                        Aerodrome,
                        Dam,
                        Government,
                        Spaceport,
                        Neighborhood,
                        DiplomaticQuarter,
                        Preserve,
                        General,
                    ];
                    add(
                        Channel::BuildingProductionPercent,
                        All(vec![
                            has,
                            Any(districts.into_iter().map(ProducingBuildingIn).collect()),
                        ]),
                        AddPercent(30 * m),
                    );
                }
                Gold | Science | Faith | Culture => {
                    let mut y = Yields::ZERO;
                    match effect {
                        Gold => y.gold = 25 * m,
                        Science => y.science = 15 * m,
                        Faith => y.faith = 25 * m,
                        Culture => y.culture = if coffee { 30 } else { 20 * m },
                        _ => unreachable!(),
                    }
                    add(Channel::LocalYieldPercent, has, AddYields(y));
                }
            }
        }
    }
}
