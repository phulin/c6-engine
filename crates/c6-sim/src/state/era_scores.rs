//! XP2 carries score forward and snapshots it before each world era transition.
//! Store quest credits separately. The balance of the total is historic moments.
use c6_rules::Dedication;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EraQuest {
    Eureka,
    Inspiration,
    Conversion,
    SpecialtyDistrict,
    CorpsKilled,
    ArmyKilled,
    TradeRoute,
    MapDiscovery,
    NavalKill,
    ScienceBuilding,
    CultureBuilding,
    AerodromeBuilding,
    IndustrialBuilding,
    SpyMission,
    Artifact,
    GreatPerson,
    RobotKill,
}

impl EraQuest {
    pub fn dedication(self) -> Dedication {
        use EraQuest::*;
        match self {
            Eureka | ScienceBuilding => Dedication::FreeInquiry,
            Inspiration | CultureBuilding => Dedication::PenBrushAndVoice,
            Conversion => Dedication::ExodusOfTheEvangelists,
            SpecialtyDistrict => Dedication::Monumentality,
            CorpsKilled | ArmyKilled => Dedication::ToArms,
            TradeRoute => Dedication::ReformTheCoinage,
            MapDiscovery | NavalKill => Dedication::HicSuntDracones,
            AerodromeBuilding | GreatPerson => Dedication::SkyAndStars,
            IndustrialBuilding => Dedication::HeartbeatOfSteam,
            SpyMission => Dedication::BodyguardOfLies,
            Artifact => Dedication::WishYouWereHere,
            RobotKill => Dedication::AutomatonWarfare,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestScores([u32; EraQuest::RobotKill as usize + 1]);

impl QuestScores {
    pub fn points(&self, source: EraQuest) -> u32 {
        self.0[source as usize]
    }

    pub fn total(&self) -> u32 {
        self.0.iter().sum()
    }

    pub(in crate::state) fn add(&mut self, source: EraQuest, points: u32) {
        self.0[source as usize] += points;
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EraScores {
    pub total: u32,
    pub quests: QuestScores,
}

impl EraScores {
    pub fn moments(&self) -> u32 {
        self.total - self.quests.total()
    }
}

impl crate::state::AgeProgress {
    pub fn scores(&self) -> EraScores {
        EraScores {
            total: self.era_score,
            quests: self.quest_scores,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgeProgress {
    pub age: c6_rules::Age,
    pub era_score: u32,
    pub era_start_score: u32,
    pub quest_scores: QuestScores,
    /// Cumulative scores at the last two world era boundaries, newest first.
    pub previous_scores: [EraScores; 2],
    /// Historic moments survive the destruction of the park and its city.
    pub has_created_park: bool,
    /// Accumulated shift from all past Dark and Golden Ages.
    pub age_threshold_adjustment: i16,
    /// World era and noncapital city shifts at the start of this era.
    pub era_start_shift: i32,
    pub dedications: crate::state::government::Dedications,
    pub dedication_choices: u8,
}
