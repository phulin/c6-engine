//! Governor promotion trees. Bit zero represents the appointment title.
use crate::GovernorKind;
use serde::{Deserialize, Serialize};

macro_rules! trees {
    ($($g:ident { $($name:ident: $i:literal => $parents:expr),+ $(,)? }),+ $(,)?) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq,Hash,Serialize,Deserialize)]
        pub enum GovernorPromotion { $($($name,)+)+ }
        impl GovernorPromotion {
            pub const ALL:&'static [Self]=&[$($(Self::$name,)+)+];
            const fn data(self)->(GovernorKind,u8,u8){
                match self { $($(Self::$name => (GovernorKind::$g,1<<$i,$parents),)+)+ }
            }
            pub const fn governor(self)->GovernorKind{self.data().0}
            pub const fn bit(self)->u8{self.data().1}
            pub const fn prerequisites(self)->u8{self.data().2}
        }
    }
}
trees! {
    Ibrahim { HeadFalconer:1=>1, Serasker:2=>1, KhassOdaBashi:3=>2, CapouAgha:4=>4, GrandVisier:5=>24 },
    Victor { GarrisonCommander:1=>1, DefenseLogistics:2=>1, Embrasure:3=>6, AirDefenseInitiative:4=>8, ArmsRaceProponent:5=>8 },
    Amani { Emissary:1=>1, LocalInformants:2=>2, Affluence:3=>1, ForeignInvestor:4=>8, Puppeteer:5=>20 },
    Moksha { GrandInquisitor:1=>1, LayingOnOfHands:2=>1, CitadelOfGod:3=>6, PatronSaint:4=>8, DivineArchitect:5=>8 },
    Magnus { SurplusLogistics:1=>1, Provision:2=>1, Industrialist:3=>2, BlackMarketeer:4=>4, VerticalIntegration:5=>24 },
    Liang { ZoningCommissioner:1=>1, Aquaculture:2=>1, ReinforcedMaterials:3=>2, WaterWorks:4=>4, ParksAndRecreation:5=>24 },
    Pingala { Connoisseur:1=>1, Researcher:2=>1, Grants:3=>6, Curator:4=>8, SpaceInitiative:5=>8 },
    Reyna { Harbormaster:1=>1, ForestryManagement:2=>1, TaxCollector:3=>6, RenewableEnergy:4=>8, Contractor:5=>8 },
}

impl GovernorKind {
    /// XP2 caps lifetime points by all promotion definitions, including
    /// appointments and leader-specific titles.
    pub const TITLE_LIMIT: u8 = (Self::COUNT + GovernorPromotion::ALL.len()) as u8;
    pub const BISHOP_PRESSURE_PERCENT: i32 = 100;
    pub const GRAND_INQUISITOR_STRENGTH: i32 = 10;
    pub const fn turns_to_establish(self) -> u8 {
        match self {
            Self::Victor | Self::Ibrahim => 3,
            _ => 5,
        }
    }
}

/// City-local effects begin at establishment. Appointment bonuses and
/// promotions use the same channels as policies and building effects.
pub(crate) fn install(rules: &mut crate::Ruleset) {
    use crate::{Channel::*, ModifierDef, ModifierOp::*, Predicate::*, TargetKind::*, WorkKind};
    use GovernorKind::*;
    use GovernorPromotion::*;
    use c6_core::Yields;
    let mut add = |target, channel, predicate, op| {
        rules.global_modifiers.push(ModifierDef {
            target,
            channel,
            predicate,
            op,
        })
    };
    // Regional loyalty is credited to the governor's player, including when
    // the governor is visiting a City-State. The plot is the receiving center.
    add(
        Plot,
        LoyaltyPerTurn,
        All(vec![
            EstablishedPromotion(GarrisonCommander),
            FriendlyTerritory,
        ]),
        Add(4),
    );
    add(
        Plot,
        LoyaltyPerTurn,
        All(vec![
            EstablishedPromotion(Emissary),
            Not(Box::new(FriendlyTerritory)),
        ]),
        Add(2),
    );
    add(
        City,
        PressurePercent,
        EstablishedGovernor(Moksha),
        AddPercent(GovernorKind::BISHOP_PRESSURE_PERCENT),
    );
    add(
        City,
        TheologicalStrength,
        EstablishedPromotion(GrandInquisitor),
        Add(GovernorKind::GRAND_INQUISITOR_STRENGTH),
    );
    add(City, FaithPerDistrict, EstablishedGovernor(Moksha), Add(2));
    add(
        City,
        FaithOnBuildingPercent,
        EstablishedPromotion(CitadelOfGod),
        AddPercent(25),
    );
    add(
        City,
        UnitProductionPercent,
        All(vec![EstablishedGovernor(Ibrahim), MilitaryUnit]),
        AddPercent(20),
    );
    add(City, CombatStrength, EstablishedGovernor(Victor), Add(5));
    add(
        City,
        ResourceExtraction,
        EstablishedPromotion(DefenseLogistics),
        Add(1),
    );
    add(
        City,
        AntiAirStrength,
        EstablishedPromotion(AirDefenseInitiative),
        Add(25),
    );
    add(
        City,
        ProjectProductionPercent,
        All(vec![
            EstablishedPromotion(ArmsRaceProponent),
            ProducingWeaponProject,
        ]),
        AddPercent(30),
    );

    add(
        City,
        DistrictAdjacencyPercent,
        All(vec![
            EstablishedPromotion(Harbormaster),
            Any(vec![
                DistrictRole(crate::DistrictRole::CommercialHub),
                DistrictRole(crate::DistrictRole::Harbor),
            ]),
        ]),
        AddPercent(100),
    );
    add(
        City,
        SpyDefense,
        EstablishedPromotion(LocalInformants),
        Add(3),
    );

    add(
        City,
        HarvestPercent,
        EstablishedGovernor(Magnus),
        AddPercent(50),
    );
    add(
        City,
        GrowthPercent,
        EstablishedPromotion(SurplusLogistics),
        AddPercent(20),
    );
    add(
        City,
        TradeToOrigin,
        All(vec![
            EstablishedPromotion(SurplusLogistics),
            Not(Box::new(InternationalRoute)),
        ]),
        AddYields(Yields::whole(2, 0, 0, 0, 0, 0)),
    );

    for (role, channel, amount) in [
        (crate::DistrictRole::Aqueduct, Housing, 2),
        (crate::DistrictRole::Neighborhood, Housing, 2),
        (crate::DistrictRole::Canal, Amenities, 1),
        (crate::DistrictRole::Dam, Amenities, 1),
    ] {
        add(
            City,
            channel,
            EstablishedPromotion(WaterWorks),
            PerCompletedDistrict(role, amount),
        );
    }
    add(
        Player,
        TrainedBuilderCharges,
        EstablishedGovernor(Liang),
        Add(1),
    );
    add(
        City,
        DistrictProductionPercent,
        EstablishedPromotion(ZoningCommissioner),
        AddPercent(20),
    );

    add(
        City,
        LocalYieldPercent,
        EstablishedGovernor(Pingala),
        AddYields(Yields {
            science: 15,
            culture: 15,
            ..Yields::ZERO
        }),
    );
    add(
        City,
        YieldFlat,
        EstablishedPromotion(Researcher),
        PerPopulation(Yields {
            science: 100,
            ..Yields::ZERO
        }),
    );
    add(
        City,
        YieldFlat,
        EstablishedPromotion(Connoisseur),
        PerPopulation(Yields {
            culture: 100,
            ..Yields::ZERO
        }),
    );
    add(
        City,
        GreatPersonPointsPercent,
        EstablishedPromotion(Grants),
        AddPercent(100),
    );
    add(
        City,
        SpaceProductionPercent,
        EstablishedPromotion(SpaceInitiative),
        AddPercent(30),
    );
    add(
        City,
        WorkTourismPercent,
        All(vec![
            EstablishedPromotion(Curator),
            Any(vec![
                Work(WorkKind::Art),
                Work(WorkKind::Writing),
                Work(WorkKind::Music),
            ]),
        ]),
        AddPercent(100),
    );

    add(
        City,
        YieldFlat,
        EstablishedPromotion(TaxCollector),
        PerPopulation(Yields {
            gold: 200,
            ..Yields::ZERO
        }),
    );
    add(
        City,
        YieldFlat,
        EstablishedGovernor(Reyna),
        PerForeignRoutePassingThrough(Yields::whole(0, 0, 3, 0, 0, 0)),
    );
    add(
        City,
        BorderGrowthPercent,
        EstablishedGovernor(Reyna),
        AddPercent(20),
    );
}
