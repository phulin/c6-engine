//! Monopolies and Corporations mode. Industry effects belong to the
//! purchasing city even when the plot is unworked or changes hands.
use super::*;

pub(super) fn install(r: &mut Ruleset, ids: StockIds) {
    use IndustryEffect::*;
    use ModifierOp::{Add, AddPercent, AddYields, GreatPersonPoints};
    use Predicate::{
        All, Any, CityIndustry, MilitaryUnit, ProducingBuildingIn, UnitEraAtMost, UnitType,
    };
    let merchant = GreatPersonClass::Merchant.unit(r);
    let Some(industry) = &mut r.industry else {
        return;
    };
    // Monopolies gives the Great Merchant a single build charge in
    // addition to the individual’s Great Person activations.
    let merchant = &mut r.units[merchant.expect("Great Merchant").index()];
    merchant.build_charges = true;
    merchant.charges = 1;
    r.improvements[industry.kind.index()].exclusive_builder = Some(ids.builder);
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
    let has = |effect| CityIndustry(Some(effect));
    add(Channel::GrowthPercent, has(Growth), AddPercent(20));
    add(Channel::Housing, has(Growth), Add(3));
    add(
        Channel::UnitProductionPercent,
        All(vec![
            has(Military),
            MilitaryUnit,
            UnitEraAtMost(Era::Information),
        ]),
        AddPercent(30),
    );
    add(
        Channel::UnitProductionPercent,
        All(vec![
            has(Civilian),
            Any(vec![
                UnitType(ids.builder),
                UnitType(ids.settler),
                UnitType(ids.trader),
            ]),
        ]),
        AddPercent(30),
    );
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
            has(Buildings),
            Any(districts.into_iter().map(ProducingBuildingIn).collect()),
        ]),
        AddPercent(30),
    );
    for (effect, percent) in [
        (
            Gold,
            Yields {
                gold: 25,
                ..Default::default()
            },
        ),
        (
            Science,
            Yields {
                science: 15,
                ..Default::default()
            },
        ),
        (
            Faith,
            Yields {
                faith: 25,
                ..Default::default()
            },
        ),
        (
            Culture,
            Yields {
                culture: 20,
                ..Default::default()
            },
        ),
    ] {
        add(Channel::LocalYieldPercent, has(effect), AddYields(percent));
    }
}
