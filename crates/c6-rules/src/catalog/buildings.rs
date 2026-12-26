//! Effects that depend on the resource catalog or the state of the host city.
use super::*;

pub(super) fn install(r: &mut Ruleset, ids: StockIds) {
    r.buildings[ids.monument.index()]
        .modifiers
        .push(ModifierDef {
            target: TargetKind::City,
            channel: Channel::YieldFlat,
            predicate: Predicate::CityLoyalty { min: 100, max: 100 },
            op: ModifierOp::AddYields(Yields::whole(0, 0, 0, 0, 1, 0)),
        });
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
    r.buildings[ids.water_mill.index()]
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
            Predicate::All(vec![
                Predicate::MilitaryAbilityClass,
                Predicate::UnitDomain(Domain::Land),
            ]),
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
    let lighthouse = &mut r.buildings[ids.lighthouse.index()];
    lighthouse.trade_route_blocker = Some(ids.market);
    lighthouse.modifiers.push(ModifierDef {
        target: TargetKind::City,
        channel: Channel::Housing,
        predicate: Predicate::OnOrAdjacentToCoast,
        op: ModifierOp::Add(2),
    });
    let coast = Predicate::Terrain(Terrain::Coast);
    let sea_resource = Predicate::All(vec![coast.clone(), Predicate::VisibleResource]);
    for (key, predicate, yields) in [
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
