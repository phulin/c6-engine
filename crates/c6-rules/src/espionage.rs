//! Gather mission parameters alongside the promotions that affect them.
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mission {
    Travel,
    GainSources,
    Counterspy,
    GuardDistrict(c6_core::DistrictId),
    SiphonFunds,
    StealTechBoost,
    SabotageProduction,
    DisruptRocketry,
    FomentUnrest,
    NeutralizeGovernor,
    FabricateScandal,
    GreatWorkHeist,
    ListeningPost,
    BreachDam,
    RecruitPartisans,
}

impl Mission {
    pub const fn base_roll(self) -> Option<i32> {
        match self {
            Self::RecruitPartisans => Some(16),
            Self::SiphonFunds | Self::FomentUnrest | Self::FabricateScandal => Some(13),
            Self::DisruptRocketry | Self::GreatWorkHeist | Self::BreachDam => Some(15),
            Self::SabotageProduction | Self::StealTechBoost | Self::NeutralizeGovernor => Some(14),
            Self::ListeningPost
            | Self::Travel
            | Self::Counterspy
            | Self::GuardDistrict(_)
            | Self::GainSources => None,
        }
    }

    // Promotion modifier arguments enumerate these specific base-game missions.
    pub const fn seduction_applies(self) -> bool {
        matches!(
            self,
            Self::SiphonFunds
                | Self::StealTechBoost
                | Self::SabotageProduction
                | Self::RecruitPartisans
                | Self::GreatWorkHeist
                | Self::DisruptRocketry
        )
    }
    pub const fn linguist_applies(self) -> bool {
        self.seduction_applies() || matches!(self, Self::GainSources)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpyEffect {
    Offensive(Mission, i8),
    Counter(i8),
    EstablishReduction(u8),
    MissionReduction(u8),
    GlobalOffense(i8),
    GlobalDefense(i8),
    Escape(i8),
    Surveillance(i8),
}

impl SpyEffect {
    pub(crate) fn stock(key: &str) -> Option<Self> {
        use Mission::*;
        Some(match key {
            "spy_guerilla_leader" => Self::Offensive(RecruitPartisans, 2),
            "spy_satchel_charges" => Self::Offensive(BreachDam, 2),
            "spy_cat_burglar" => Self::Offensive(GreatWorkHeist, 2),
            "spy_smear_campaign" => Self::Offensive(FabricateScandal, 2),
            "spy_technologist" => Self::Offensive(StealTechBoost, 2),
            "spy_demolitions" => Self::Offensive(SabotageProduction, 2),
            "spy_con_artist" => Self::Offensive(SiphonFunds, 2),
            "spy_rocket_scientist" => Self::Offensive(DisruptRocketry, 2),
            "spy_covert_action" => Self::Offensive(FomentUnrest, 2),
            "spy_license_to_kill" => Self::Offensive(NeutralizeGovernor, 2),
            "spy_seduction" => Self::Counter(2),
            "spy_disguise" => Self::EstablishReduction(100),
            "spy_linguist" => Self::MissionReduction(25),
            "spy_quartermaster" => Self::GlobalOffense(1),
            "spy_polygraph" => Self::GlobalDefense(1),
            "spy_ace_driver" => Self::Escape(4),
            "spy_surveillance" => Self::Surveillance(1),
            _ => return None,
        })
    }
}
