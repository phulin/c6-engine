//! Effects that depend on the resource catalog or the state of the host city.
use super::*;
use c6_core::BuildingKind;

pub(super) fn install(r: &mut Ruleset) {
    government_plaza(r);
    // Base district income is separate from adjacency. Shipyards copy both.
    r.districts
        .iter_mut()
        .find(|d| d.key == "royal_navy_dockyard")
        .unwrap()
        .modifiers
        .extend([
            ModifierDef {
                target: TargetKind::City,
                channel: Channel::DistrictYieldFlat,
                predicate: Predicate::All(vec![
                    Predicate::ForeignContinentCity,
                    Predicate::DistrictRole(crate::DistrictRole::Harbor),
                ]),
                op: ModifierOp::AddYields(Yields::whole(0, 0, 2, 0, 0, 0)),
            },
            ModifierDef {
                target: TargetKind::City,
                channel: Channel::LoyaltyPerTurn,
                predicate: Predicate::ForeignContinentCity,
                op: ModifierOp::Add(4),
            },
        ]);
    // Despite its player-cities name this XP2 modifier uses COLLECTION_OWNER.
    r.buildings[BuildingKind::Palace.index()]
        .modifiers
        .push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::CombatStrength,
            predicate: Predicate::Always,
            op: ModifierOp::Add(3),
        });
    let bazaar = r
        .buildings
        .iter_mut()
        .find(|b| b.key == "grand_bazaar")
        .unwrap();
    for (class, channel) in [
        (ResourceClass::Strategic, Channel::ResourceExtraction),
        (ResourceClass::Luxury, Channel::Amenities),
    ] {
        bazaar.modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel,
            predicate: Predicate::Always,
            op: ModifierOp::ResourceDiversity(class, 1),
        });
    }
    r.buildings[BuildingKind::Monument.index()]
        .modifiers
        .push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::YieldFlat,
            predicate: Predicate::CityLoyalty { min: 100, max: 100 },
            op: ModifierOp::AddYields(Yields::whole(0, 0, 0, 0, 1, 0)),
        });
    for (key, channel) in [
        ("mosque", Channel::SpreadCharges),
        ("pagoda", Channel::DiplomaticFavor),
    ] {
        let building = r.buildings.iter_mut().find(|b| b.key == key).unwrap();
        building.modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel,
            predicate: Predicate::Always,
            op: ModifierOp::Add(1),
        });
    }
    r.buildings
        .iter_mut()
        .find(|b| b.key == "palgum")
        .unwrap()
        .modifiers
        .push(ModifierDef {
            target: TargetKind::Plot,
            channel: Channel::YieldFlat,
            predicate: Predicate::FreshWater,
            op: ModifierOp::AddYields(Yields::whole(1, 0, 0, 0, 0, 0)),
        });
    r.buildings
        .iter_mut()
        .find(|b| b.key == "navigation_school")
        .unwrap()
        .modifiers
        .extend([
            ModifierDef {
                target: TargetKind::City,
                channel: Channel::UnitProductionPercent,
                predicate: Predicate::UnitDomain(Domain::Sea),
                op: ModifierOp::AddPercent(25),
            },
            ModifierDef {
                target: TargetKind::City,
                channel: Channel::YieldFlat,
                predicate: Predicate::Always,
                op: ModifierOp::PerCityTerrainPair(
                    crate::Terrain::Coast,
                    Yields::whole(0, 0, 0, 1, 0, 0),
                ),
            },
        ]);
    let grain = ["wheat", "rice", "maize"]
        .into_iter()
        .map(|key| {
            Predicate::PlotResource(
                r.resources
                    .iter()
                    .find(|res| res.key == key)
                    .expect("stock grain")
                    .kind,
            )
        })
        .collect();
    r.buildings[BuildingKind::WaterMill.index()]
        .modifiers
        .push(ModifierDef {
            target: TargetKind::Plot,
            channel: Channel::YieldFlat,
            predicate: Predicate::Any(grain),
            op: ModifierOp::AddYields(Yields::whole(1, 0, 0, 0, 0, 0)),
        });
    r.buildings
        .iter_mut()
        .find(|b| b.key == "gov_faith")
        .unwrap()
        .modifiers
        .push(ModifierDef::flag(
            crate::RuleFlag::FaithMilitaryUnit,
            Predicate::AbilityTags(crate::AbilityTags::LAND),
        ));
    let discount = |domain| ModifierDef {
        target: TargetKind::City,
        channel: Channel::FormationDiscount,
        predicate: Predicate::UnitDomain(domain),
        op: ModifierOp::AddPercent(25),
    };
    for (key, domain) in [("military_academy", Domain::Land), ("seaport", Domain::Sea)] {
        r.buildings
            .iter_mut()
            .find(|b| b.key == key)
            .unwrap()
            .modifiers
            .push(discount(domain));
    }
    r.districts
        .iter_mut()
        .find(|d| d.key == "ikanda")
        .unwrap()
        .modifiers
        .push(discount(Domain::Land));
    let lighthouse = &mut r.buildings[BuildingKind::Lighthouse.index()];
    lighthouse.trade_route_blocker = Some(BuildingKind::Market);
    lighthouse.modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::Housing,
        predicate: Predicate::OnOrAdjacentToCoast,
        op: ModifierOp::Add(2),
    });
    let coast = Predicate::Terrain(Terrain::Coast);
    let sea_resource = Predicate::All(vec![coast.clone(), Predicate::VisibleResource]);
    for (key, predicate, yields) in [
        (
            "marae",
            Predicate::PassableFeature,
            Yields::whole(0, 0, 0, 0, 1, 1),
        ),
        ("lighthouse", coast.clone(), Yields::whole(1, 0, 0, 0, 0, 0)),
        (
            "shipyard",
            Predicate::All(vec![coast.clone(), Predicate::HasNotImproved]),
            Yields::whole(0, 1, 0, 0, 0, 0),
        ),
        ("seaport", coast, Yields::whole(0, 0, 2, 0, 0, 0)),
        (
            "aquarium",
            Predicate::Feature(Feature::Reef),
            Yields::whole(0, 0, 0, 1, 0, 0),
        ),
        (
            "aquarium",
            sea_resource.clone(),
            Yields::whole(0, 0, 0, 1, 0, 0),
        ),
        (
            "zoo",
            Predicate::Any(vec![
                Predicate::Feature(Feature::Rainforest),
                Predicate::Feature(Feature::Marsh),
            ]),
            Yields::whole(0, 0, 0, 1, 0, 0),
        ),
        (
            "stave_church",
            sea_resource,
            Yields::whole(0, 1, 0, 0, 0, 0),
        ),
    ] {
        let def = r
            .buildings
            .iter_mut()
            .find(|b| b.key == key)
            .expect("plot yield building");
        def.modifiers.push(ModifierDef {
            target: TargetKind::Plot,
            channel: Channel::YieldFlat,
            predicate,
            op: ModifierOp::AddYields(yields),
        });
    }
    let fissure = Predicate::OwnedFeatureWithinThree(Feature::GeothermalFissure);
    for (key, channel, predicate, op) in [
        (
            "marae",
            Channel::TourismPerFeature,
            Predicate::HasTech(c6_core::TechKind::Flight),
            ModifierOp::Add(1),
        ),
        (
            "stave_church",
            Channel::DistrictAdjacencyFlat,
            Predicate::DistrictRole(DistrictRole::HolySite),
            ModifierOp::PerAdjacentFeature(Feature::Woods, Yields::whole(0, 0, 0, 0, 0, 1)),
        ),
        (
            "thermal_bath",
            Channel::Amenities,
            fissure.clone(),
            ModifierOp::Add(2),
        ),
        (
            "thermal_bath",
            Channel::TourismFlat,
            fissure,
            ModifierOp::Add(3),
        ),
        (
            "ferris_wheel",
            Channel::TourismFlat,
            Predicate::Always,
            ModifierOp::Add(2),
        ),
        (
            "stadium",
            Channel::TourismFlat,
            Predicate::PopulationAtLeast(10),
            ModifierOp::Add(2),
        ),
        (
            "stadium",
            Channel::TourismFlat,
            Predicate::PopulationAtLeast(20),
            ModifierOp::Add(5),
        ),
        (
            "aquatics_center",
            Channel::TourismFlat,
            Predicate::Always,
            ModifierOp::PerCoastalWonder(2),
        ),
    ] {
        let def = r
            .buildings
            .iter_mut()
            .find(|b| b.key == key)
            .expect("city bonus building");
        def.modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel,
            predicate,
            op,
        });
    }
    let electricity = r
        .techs
        .iter()
        .find(|t| t.key == "electricity")
        .expect("Electricity")
        .kind;
    r.buildings
        .iter_mut()
        .find(|b| b.key == "electronics_factory")
        .expect("Electronics Factory")
        .modifiers
        .push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::YieldFlat,
            predicate: Predicate::HasTech(electricity),
            op: ModifierOp::AddYields(Yields::whole(0, 0, 0, 0, 4, 0)),
        });
}

fn government_plaza(r: &mut Ruleset) {
    use crate::{Grant, Predicate::*, TargetKind::*};
    use Channel::*;
    let effect = |target, channel: Channel, predicate, amount| ModifierDef {
        target,
        channel,
        predicate,
        op: channel.scalar(amount),
    };
    r.districts
        .iter_mut()
        .find(|d| d.role == crate::DistrictRole::Government)
        .unwrap()
        .modifiers
        .push(effect(City, LoyaltyPerTurn, Always, 8));
    // COLLECTION_OWNER is the building's district. AdjustUnitProduction
    // chooses its city interface before its player interface. The separate
    // builder grant listens to every city founded by the player.
    r.buildings
        .iter_mut()
        .find(|b| b.key == "gov_wide")
        .unwrap()
        .modifiers
        .push(effect(City, UnitProductionPercent, Settler, 50));
    let mut add = |key: &str, m| {
        r.buildings
            .iter_mut()
            .find(|b| b.key == key)
            .expect("Government Plaza building")
            .empire_modifiers
            .push(m);
    };
    add("gov_tall", effect(City, Housing, EstablishedTitles(1), 4));
    add("gov_tall", effect(City, Amenities, EstablishedTitles(1), 2));
    add(
        "gov_tall",
        effect(
            City,
            LoyaltyPerTurn,
            Not(Box::new(EstablishedTitles(1))),
            -2,
        ),
    );
    add(
        "gov_wide",
        ModifierDef::grant(Grant::FoundUnit(c6_core::UnitKind::Builder), Always),
    );
    add(
        "gov_conquest",
        ModifierDef {
            target: City,
            channel: LocalYieldPercent,
            predicate: RecentCityCapture(5),
            op: ModifierOp::AddYields(Yields {
                production: 20,
                ..Yields::ZERO
            }),
        },
    );
    add("gov_citystates", effect(Player, LevyDiscount, Always, 50));
    add("gov_citystates", effect(Player, DiplomaticFavor, Always, 3));
    add("gov_citystates", effect(Combat, CombatStrength, Levied, 4));
    add(
        "gov_citystates",
        effect(Player, SuzerainUnitStrength, Always, 4),
    );
    add(
        "gov_faith",
        effect(Unit, FaithOnImprovementPlunder, Always, 15),
    );
    add(
        "gov_faith",
        effect(Unit, FaithOnDistrictPlunder, Always, 30),
    );
    add("gov_military", effect(Unit, PostCombatHeal, Always, 20));
    add(
        "gov_science",
        effect(Player, ProjectChargePercent, Always, 2),
    );
}
