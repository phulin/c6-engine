//! Per-player knowledge, including diplomatic access and citizen name draws.
use c6_core::{
    BeliefId, BuildingKind, CityId, CivicKind, DistrictKind, GovernmentKind, ImprovementKind,
    NaturalWonderKind, PlayerId, PolicyKind, ProjectKind, PromotionKind, ReligionId, TechKind,
    UnitKind, WonderKind,
};
use c6_rules::{
    Device,
    disasters::{Severity, Source as Disaster},
    great_people::IndividualId,
};
use serde::{Deserialize, Serialize};
/// Civilization-local row index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitizenId(pub u8);
/// The last active XP2 source supplies the contact even at capped visibility.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum Source {
    Printing,
    Trader,
    Mission,
    Trait,
    Alliance,
    ListeningPost,
    TradingPost,
    SeniorSpy,
    Journalism,
}
impl Source {
    pub const ALL: [Self; 9] = [
        Self::Printing,
        Self::Trader,
        Self::Mission,
        Self::Trait,
        Self::Alliance,
        Self::ListeningPost,
        Self::TradingPost,
        Self::SeniorSpy,
        Self::Journalism,
    ];
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Visibility(u16);
impl Visibility {
    pub fn insert(&mut self, source: Source) {
        self.0 |= 1 << source as u8;
    }
    pub fn sources(self) -> impl DoubleEndedIterator<Item = Source> {
        Source::ALL
            .into_iter()
            .filter(move |s| self.0 & (1 << *s as u8) != 0)
    }
    pub fn level(self) -> u8 {
        self.0.count_ones().min(4) as u8
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub since: u32,
    pub level: u8,
    pub source: Option<Source>,
    pub citizen: Option<CitizenId>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pillaged {
    Camp,
    Improvement(ImprovementKind),
    District(DistrictKind),
    Building(BuildingKind),
}
/// A report carries the definition or city identity from the incident.
/// Player identities are stored separately so delivery can redact them.
/// No plot, unit handle, pressure total or private queue is disclosed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Gossip {
    DeclaredWar,
    ReceivedWar,
    Alliance,
    Friendship,
    Delegation,
    Embassy,
    Denounced,
    Deal,
    Renege,
    Influence,
    BreachDam,
    DisruptRocketry,
    GreatWorkHeist,
    RecruitPartisans,
    SabotageProduction,
    SiphonFunds,
    StealTechBoost,
    Conquered(CityId),
    Pantheon(BeliefId),
    ReligionFounded(ReligionId),
    Strike(Device),
    SpaceProject(ProjectKind),
    Government(GovernmentKind),
    Anarchy(GovernmentKind),
    Besieged(CityId),
    Liberated(CityId),
    Razed,
    CampCleared(UnitKind),
    Settled(CityId),
    Pillage(UnitKind, Pillaged),
    Trained(UnitKind),
    Artifact(u8),
    Invasion(CityId),
    Raid(CityId),
    Resort,
    Building(CityId, crate::state::works::Venue),
    District(CityId, DistrictKind),
    Discovery(NaturalWonderKind),
    GreatPerson(UnitKind, IndividualId),
    Inquisition(ReligionId),
    Park,
    Policy(PolicyKind),
    Relic(u8),
    Wonder(CityId, WonderKind),
    Power(CityId),
    Disaster(Disaster, Severity),
    Concert(CityId, u8),
    Civic(CivicKind),
    LandPromotion(UnitKind, PromotionKind),
    NavalPromotion(UnitKind, PromotionKind),
    Majority(ReligionId),
    Technology(TechKind),
    Settler(UnitKind),
    WeaponBuilt(u32),
    Project(ProjectKind),
}
impl Gossip {
    pub const fn level(self) -> u8 {
        match self {
            Self::DeclaredWar
            | Self::ReceivedWar
            | Self::Conquered(_)
            | Self::Pantheon(_)
            | Self::ReligionFounded(_)
            | Self::Strike(_)
            | Self::SpaceProject(_) => 0,
            Self::Alliance
            | Self::Friendship
            | Self::Delegation
            | Self::Denounced
            | Self::Deal
            | Self::Renege
            | Self::Anarchy(_)
            | Self::Government(_)
            | Self::Besieged(_)
            | Self::Liberated(_)
            | Self::Razed
            | Self::CampCleared(_)
            | Self::Settled(_)
            | Self::Pillage(..)
            | Self::Trained(_) => 1,
            Self::Embassy
            | Self::Artifact(_)
            | Self::Invasion(_)
            | Self::Raid(_)
            | Self::Resort
            | Self::Building(..)
            | Self::District(..)
            | Self::Discovery(_)
            | Self::GreatPerson(..)
            | Self::Inquisition(_)
            | Self::Park
            | Self::Policy(_)
            | Self::Relic(_)
            | Self::Wonder(..)
            | Self::Power(_)
            | Self::Disaster(..)
            | Self::Concert(..) => 2,
            Self::Influence
            | Self::BreachDam
            | Self::DisruptRocketry
            | Self::GreatWorkHeist
            | Self::SabotageProduction
            | Self::Civic(_)
            | Self::LandPromotion(..)
            | Self::NavalPromotion(..)
            | Self::Majority(_)
            | Self::Technology(_)
            | Self::Settler(_) => 3,
            Self::RecruitPartisans
            | Self::SiphonFunds
            | Self::StealTechBoost
            | Self::WeaponBuilt(_)
            | Self::Project(_) => 4,
        }
    }
    /// Razing uses both contacts. Conquest and liberation name a second player
    /// but only the conqueror or liberator supplies visibility.
    /// Espionage and city-state reports have a single diplomatic subject.
    pub const fn bilateral(self) -> bool {
        matches!(
            self,
            Self::DeclaredWar
                | Self::Razed
                | Self::ReceivedWar
                | Self::Alliance
                | Self::Friendship
                | Self::Delegation
                | Self::Embassy
                | Self::Denounced
                | Self::Deal
        )
    }
    pub const fn filtered(self) -> bool {
        !matches!(
            self,
            Self::DeclaredWar
                | Self::Alliance
                | Self::Denounced
                | Self::Pantheon(_)
                | Self::ReligionFounded(_)
                | Self::Strike(_)
                | Self::SpaceProject(_)
                | Self::Anarchy(_)
                | Self::Government(_)
                | Self::WeaponBuilt(_)
        )
    }
}
/// Facts are redacted when learned. Meeting a rival later must not identify
/// an earlier anonymous builder, agent or party to a deal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownWonder {
    pub kind: WonderKind,
    pub turn: u32,
    pub builder: Option<PlayerId>,
    pub plot: Option<c6_core::PlotId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownDisaster {
    pub observed: u32,
    pub event: super::disasters::Occurrence,
    pub prevention: Option<c6_core::PlotId>,
    pub location: Option<super::disasters::EventLocation>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnownGossip {
    pub turn: u32,
    pub kind: Gossip,
    pub subject: Option<PlayerId>,
    pub other: Option<PlayerId>,
    pub contact: Contact,
    pub band: Option<Box<str>>,
    // XP2 gives less frequently heard subjects priority on ties.
    pub(crate) count: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Knowledge {
    contacts: Vec<Option<Contact>>,
    usage: Vec<u32>,
    pub wonders: Vec<KnownWonder>,
    /// Last observation at each site. Live movement and unrevealed damage
    /// never overwrite what this player actually saw.
    pub disasters: Vec<KnownDisaster>,
    pub volcanic_activity: Vec<(c6_core::PlotId, bool)>,
    pub flood_protection: Vec<(c6_core::PlotId, PlayerId, Severity)>,
    pub gossip: Vec<KnownGossip>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Intelligence {
    observers: Vec<Knowledge>,
    // Only the highest-priority qualifying fact survives each activation.
    pub(crate) candidates: Vec<Incident>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Incident {
    pub turn: u32,
    pub kind: Gossip,
    pub subject: PlayerId,
    pub other: Option<PlayerId>,
    pub band: Option<Box<str>>,
}

impl Intelligence {
    pub fn knowledge(&self, id: PlayerId) -> Option<&Knowledge> {
        self.observers.get(id.index())
    }

    pub fn known_gossip(&self, id: PlayerId) -> &[KnownGossip] {
        self.knowledge(id).map_or(&[], |k| &k.gossip)
    }

    pub(crate) fn observer_mut(&mut self, id: PlayerId) -> &mut Knowledge {
        if id.index() >= self.observers.len() {
            self.observers
                .resize_with(id.index() + 1, Knowledge::default);
        }
        &mut self.observers[id.index()]
    }

    pub fn contact(&self, id: PlayerId, other: PlayerId) -> Option<Contact> {
        *self.knowledge(id)?.contacts.get(other.index())?
    }

    pub fn has_contacts(&self) -> bool {
        self.observers.iter().any(|o| !o.contacts.is_empty())
    }

    pub fn record(&mut self, id: PlayerId, other: PlayerId, contact: Contact) {
        let row = &mut self.observer_mut(id).contacts;
        if other.index() >= row.len() {
            row.resize(other.index() + 1, None);
        }
        row[other.index()] = Some(contact);
    }

    pub(crate) fn learn(&mut self, id: PlayerId, mut fact: KnownGossip) {
        let facts = &mut self.observer_mut(id).gossip;
        if let Some(old) = facts.iter_mut().find(|old| {
            old.subject == fact.subject
                && old.other == fact.other
                && old.kind == fact.kind
                && old.band == fact.band
        }) {
            fact.count += old.count;
            *old = fact;
        } else {
            facts.push(fact);
        }
    }

    pub fn usage(&self, id: PlayerId) -> &[u32] {
        self.observers
            .get(id.index())
            .map_or(&[], |o| o.usage.as_slice())
    }
    pub fn name(&mut self, id: PlayerId, citizen: CitizenId) {
        let usage = &mut self.observer_mut(id).usage;
        let index = usize::from(citizen.0);
        if index >= usage.len() {
            usage.resize(index + 1, 0);
        }
        usage[index] += 1;
    }
}
