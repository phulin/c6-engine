//! Stock XP2 Golden and Heroic Age modifiers.
use super::*;

pub(super) fn install(r: &mut Ruleset) {
    use Channel::*;
    use Dedication::*;
    use ModifierOp::*;
    use Predicate::{All, Always, Any, GoldenDedication, UnitType};
    use TargetKind::*;
    let unit = |key: &str| UnitType(r.units.iter().find(|u| u.key == key).unwrap().kind);
    let religious = Any(vec![
        unit("missionary"),
        unit("apostle"),
        unit("inquisitor"),
    ]);
    // Other land civilian tags are already faith purchases or untrainable.
    let civilian = Any(vec![
        unit("settler"),
        unit("builder"),
        unit("trader"),
        unit("archaeologist"),
    ]);
    r.global_modifiers.push(ModifierDef::flag(
        crate::RuleFlag::FaithUnit,
        All(vec![GoldenDedication(Monumentality), civilian]),
    ));
    let mut add = |d, target, channel, predicate, op| {
        let predicate = if predicate == Always {
            GoldenDedication(d)
        } else {
            All(vec![GoldenDedication(d), predicate])
        };
        r.global_modifiers.push(ModifierDef {
            target,
            channel,
            predicate,
            op,
        });
    };
    add(FreeInquiry, Player, EurekaPercent, Always, AddPercent(10));
    add(
        FreeInquiry,
        City,
        GoldAdjacencySciencePercent,
        Always,
        AddPercent(100),
    );
    add(
        PenBrushAndVoice,
        Player,
        InspirationPercent,
        Always,
        AddPercent(10),
    );
    add(
        PenBrushAndVoice,
        City,
        YieldFlat,
        Always,
        PerSpecialtyDistrict(Yields::whole(0, 0, 0, 0, 1, 0)),
    );
    add(
        Monumentality,
        Unit,
        MovementAllowance,
        unit("builder"),
        Add(2),
    );
    add(
        Monumentality,
        City,
        UnitPurchaseDiscount,
        Any(vec![unit("builder"), unit("settler")]),
        AddPercent(30),
    );
    add(
        ExodusOfTheEvangelists,
        Unit,
        MovementAllowance,
        religious.clone(),
        Add(2),
    );
    add(
        ExodusOfTheEvangelists,
        Player,
        SpreadCharges,
        religious,
        Add(2),
    );
    add(
        ExodusOfTheEvangelists,
        Player,
        GreatPersonFlat,
        Predicate::GpClass(GreatPersonClass::Prophet),
        Add(4),
    );
    add(
        HeartbeatOfSteam,
        City,
        ScienceAdjacencyProductionPercent,
        Always,
        AddPercent(100),
    );
    add(
        HeartbeatOfSteam,
        City,
        WonderProductionPercent,
        Predicate::WonderEraBetween(Era::Industrial, Era::Information),
        AddPercent(10),
    );
    add(
        ReformTheCoinage,
        City,
        TradeSent,
        Predicate::InternationalRoute,
        PerSpecialtyDistrict(Yields::whole(0, 0, 3, 0, 0, 0)),
    );
    add(
        ToArms,
        City,
        UnitProductionPercent,
        Predicate::MilitaryUnit,
        AddPercent(15),
    );

    add(
        HicSuntDracones,
        Unit,
        MovementAllowance,
        Predicate::UnitDomain(Domain::Sea),
        Add(2),
    );
    add(HicSuntDracones, Player, EmbarkedMovement, Always, Add(2));
    add(HicSuntDracones, Player, OverseasPopulation, Always, Add(3));
    add(
        HicSuntDracones,
        City,
        LoyaltyPerTurn,
        Predicate::Not(Box::new(Predicate::HomeContinent)),
        Add(2),
    );
    add(
        WishYouWereHere,
        Player,
        ParkTourismPercent,
        Always,
        AddPercent(100),
    );
    add(
        WishYouWereHere,
        City,
        WonderTourismPercent,
        Predicate::EstablishedTitles(1),
        AddPercent(50),
    );
    add(
        BodyguardOfLies,
        Player,
        SpyTimePercent,
        Always,
        AddPercent(-25),
    );
    add(
        BodyguardOfLies,
        Player,
        SpyEstablishReduction,
        Always,
        AddPercent(100),
    );
    add(
        SkyAndStars,
        Unit,
        ExperiencePercent,
        Predicate::UnitDomain(Domain::Air),
        AddPercent(100),
    );
    let resource = |key: &str| r.resources.iter().find(|d| d.key == key).unwrap().kind;
    let uranium = resource("uranium");
    add(
        SkyAndStars,
        Plot,
        ResourceExtraction,
        Predicate::PlotResource(resource("aluminum")),
        Add(2),
    );
    add(
        AutomatonWarfare,
        Plot,
        ResourceExtraction,
        Predicate::PlotResource(uranium),
        Add(1),
    );
    add(
        AutomatonWarfare,
        City,
        FreeResource,
        Predicate::IsCapital,
        ResourceGrant(uranium, 3),
    );
    r.global_modifiers.push(ModifierDef::flag(
        crate::RuleFlag::TradePlunderImmunity,
        All(vec![GoldenDedication(ReformTheCoinage), unit("trader")]),
    ));
    let robot = r
        .units
        .iter()
        .find(|d| d.key == "giant_death_robot")
        .unwrap()
        .kind;
    r.global_modifiers.push(ModifierDef::grant(
        crate::Grant::CapitalUnit(crate::UnitTrigger::Dedication(AutomatonWarfare), robot),
        GoldenDedication(AutomatonWarfare),
    ));
    for (era, keys) in [
        (
            Era::Information,
            ["satellites", "nuclear_fusion", "nanotechnology"],
        ),
        (
            Era::Future,
            ["smart_materials", "predictive_systems", "offworld_mission"],
        ),
    ] {
        for key in keys {
            let tech = r.techs.iter().find(|t| t.key == key).unwrap().kind;
            r.global_modifiers.push(ModifierDef::grant(
                crate::Grant::DedicationBoost(SkyAndStars, era, tech),
                GoldenDedication(SkyAndStars),
            ));
        }
    }
}
