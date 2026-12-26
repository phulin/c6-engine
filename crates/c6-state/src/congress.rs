//! Public session results and private votes, stored with the match.
use c6_core::PlayerId;
use c6_rules::{GreatPersonClass, UnitClass};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Issue {
    MilitaryAdvisory,
    Patronage,
    DiplomaticVictory,
    WorldReligion,
    Luxury,
    TradeTreaty,
    MercenaryCompanies,
    ArmsControl,
    HeritageOrganization,
    WorldIdeology,
    UrbanDevelopment,
    BorderControl,
    PublicWorks,
    GlobalEnergyTreaty,
    Sovereignty,
    MigrationTreaty,
    DeforestationTreaty,
    PublicRelations,
    EspionagePact,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnitCost {
    Production,
    Gold,
    Faith,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WorkObject {
    Sculpture,
    Portrait,
    Landscape,
    Religious,
    Artifact,
    Writing,
    Music,
    Relic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Units(UnitClass),
    GreatPeople(GreatPersonClass),
    Player(PlayerId),
    Religion(c6_core::ReligionId),
    Luxury(c6_core::ResourceKind),
    Trade(PlayerId),
    Cost(UnitCost),
    Arms(PlayerId),
    Heritage(WorkObject),
    Government(c6_core::GovernmentKind),
    District(c6_core::DistrictKind),
    Borders(PlayerId),
    Project(c6_core::ProjectKind),
    PowerPlant(c6_core::BuildingKind),
    CityStates(c6_rules::CityStateCategory),
    Migration(PlayerId),
    Feature(c6_rules::Feature),
    Grievances(PlayerId),
    Operation(c6_rules::Mission),
}

impl Target {
    pub fn issue(self) -> Issue {
        match self {
            Self::Units(_) => Issue::MilitaryAdvisory,
            Self::GreatPeople(_) => Issue::Patronage,
            Self::Player(_) => Issue::DiplomaticVictory,
            Self::Religion(_) => Issue::WorldReligion,
            Self::Luxury(_) => Issue::Luxury,
            Self::Trade(_) => Issue::TradeTreaty,
            Self::Cost(_) => Issue::MercenaryCompanies,
            Self::Arms(_) => Issue::ArmsControl,
            Self::Heritage(_) => Issue::HeritageOrganization,
            Self::Government(_) => Issue::WorldIdeology,
            Self::District(_) => Issue::UrbanDevelopment,
            Self::Borders(_) => Issue::BorderControl,
            Self::Project(_) => Issue::PublicWorks,
            Self::PowerPlant(_) => Issue::GlobalEnergyTreaty,
            Self::CityStates(_) => Issue::Sovereignty,
            Self::Migration(_) => Issue::MigrationTreaty,
            Self::Feature(_) => Issue::DeforestationTreaty,
            Self::Grievances(_) => Issue::PublicRelations,
            Self::Operation(_) => Issue::EspionagePact,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    pub target: Target,
    pub support: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Vote {
    pub choice: Resolution,
    pub votes: u8,
}

impl Vote {
    pub fn cost(self) -> i32 {
        let n = i32::from(self.votes);
        5 * n * (n - 1)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Congress {
    pub next_session: u32,
    pub agenda: Vec<Issue>,
    pub ballots: Vec<(PlayerId, Vote)>,
    pub resolutions: Vec<Resolution>,
}

impl Congress {
    pub fn outcome(&self, target: Target) -> Option<bool> {
        self.resolutions
            .iter()
            .find(|r| r.target == target)
            .map(|r| r.support)
    }

    /// Effect A strengthens the selected religion. Effect B permits
    /// condemnation even at peace and rewards the condemning player.
    pub fn world_religion(&self, id: c6_core::ReligionId) -> Option<bool> {
        self.outcome(Target::Religion(id))
    }

    pub fn pending(&self, player: PlayerId) -> impl Iterator<Item = Issue> + '_ {
        self.agenda.iter().copied().filter(move |&issue| {
            !self
                .ballots
                .iter()
                .any(|(id, v)| *id == player && v.choice.target.issue() == issue)
        })
    }
}
