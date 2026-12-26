//! Public session results and private votes, stored with the match.
use c6_core::PlayerId;
use c6_rules::{GreatPersonClass, UnitClass};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Issue {
    MilitaryAdvisory,
    Patronage,
    DiplomaticVictory,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    Units(UnitClass),
    GreatPeople(GreatPersonClass),
    Player(PlayerId),
}

impl Target {
    pub fn issue(self) -> Issue {
        match self {
            Self::Units(_) => Issue::MilitaryAdvisory,
            Self::GreatPeople(_) => Issue::Patronage,
            Self::Player(_) => Issue::DiplomaticVictory,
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
    pub fn pending(&self, player: PlayerId) -> impl Iterator<Item = Issue> + '_ {
        self.agenda.iter().copied().filter(move |&issue| {
            !self
                .ballots
                .iter()
                .any(|(id, v)| *id == player && v.choice.target.issue() == issue)
        })
    }
}
