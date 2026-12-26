//! Governor promotion trees. Bit zero represents the appointment title.
use crate::GovernorKind;
use serde::{Deserialize, Serialize};

macro_rules! trees {
    ($($g:ident { $($name:ident: $i:literal => $parents:expr),+ $(,)? }),+ $(,)?) => {
        #[derive(Clone,Copy,Debug,PartialEq,Eq,Serialize,Deserialize)]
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
    Victor { GarrisonCommander:1=>1, DefenseLogistics:2=>1, Embrasure:3=>6, AirDefenseInitiative:4=>8, ArmsRaceProponent:5=>8 },
    Amani { Emissary:1=>1, LocalInformants:2=>2, Affluence:3=>1, ForeignInvestor:4=>8, Puppeteer:5=>20 },
    Moksha { GrandInquisitor:1=>1, LayingOnOfHands:2=>1, CitadelOfGod:3=>6, PatronSaint:4=>8, DivineArchitect:5=>8 },
    Magnus { SurplusLogistics:1=>1, Provision:2=>1, Industrialist:3=>2, BlackMarketeer:4=>4, VerticalIntegration:5=>24 },
    Liang { ZoningCommissioner:1=>1, Aquaculture:2=>1, ReinforcedMaterials:3=>2, WaterWorks:4=>4, ParksAndRecreation:5=>24 },
    Pingala { Connoisseur:1=>1, Researcher:2=>1, Grants:3=>6, Curator:4=>8, SpaceInitiative:5=>8 },
    Reyna { Harbormaster:1=>1, ForestryManagement:2=>1, TaxCollector:3=>6, RenewableEnergy:4=>8, Contractor:5=>8 },
}

impl GovernorKind {
    pub const fn turns_to_establish(self) -> u8 {
        match self {
            Self::Victor => 3,
            _ => 5,
        }
    }
}
