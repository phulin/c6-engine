//! Current offers and past individuals, including universally passed offers.
use c6_core::{PlayerId, UnitId};
use c6_rules::{GreatPersonClass, great_people::IndividualId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    pub person: IndividualId,
    /// Whole points, fixed on draw and reduced by each pass.
    pub cost: i32,
    pub claimant: Option<PlayerId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Past {
    /// Final whole-point price including passes, even when acquired for free.
    pub cost: i32,
    pub person: IndividualId,
    pub turn: u32,
    pub recipient: Option<(PlayerId, UnitId)>,
}

/// Only patronage covering at least half the cost records the currency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecruitmentKind {
    GameEra,
    PastEra,
    Gold,
    Faith,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecruitmentMoment {
    pub person: IndividualId,
    pub turn: u32,
    pub world_era: c6_rules::Era,
    pub plot: c6_core::PlotId,
    /// Only a City Center contributes a name. A Harbor leaves it empty.
    pub city_name: Option<String>,
    pub kind: RecruitmentKind,
    pub era_score: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GreatPeople {
    pub moments: Vec<(PlayerId, RecruitmentMoment)>,
    /// District grants stay with their recipients after retirement.
    pub extra_air_slot: Option<c6_core::DistrictId>,
    /// One entry per completed district per activation, including repeated grants.
    pub adjacency_tourism: Vec<c6_core::DistrictId>,
    pub holy_science: Option<c6_core::DistrictId>,
    pub initialized: bool,
    pub current: [Option<Offer>; GreatPersonClass::COUNT],
    pub past: Vec<Past>,
    pub rejections: Vec<(IndividualId, PlayerId)>,
    /// Stays reserved even when the last venue is destroyed.
    pub created: Vec<c6_rules::works::WorkId>,
}

impl GreatPeople {
    pub fn recruitment_moments(&self, actor: PlayerId) -> impl Iterator<Item = &RecruitmentMoment> {
        self.moments
            .iter()
            .filter_map(move |(id, item)| (*id == actor).then_some(item))
    }

    pub fn offer(&self, class: GreatPersonClass) -> Option<Offer> {
        self.current[class as usize]
    }
    pub fn individual(&self, unit: UnitId) -> Option<IndividualId> {
        self.past
            .iter()
            .find(|p| p.recipient.is_some_and(|(_, u)| u == unit))
            .map(|p| p.person)
    }
    pub fn received(&self, actor: PlayerId, class: GreatPersonClass) -> bool {
        self.past.iter().any(|p| {
            p.recipient.is_some_and(|(id, _)| id == actor)
                && p.person.definition().is_some_and(|d| d.class == class)
        })
    }
}

/// Fractions below the public hundredths. Each Q8 tick is exactly
/// 25/64 of a hundredth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fractions {
    pub balance: [u8; GreatPersonClass::COUNT],
    pub earned: [u8; GreatPersonClass::COUNT],
}

/// Great Person retirement bonuses tied to this city.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineerBonuses {
    /// Ibn Khaldun attaches to the cities in the collection at activation.
    pub happiness_yields: bool,
    pub districts: u8,
    pub appeal: i16,
    pub housing: i16,
    pub amenities: i16,
}
