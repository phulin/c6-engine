//! Continuous city-state effects attached by XP2 unique influence bonuses.
use super::*;
use c6_core::{BuildingKind, DistrictKind};

pub(super) fn install(r: &mut Ruleset) {
    use crate::{CityState::*, GreatPersonClass::*};
    use Channel::*;
    use ModifierOp::*;
    use Predicate::*;
    r.global_modifiers.push(ModifierDef::flag(
        crate::RuleFlag::UnlimitedPromotionChoices,
        All(vec![
            ReceivesCityStateBonus(Yerevan),
            UnitType(c6_core::UnitKind::Apostle),
        ]),
    ));
    let mut city = |channel, predicate, op| {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::City,
            channel,
            predicate,
            op,
        })
    };
    for (kind, science) in [
        (crate::WorkKind::Writing, 2),
        (crate::WorkKind::Artifact, 1),
        (crate::WorkKind::Relic, 1),
    ] {
        city(
            WorkYield,
            All(vec![ReceivesCityStateBonus(Anshan), Work(kind)]),
            AddYields(Yields::whole(0, 0, 0, science, 0, 0)),
        );
    }
    city(
        RelicFaithPercent,
        ReceivesCityStateBonus(Kandy),
        AddPercent(50),
    );
    city(
        WonderProductionPercent,
        ReceivesCityStateBonus(Brussels),
        AddPercent(15),
    );
    city(
        ProjectProductionPercent,
        ReceivesCityStateBonus(HongKong),
        AddPercent(20),
    );
    city(
        LocalYieldPercent,
        All(vec![ReceivesCityStateBonus(Geneva), AtPeaceWithAllMajors]),
        AddYields(Yields {
            science: 15,
            ..Yields::ZERO
        }),
    );
    city(
        LocalYieldPercent,
        ReceivesCityStateBonus(Taruga),
        PerImprovedResourceType(
            Some(crate::ResourceClass::Strategic),
            Yields {
                science: 5,
                ..Yields::ZERO
            },
        ),
    );
    city(
        DistrictAdjacencyPercent,
        All(vec![
            DistrictRole(crate::DistrictRole::TheaterSquare),
            ReceivesCityStateBonus(Vilnius),
        ]),
        PerHighestAllianceLevel(50),
    );
    let industrialization = r
        .techs
        .iter()
        .find(|d| d.key == "industrialization")
        .unwrap()
        .kind;
    let production = PerImprovedResourceType(None, Yields::whole(0, 1, 0, 0, 0, 0));
    city(YieldFlat, ReceivesCityStateBonus(Johannesburg), production);
    city(
        YieldFlat,
        All(vec![
            HasTech(industrialization),
            ReceivesCityStateBonus(Johannesburg),
        ]),
        production,
    );
    let seaport = r
        .buildings
        .iter()
        .find(|b| b.key == "seaport")
        .unwrap()
        .kind;
    for building in [BuildingKind::Lighthouse, BuildingKind::Shipyard, seaport] {
        city(
            CityPower,
            All(vec![HasBuilding(building), ReceivesCityStateBonus(Cardiff)]),
            Add(2),
        );
    }
    city(
        Amenities,
        All(vec![
            HasDistrict(DistrictKind::CommercialHub),
            ReceivesCityStateBonus(Muscat),
        ]),
        Add(1),
    );
    city(
        GrowthPercent,
        All(vec![
            HasDistrict(DistrictKind::Campus),
            ReceivesCityStateBonus(Mitla),
        ]),
        AddPercent(15),
    );
    city(
        DistrictYieldFlat,
        All(vec![ReceivesCityStateBonus(NanMadol), OnOrAdjacentToCoast]),
        AddYields(Yields::whole(0, 0, 0, 0, 2, 0)),
    );
    let gold = Yields::whole(0, 0, 1, 0, 0, 0);
    city(
        TradePost,
        All(vec![
            InternationalRoute,
            ReceivesCityStateBonus(BandarBrunei),
        ]),
        AddYields(gold),
    );
    city(
        TradeSent,
        All(vec![InternationalRoute, ReceivesCityStateBonus(Venice)]),
        PerDestinationResource(crate::ResourceClass::Luxury, gold),
    );
    city(
        TradeSent,
        All(vec![CityStateRoute, ReceivesCityStateBonus(Kumasi)]),
        PerOriginSpecialtyDistrict(Yields::whole(0, 0, 1, 0, 2, 0)),
    );
    city(
        TradeSent,
        ReceivesCityStateBonus(Chinguetti),
        PerOriginFollower(Yields::whole(0, 0, 0, 0, 0, 1)),
    );
    city(
        YieldFlat,
        ReceivesCityStateBonus(Singapore),
        PerMajorTradingPartner(Yields::whole(0, 2, 0, 0, 0, 0)),
    );
    let stable = r.buildings.iter().find(|b| b.key == "stable").unwrap().kind;
    for (class, requires) in [
        (
            General,
            Any(vec![
                HasBuilding(BuildingKind::Barracks),
                HasBuilding(stable),
            ]),
        ),
        (Admiral, HasBuilding(BuildingKind::Lighthouse)),
        (Engineer, HasBuilding(BuildingKind::Workshop)),
        (Merchant, HasBuilding(BuildingKind::Market)),
        (Prophet, HasBuilding(BuildingKind::Shrine)),
        (Scientist, HasBuilding(BuildingKind::Library)),
        (Writer, HasBuilding(BuildingKind::Amphitheater)),
        (Artist, HasBuilding(BuildingKind::Amphitheater)),
        (Musician, HasBuilding(BuildingKind::Amphitheater)),
    ] {
        city(
            GreatPersonFlat,
            All(vec![requires, ReceivesCityStateBonus(Bologna)]),
            GreatPersonPoints(class, 1),
        );
    }
    for era in [Always, PlayerEraAtLeast(Era::Industrial)] {
        r.global_modifiers.push(ModifierDef {
            target: TargetKind::Plot,
            channel: YieldFlat,
            predicate: All(vec![
                Terrain(crate::Terrain::Coast),
                era,
                ReceivesCityStateBonus(Auckland),
            ]),
            op: AddYields(Yields::whole(0, 1, 0, 0, 0, 0)),
        });
    }
    r.global_modifiers.push(ModifierDef {
        target: TargetKind::Player,
        channel: LocalYieldPercent,
        predicate: ReceivesCityStateBonus(Antananarivo),
        op: PerEarnedGreatPerson {
            percent: Yields {
                culture: 2,
                ..Yields::ZERO
            },
            cap: 30,
        },
    });
}
