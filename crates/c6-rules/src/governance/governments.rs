//! GovernmentModifiers and the independently selectable POLICY_GOV_* rows.
//! Only the shared part follows a player into a different government.
use super::{Yields, trade};
use crate::{
    AbilityTags as Tags, BuildingDef, Channel::*, ModifierDef, ModifierOp::*, Predicate::*,
    TargetKind::*,
};
use c6_core::{BuildingKind, DistrictKind};

fn effect(
    target: crate::TargetKind,
    channel: crate::Channel,
    predicate: crate::Predicate,
    op: crate::ModifierOp,
) -> ModifierDef {
    ModifierDef {
        target,
        channel,
        predicate,
        op,
    }
}

pub(super) fn legacy(key: &str, buildings: &[BuildingDef]) -> Vec<ModifierDef> {
    match key {
        "autocracy" => {
            let yields = AddYields(Yields::whole(1, 1, 1, 1, 1, 1));
            let mut rows = vec![effect(
                City,
                YieldFlat,
                HasBuilding(BuildingKind::Palace),
                yields.clone(),
            )];
            for tier in 1..=3 {
                let options = buildings
                    .iter()
                    .filter(|b| b.government_tier == tier && !b.unique)
                    .map(|b| HasBuilding(b.kind))
                    .collect();
                rows.push(effect(City, YieldFlat, Any(options), yields.clone()));
            }
            for b in buildings
                .iter()
                .filter(|b| matches!(b.key.as_str(), "consulate" | "chancery"))
            {
                rows.push(effect(City, YieldFlat, HasBuilding(b.kind), yields.clone()));
            }
            rows
        }
        "oligarchy" => vec![effect(
            Combat,
            CombatStrength,
            AbilityTags(
                Tags::MELEE
                    .or(Tags::MONK)
                    .or(Tags::ANTI_CAVALRY)
                    .or(Tags::NAVAL_MELEE),
            ),
            Add(4),
        )],
        "classical_republic" => vec![
            effect(City, Amenities, SpecialtyDistricts(1), Add(1)),
            effect(City, Housing, SpecialtyDistricts(1), Add(1)),
        ],
        "monarchy" => vec![
            effect(
                City,
                Housing,
                HasBuilding(BuildingKind::AncientWalls),
                Add(1),
            ),
            effect(
                City,
                Housing,
                HasBuilding(BuildingKind::MedievalWalls),
                Add(1),
            ),
            effect(
                City,
                Housing,
                HasBuilding(BuildingKind::RenaissanceWalls),
                Add(1),
            ),
            effect(
                City,
                DiplomaticFavor,
                HasBuilding(BuildingKind::RenaissanceWalls),
                Add(2),
            ),
        ],
        "theocracy" => vec![
            effect(Unit, TheologicalStrength, ReligiousUnit, Add(5)),
            effect(
                City,
                YieldFlat,
                EstablishedTitles(1),
                PerPopulation(Yields {
                    faith: 50,
                    ..Yields::ZERO
                }),
            ),
        ],
        "merchant_republic" => vec![effect(
            City,
            LocalYieldPercent,
            EstablishedTitles(1),
            AddYields(Yields {
                gold: 10,
                ..Yields::ZERO
            }),
        )],
        "fascism" => vec![
            effect(
                Combat,
                CombatStrength,
                All(vec![CombatAttacking, AbilityTags(Tags::MILITARY)]),
                Add(5),
            ),
            // The stock Overall row is positive. Combat adds it to 100.
            effect(Player, WearinessPercent, Always, AddPercent(20)),
        ],
        "communism" => vec![effect(
            City,
            YieldFlat,
            EstablishedTitles(1),
            PerPopulation(Yields {
                production: 60,
                ..Yields::ZERO
            }),
        )],
        "democracy" => trade::effects(key),
        _ => Vec::new(),
    }
}

pub(super) fn active(key: &str, buildings: &[BuildingDef]) -> Vec<ModifierDef> {
    let mut rows = legacy(key, buildings);
    let science = |amount| {
        effect(
            City,
            LocalYieldPercent,
            Always,
            AddYields(Yields {
                science: amount,
                ..Yields::ZERO
            }),
        )
    };
    let production = AddYields(Yields {
        production: 10,
        ..Yields::ZERO
    });
    let bonus = match key {
        // BuildQueue multiplies player government bonuses separately from
        // city modifiers, and omits them from GetTurnsLeft.
        "autocracy" => effect(Player, WonderProductionPercent, Always, AddPercent(10)),
        "oligarchy" => effect(Unit, ExperiencePercent, Always, AddPercent(20)),
        "classical_republic" => effect(Player, GreatPersonPointsPercent, Always, AddPercent(15)),
        "monarchy" => effect(Player, InfluencePercent, Always, AddPercent(50)),
        "theocracy" => effect(City, FaithPurchaseDiscount, Always, AddPercent(15)),
        "merchant_republic" => effect(Player, DistrictProductionPercent, Always, AddPercent(15)),
        "fascism" => effect(Player, UnitProductionPercent, Always, AddPercent(50)),
        "communism" => science(10),
        "democracy" => effect(City, PurchaseDiscountPercent, Always, AddPercent(15)),
        "corporate_libertarianism" => {
            rows.extend([
                effect(City, ResourceExtraction, Always, Add(1)),
                effect(
                    City,
                    LocalYieldPercent,
                    HasDistrict(DistrictKind::CommercialHub),
                    production.clone(),
                ),
                effect(
                    City,
                    LocalYieldPercent,
                    HasDistrict(DistrictKind::Encampment),
                    production,
                ),
            ]);
            science(-10)
        }
        "digital_democracy" => {
            rows.extend([
                effect(City, Amenities, Always, Add(2)),
                effect(
                    City,
                    YieldFlat,
                    Always,
                    PerSpecialtyDistrict(Yields::whole(0, 0, 0, 0, 2, 0)),
                ),
            ]);
            effect(Combat, CombatStrength, AbilityTags(Tags::MILITARY), Add(-3))
        }
        "synthetic_technocracy" => {
            rows.extend([
                effect(City, ProjectProductionPercent, Always, AddPercent(30)),
                effect(City, CityPower, Always, Add(3)),
            ]);
            effect(Player, TourismPercent, Always, AddPercent(-10))
        }
        _ => return rows,
    };
    rows.push(bonus);
    rows
}
