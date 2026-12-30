//! Public session results and private votes, stored with the match.
mod emergency;
mod review;
use c6_core::PlayerId;
use c6_rules::{GreatPersonClass, UnitClass};
pub use emergency::{Emergency, EmergencyKey, EmergencyKind, EmergencyReward};
pub use review::{DIPLOMATIC_VICTORY_POINTS, Decision, Review, Tier};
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
    Competition(c6_rules::CompetitionKind),
    Emergency(EmergencyKey),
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
    Competition(c6_rules::CompetitionKind),
    Emergency(EmergencyKey),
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
            Self::Emergency(key) => Issue::Emergency(key),
            Self::Competition(kind) => Issue::Competition(kind),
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
    pub votes: u16,
}

impl Resolution {
    pub fn allows_voter(self, actor: PlayerId) -> bool {
        match self.target {
            Target::Emergency(key) if key.target == actor => key.kind.aid() == self.support,
            _ => true,
        }
    }
}

impl Vote {
    pub fn cost(self, speed: c6_rules::GameSpeed) -> i32 {
        let n = i32::from(self.votes);
        speed.adjust(5).saturating_mul(n).saturating_mul(n - 1)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Delegate {
    pub wants_meeting: bool,
    pub considered: Option<u32>,
    pub completed: Option<u32>,
    pub submitted: bool,
    pub review_notice: Option<u32>,
    pub entering_favor: i32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Congress {
    pub delegates: Vec<(PlayerId, Delegate)>,
    /// Private target and option before any votes have been cast.
    pub selections: Vec<(PlayerId, Resolution)>,
    pub review: Review,
    pub next_session: u32,
    pub agenda: Vec<Issue>,
    /// Stock Luxury validation remembers the map on its first appearance.
    /// Later sessions still check the live map for proposal eligibility.
    pub luxury_targets: Option<Vec<c6_core::ResourceKind>>,
    pub ballots: Vec<(PlayerId, Vote)>,
    pub resolutions: Vec<Resolution>,
    pub competitions: Vec<Competition>,
    pub last_holy_majorities: Vec<(c6_core::PlotId, c6_core::ReligionId)>,
    pub emergencies: Vec<Emergency>,
    pub emergency_rewards: Vec<EmergencyReward>,
    /// Submitted discussions still awaiting a vote.
    pub proposals: Vec<(PlayerId, EmergencyKey)>,
    /// Adjudicated discussions reserve a sender/target until ordinary
    /// Congress pruning, but cannot call a session for a later incident.
    pub decided_proposals: Vec<(PlayerId, EmergencyKey)>,
    pub last_special_session: Option<u32>,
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

    pub fn delegate(&self, id: PlayerId) -> Option<&Delegate> {
        self.delegates
            .iter()
            .find(|(p, _)| *p == id)
            .map(|(_, d)| d)
    }

    pub fn delegate_mut(&mut self, id: PlayerId) -> &mut Delegate {
        if let Some(i) = self.delegates.iter().position(|(p, _)| *p == id) {
            return &mut self.delegates[i].1;
        }
        self.delegates.push((id, Delegate::default()));
        &mut self.delegates.last_mut().unwrap().1
    }

    pub fn submitted(&self, id: PlayerId) -> bool {
        self.delegate(id).is_some_and(|d| d.submitted)
    }

    pub fn ballot(&self, id: PlayerId, issue: Issue) -> Option<Vote> {
        self.ballots
            .iter()
            .find(|(p, v)| *p == id && v.choice.target.issue() == issue)
            .map(|(_, v)| *v)
    }

    pub fn selection(&self, id: PlayerId, issue: Issue) -> Option<Resolution> {
        self.ballot(id, issue).map(|v| v.choice).or_else(|| {
            self.selections
                .iter()
                .find(|(p, r)| *p == id && r.target.issue() == issue)
                .map(|(_, r)| *r)
        })
    }

    pub fn set_ballot(&mut self, id: PlayerId, vote: Vote) {
        let issue = vote.choice.target.issue();
        self.selections
            .retain(|(p, r)| *p != id || r.target.issue() != issue);
        if vote.votes == 0 {
            self.ballots
                .retain(|(p, v)| *p != id || v.choice.target.issue() != issue);
            if !matches!(issue, Issue::Competition(_) | Issue::Emergency(_)) {
                self.selections.push((id, vote.choice));
            }
            return;
        }
        if let Some((_, v)) = self
            .ballots
            .iter_mut()
            .find(|(p, v)| *p == id && v.choice.target.issue() == vote.choice.target.issue())
        {
            *v = vote;
        } else {
            self.ballots.push((id, vote));
        }
    }

    pub fn pending(&self, player: PlayerId) -> impl Iterator<Item = Issue> + '_ {
        self.agenda.iter().copied().filter(move |&issue| {
            if let Issue::Emergency(key) = issue
                && !self
                    .emergency(key)
                    .is_some_and(|e| e.stage == Stage::Proposed && e.voting_eligible(player))
            {
                return false;
            }
            !self.submitted(player) && self.ballot(player, issue).is_none_or(|v| v.votes == 0)
        })
    }
}

use c6_rules::CompetitionKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Proposed,
    Approved,
    Active,
    Rejected,
    Completed,
}

impl Stage {
    /// XP2 keeps the result in the current list for the settlement round.
    /// Rejected proposals and older results only reserve their lockout.
    pub fn current(self, start: u32, end: u32, turn: u32) -> bool {
        matches!(self, Self::Approved | Self::Active)
            || (self == Self::Completed && end != start && turn.checked_sub(1) == Some(end))
    }
}

/// A tied leader receives first place independently of the score bracket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Standing {
    pub actor: PlayerId,
    pub first: bool,
    pub top: bool,
    pub bottom: bool,
}

pub fn standings(entrants: &[Entrant]) -> Vec<Standing> {
    let mut entries: Vec<_> = entrants.iter().filter(|e| e.score > 0).collect();
    entries.sort_by_key(|e| std::cmp::Reverse(e.score));
    let count = entries.len();
    let mut places: Vec<_> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| Standing {
            actor: e.player,
            first: e.score == entries[0].score,
            top: i <= count / 4,
            bottom: i > count / 4 && i <= count / 2,
        })
        .collect();
    places.sort_by_key(|p| p.actor.index());
    places
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entrant {
    pub player: PlayerId,
    pub score: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Competition {
    pub kind: CompetitionKind,
    pub stage: Stage,
    pub start: u32,
    pub end: u32,
    pub entrants: Vec<Entrant>,
}
impl Competition {
    pub fn score(&self, id: PlayerId) -> Option<i32> {
        self.entrants
            .iter()
            .find(|e| e.player == id)
            .map(|e| e.score)
    }
    pub fn accepting_scores(&self) -> bool {
        matches!(self.stage, Stage::Approved | Stage::Active)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompetitionRewards {
    pub free_points: u16,
    pub space_production: u16,
    pub expedition_speed: u16,
    pub campus_tourism: u16,
    pub stadium_tourism: u16,
    pub university_accumulation: u16,
    pub lab_accumulation: u16,
    pub band_sales: u16,
    pub band_discount: u16,
}

impl Congress {
    pub fn competition(&self, kind: CompetitionKind) -> Option<&Competition> {
        self.competitions.iter().find(|event| event.kind == kind)
    }
    /// Project grants attach on the round following the successful vote.
    pub fn member(&self, kind: CompetitionKind, id: PlayerId) -> bool {
        self.competition(kind)
            .is_some_and(|event| event.stage == Stage::Active && event.score(id).is_some())
    }
}

impl crate::state::WorldMut<'_> {
    /// Ignore project completions and point awards from nonparticipants.
    pub fn score_competition(&mut self, actor: PlayerId, kind: CompetitionKind, points: i32) {
        if points <= 0
            || !self
                .state()
                .congress()
                .competition(kind)
                .is_some_and(|c| c.accepting_scores() && c.score(actor).is_some())
        {
            return;
        }
        {
            self.edit_congress(|c| {
                let entry = c
                    .competitions
                    .iter_mut()
                    .find(|ev| ev.kind == kind)
                    .unwrap()
                    .entrants
                    .iter_mut()
                    .find(|e| e.player == actor)
                    .unwrap();
                entry.score = entry.score.saturating_add(points);
            });
        };
    }
}
